use super::*;
use slakio_core::i18n::Lang;
use slakio_core::model::UserId;
use slakio_core::sanitize::Remote;
use slakio_world::World;

fn model() -> Model {
    Model::new(World::demo().snapshot().clone())
}

fn ws() -> WorkspaceId {
    WorkspaceId::new("TDEMOA")
}

fn reaction(count: u32, mine: bool, users: &[&str]) -> ShownReaction {
    ShownReaction {
        name: Remote::new("tada").line(),
        count,
        mine,
        users: users.iter().map(|u| UserId::new(*u)).collect(),
    }
}

/// The tip over `r` in `lang`, with the emoji `:tada:`.
fn said(lang: Lang, r: &ShownReaction) -> String {
    tip(&I18n::new(lang), &reactors(&model(), &ws(), r, NAMES_MAX), ":tada:")
}

const ME: &str = "UDEMOA000";
const MINSU: &str = "UDEMOA001";
const JIHO: &str = "UDEMOA002";
const ALEX: &str = "UDEMOA005";

#[test]
fn one_two_or_three_names_in_exact_words() {
    let en = |r| said(Lang::En, &r);
    assert_eq!(en(reaction(1, false, &[MINSU])), "Minsu Kim reacted with :tada:");
    assert_eq!(en(reaction(2, false, &[MINSU, JIHO])), "Minsu Kim and Jiho Park reacted with :tada:");
    assert_eq!(
        en(reaction(3, false, &[MINSU, JIHO, ALEX])),
        "Minsu Kim, Jiho Park and Alex Morgan reacted with :tada:"
    );
    assert_eq!(en(reaction(2, true, &[ME, MINSU])), "You and Minsu Kim reacted with :tada:");
}

#[test]
fn the_user_first_then_others_counted() {
    let en = |r| said(Lang::En, &r);
    assert_eq!(
        en(reaction(7, true, &[MINSU, ME, JIHO, ALEX])),
        "You, Minsu Kim, Jiho Park and 4 others reacted with :tada:"
    );
    assert_eq!(en(reaction(2, false, &[MINSU])), "Minsu Kim and 1 other reacted with :tada:");
    assert_eq!(
        en(reaction(5, false, &[MINSU, JIHO, ALEX, "UDEMOA006"])),
        "Minsu Kim, Jiho Park, Alex Morgan and 2 others reacted with :tada:"
    );
    assert_eq!(en(reaction(1, true, &[ME])), "You reacted with :tada:");
    assert_eq!(en(reaction(1, true, &[])), "You reacted with :tada:", "mine, though nobody is named");
}

#[test]
fn nobody_named_says_how_many_people_never_nobody() {
    let r = reactors(&model(), &ws(), &reaction(3, false, &[]), NAMES_MAX);
    assert_eq!(tip(&I18n::new(Lang::En), &r, ":x:"), "3 people reacted with :x:");
    let r = reactors(&model(), &ws(), &reaction(1, false, &[]), NAMES_MAX);
    assert_eq!(tip(&I18n::new(Lang::En), &r, ":x:"), "1 person reacted with :x:");
    assert_eq!(
        said(Lang::Ko, &reaction(3, false, &[])),
        "3\u{BA85}\u{C774} :tada: \u{C774}\u{BAA8}\u{C9C0}\u{B85C} \u{BC18}\u{C751}\u{D588}\u{C2B5}\u{B2C8}\u{B2E4}"
    );
}

#[test]
fn unknown_people_are_counted_never_shown() {
    let r = reactors(&model(), &ws(), &reaction(3, false, &["UNOBODY1", MINSU, "UNOBODY2"]), NAMES_MAX);
    assert_eq!(r, Reactors { me: false, names: vec!["Minsu Kim".into()], others: 2, total: 3 });
    assert_eq!(
        said(Lang::En, &reaction(3, false, &["UNOBODY1", MINSU, "UNOBODY2"])),
        "Minsu Kim and 2 others reacted with :tada:"
    );
}

