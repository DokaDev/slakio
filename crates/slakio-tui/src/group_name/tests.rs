use super::*;
use slakio_core::i18n::Lang;
use slakio_core::model::UserId;
use slakio_core::sanitize::Remote;
use slakio_world::World;

fn names(n: usize) -> Vec<String> {
    ["Ann", "Bob", "Cy", "Dee", "Eve", "Fay", "Gus", "Hal"].iter().take(n).map(ToString::to_string).collect()
}

fn en() -> I18n {
    I18n::new(Lang::En)
}

fn ko() -> I18n {
    I18n::new(Lang::Ko)
}

#[test]
fn two_people_are_both_named() {
    assert_eq!(short(&names(1), &en()), "Ann");
    assert_eq!(short(&names(2), &en()), "Ann, Bob");
    assert_eq!(short(&names(2), &ko()), "Ann, Bob");
}

#[test]
fn eight_people_show_two_and_the_rest() {
    assert_eq!(short(&names(8), &en()), "Ann, Bob and 6 others");
    assert_eq!(short(&names(8), &ko()), "Ann, Bob \u{c678} 6\u{ba85}");
    assert_eq!(short(&names(3), &en()), "Ann, Bob and 1 other");
    assert_eq!(short(&names(3), &ko()), "Ann, Bob \u{c678} 1\u{ba85}");
}

/// The demo's group DM: a Latin name, a Hangul one (no Hangul in source files), a Latin one.
fn demo_group() -> Vec<String> {
    ["Jiho Park", "\u{c774}\u{c11c}\u{c5f0}", "Jiyoung Lee"].iter().map(ToString::to_string).collect()
}

#[test]
fn fit_says_all_it_can_in_a_wide_row() {
    let g = demo_group();
    assert_eq!(fit(&g, &en(), 40), "Jiho Park, \u{c774}\u{c11c}\u{c5f0} and 1 other");
    assert_eq!(fit(&g, &ko(), 40), "Jiho Park, \u{c774}\u{c11c}\u{c5f0} \u{c678} 1\u{ba85}");
    assert_eq!(fit(&names(8), &en(), 40), "Ann, Bob and 6 others");
    assert_eq!(fit(&names(2), &en(), 40), "Ann, Bob");
}

#[test]
fn fit_at_28_cells_shortens_the_rest_before_a_name() {
    let g = demo_group();
    // en: the words do not fit (29 cells), two names and `+1` do.
    assert_eq!(fit(&g, &en(), 28), "Jiho Park, \u{c774}\u{c11c}\u{c5f0} +1");
    // ko: its words are shorter (24 cells) and fit.
    assert_eq!(fit(&g, &ko(), 28), "Jiho Park, \u{c774}\u{c11c}\u{c5f0} \u{c678} 1\u{ba85}");
    assert_eq!(fit(&g, &ko(), 22), "Jiho Park, \u{c774}\u{c11c}\u{c5f0} +1");
}

#[test]
fn fit_in_a_list_row_keeps_one_whole_name_and_the_count() {
    let g = demo_group();
    // The list's rows (16 cells in Home, 18 in DMs): one whole name and all the others counted,
    // never a name cut to keep the words (`Jiho… and 2 others`).
    for room in [16, 18, 12] {
        assert_eq!(fit(&g, &en(), room), "Jiho Park +2", "{room}");
        assert_eq!(fit(&g, &ko(), room), "Jiho Park +2", "{room}");
    }
    assert_eq!(fit(&names(8), &en(), 15), "Ann, Bob +6");
    assert_eq!(fit(&names(8), &ko(), 11), "Ann, Bob +6");
    assert_eq!(fit(&names(8), &en(), 8), "Ann +7");
}

#[test]
fn fit_cuts_the_name_last_and_keeps_the_count_whole() {
    let g = demo_group();
    for i18n in [en(), ko()] {
        assert_eq!(fit(&g, &i18n, 11), "Jiho Pa\u{2026} +2");
        assert_eq!(fit(&g, &i18n, 8), "Jiho\u{2026} +2");
        // No room for a letter beside the count: cut as one text.
        assert_eq!(fit(&g, &i18n, 4), "Jih\u{2026}");
        assert_eq!(fit(&g, &i18n, 0), "");
    }
    // A Hangul name is cut by its cells, never split into first and last names.
    let hangul_first = vec![g[1].clone(), g[0].clone(), g[2].clone()];
    assert_eq!(fit(&hangul_first, &en(), 9), "\u{c774}\u{c11c}\u{c5f0} +2");
    assert_eq!(fit(&hangul_first, &en(), 7), "\u{c774}\u{2026} +2");
}

#[test]
fn fit_names_two_people_then_one_and_plus_one() {
    let two = demo_group()[..2].to_vec();
    for i18n in [en(), ko()] {
        assert_eq!(fit(&two, &i18n, 28), "Jiho Park, \u{c774}\u{c11c}\u{c5f0}");
        assert_eq!(fit(&two, &i18n, 17), "Jiho Park, \u{c774}\u{c11c}\u{c5f0}");
        assert_eq!(fit(&two, &i18n, 16), "Jiho Park +1");
        assert_eq!(fit(&two, &i18n, 8), "Jiho\u{2026} +1");
        assert_eq!(fit(&two, &i18n, 3), "Ji\u{2026}");
    }
    // One person: the name, cut if it must be.
    assert_eq!(fit(&names(1), &en(), 2), clip("Ann", 2));
}

#[test]
fn the_count_says_up_to_nine_then_nine_plus() {
    assert_eq!((count(1), count(9), count(10), count(12)), ("1".into(), "9".into(), "9+".into(), "9+".into()));
}

#[test]
fn a_group_dm_named_by_its_people_is_named_in_short_and_another_keeps_its_name() {
    let mut snapshot = World::demo().snapshot().clone();
    let at = snapshot.conversations.iter().position(|c| matches!(c.kind, ConversationKind::GroupDm { .. })).unwrap();
    let model = Model::new(snapshot.clone());
    let c = &model.conversations()[at];
    let people = people(&model, c).expect("the demo group DM is named by its people");
    assert_eq!(people.join(", "), c.name.unsanitized());
    // A name of Slack's handles (its people not all known): as it is.
    snapshot.conversations[at].name = Remote::new("ann, bob, cy");
    let model = Model::new(snapshot.clone());
    let c = &model.conversations()[at];
    assert_eq!(people_of(&model, at), None);
    assert_eq!(name(&model, &en(), c), "ann, bob, cy");
    // Someone not known: as it is too.
    let ConversationKind::GroupDm { users } = &mut snapshot.conversations[at].kind else { unreachable!() };
    users.push(UserId::new("U-nobody"));
    let model = Model::new(snapshot);
    assert_eq!(people_of(&model, at), None);
}

fn people_of(model: &Model, at: usize) -> Option<Vec<String>> {
    people(model, &model.conversations()[at])
}