#[test]
fn more_named_than_counted_counts_who_is_named() {
    let r = reactors(&model(), &ws(), &reaction(1, false, &[MINSU, JIHO, ALEX, "UNOBODY1"]), NAMES_MAX);
    assert_eq!(r.total, 4);
    assert_eq!(r.others, 1);
}

#[test]
fn a_cached_mine_with_nobody_named_is_you_and_others() {
    assert_eq!(said(Lang::En, &reaction(3, true, &[])), "You and 2 others reacted with :tada:");
    assert_eq!(
        said(Lang::Ko, &reaction(3, true, &[])),
        "\u{B098} \u{C678} 2\u{BA85}\u{C774} :tada: \u{C774}\u{BAA8}\u{C9C0}\u{B85C} \u{BC18}\u{C751}\u{D588}\u{C2B5}\u{B2C8}\u{B2E4}"
    );
}

#[test]
fn ko_for_each_template() {
    let ko = |r| said(Lang::Ko, &r);
    // The particle, the emoji, then "reacted with it" in the house style.
    let tail = "\u{C774} :tada: \u{C774}\u{BAA8}\u{C9C0}\u{B85C} \u{BC18}\u{C751}\u{D588}\u{C2B5}\u{B2C8}\u{B2E4}";
    let nim = "\u{B2D8}";
    let others = |n: u32| format!(" \u{C678} {n}\u{BA85}{tail}");
    assert_eq!(
        ko(reaction(1, true, &[ME])),
        "\u{B0B4}\u{AC00} :tada: \u{C774}\u{BAA8}\u{C9C0}\u{B85C} \u{BC18}\u{C751}\u{D588}\u{C2B5}\u{B2C8}\u{B2E4}",
        "the user alone"
    );
    assert_eq!(ko(reaction(1, false, &[MINSU])), format!("Minsu Kim {nim}{tail}"));
    assert_eq!(ko(reaction(2, true, &[ME, MINSU])), format!("\u{B098}, Minsu Kim {nim}{tail}"));
    assert_eq!(ko(reaction(2, false, &[MINSU, JIHO])), format!("Minsu Kim {nim}, Jiho Park {nim}{tail}"));
    assert_eq!(
        ko(reaction(3, false, &[MINSU, JIHO, ALEX])),
        format!("Minsu Kim {nim}, Jiho Park {nim}, Alex Morgan {nim}{tail}")
    );
    assert_eq!(ko(reaction(3, true, &[])), format!("\u{B098}{}", others(2)));
    assert_eq!(ko(reaction(4, false, &[MINSU, JIHO])), format!("Minsu Kim {nim}, Jiho Park {nim}{}", others(2)));
    assert_eq!(
        ko(reaction(9, false, &[MINSU, JIHO, ALEX])),
        format!("Minsu Kim {nim}, Jiho Park {nim}, Alex Morgan {nim}{}", others(6))
    );
}

#[test]
fn a_hostile_display_name_is_sanitised() {
    let mut snapshot = World::demo().snapshot().clone();
    let minsu = snapshot.users.iter_mut().find(|u| u.id.as_str() == MINSU).unwrap();
    minsu.display_name = Remote::new("Evil\u{1b}[31m\u{202e}Name\nTwo");
    let model = Model::new(snapshot);
    let r = reactors(&model, &ws(), &reaction(1, false, &[MINSU]), NAMES_MAX);
    let name = &r.names[0];
    assert!(!name.chars().any(|c| c.is_control() || c == '\u{202e}'), "{name:?}");
    assert_eq!(name, Remote::new("Evil\u{1b}[31m\u{202e}Name\nTwo").line().as_str());
    // A blank display name falls back to the handle.
    let mut snapshot = World::demo().snapshot().clone();
    let jiho = snapshot.users.iter_mut().find(|u| u.id.as_str() == JIHO).unwrap();
    jiho.display_name = Remote::new("  ");
    let r = reactors(&Model::new(snapshot), &ws(), &reaction(1, false, &[JIHO]), NAMES_MAX);
    assert_eq!(r.names, ["jiho.park"]);
}

#[test]
fn the_names_line_lists_everyone_known() {
    let i18n = I18n::new(Lang::En);
    let all = |r: &ShownReaction| names_line(&i18n, &reactors(&model(), &ws(), r, usize::MAX));
    assert_eq!(all(&reaction(4, true, &[MINSU, ME, JIHO, ALEX])), "You, Minsu Kim, Jiho Park, Alex Morgan");
    assert_eq!(all(&reaction(6, false, &[MINSU, JIHO])), "Minsu Kim, Jiho Park and 4 others");
    assert_eq!(all(&reaction(2, false, &[])), "2 people");
    let ko = I18n::new(Lang::Ko);
    let r = reactors(&model(), &ws(), &reaction(3, false, &[MINSU]), usize::MAX);
    assert_eq!(names_line(&ko, &r), "Minsu Kim \u{C678} 2\u{BA85}");
    assert_eq!(names_line(&ko, &reactors(&model(), &ws(), &reaction(2, false, &[]), usize::MAX)), "2\u{BA85}");
}

/// 2027-01-03 23:30 UTC, a Sunday: Monday the 4th nine hours east.
const END: u64 = 1_799_019_000;

#[test]
fn until_names_the_weekday_day_month_and_time_in_the_zone() {
    let (en, ko) = (I18n::new(Lang::En), I18n::new(Lang::Ko));
    let seoul = Zone::fixed(9 * 3600).unwrap();
    assert_eq!(until(&en, &Zone::utc(), END), "Until Sun 3 January, 23:30");
    assert_eq!(until(&en, &seoul, END), "Until Mon 4 January, 08:30");
    // Month, day, (weekday), time, then "until".
    assert_eq!(until(&ko, &Zone::utc(), END), "1\u{C6D4} 3\u{C77C} (\u{C77C}) 23:30\u{AE4C}\u{C9C0}");
    assert_eq!(until(&ko, &seoul, END), "1\u{C6D4} 4\u{C77C} (\u{C6D4}) 08:30\u{AE4C}\u{C9C0}");
    assert_eq!(until(&en, &Zone::utc(), 0), "Until Thu 1 January, 00:00");
    assert_eq!(until(&en, &Zone::utc(), END + 330 * 86_400), "Until Mon 29 November, 23:30");
}

#[test]
fn a_status_line_has_its_emoji_text_and_end() {
    let en = I18n::new(Lang::En);
    let utc = Zone::utc();
    let s = |emoji: &str, text: &str, expires| Status { emoji: emoji.into(), text: text.into(), expires };
    assert_eq!(
        status_line(&en, &utc, &s("palm_tree", "On holiday", Some(END)), END).as_deref(),
        Some("\u{1F334} On holiday \u{b7} Until Sun 3 January, 23:30")
    );
    let line = status_line(&en, &utc, &s("party-blob", "Celebrating", None), END).unwrap();
    assert_eq!(line, ":party-blob: Celebrating");
    assert!(!line.contains(" \u{b7} "), "no end, no until");
    assert_eq!(status_line(&en, &utc, &s("palm_tree", "On holiday", Some(END)), END + 1), None, "ended");
    assert_eq!(
        status_line(&en, &utc, &s("palm_tree", " ", Some(END)), 0).as_deref(),
        Some("\u{1F334} \u{b7} Until Sun 3 January, 23:30"),
        "blank text: the emoji and its end"
    );
    let hostile = status_line(&en, &utc, &s("x", "a\u{1b}[2Jb\u{7}", None), 0).unwrap();
    assert!(!hostile.chars().any(char::is_control), "{hostile:?}");
}
