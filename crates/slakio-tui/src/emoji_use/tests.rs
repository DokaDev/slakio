use super::*;

const DAY: u64 = 24 * 60 * 60;
const NOW: u64 = 1_800_000_000;

fn ws(id: &str) -> WorkspaceId {
    WorkspaceId::new(id)
}

fn name(n: &str) -> EmojiName {
    EmojiName::parse(n).unwrap()
}

fn all(_: &str) -> bool {
    true
}

#[test]
fn frequently_used_is_local_capped_and_topped_up_from_defaults() {
    let mut uses = EmojiUse::default();
    let a = ws("T1");
    // Nothing learnt: the defaults, in their order.
    assert_eq!(uses.top(&a, 8, NOW, all), DEFAULTS);
    uses.sent(&a, &name("rocket"), NOW);
    uses.sent(&a, &name("rocket"), NOW);
    // `thumbsup` is Slack's `+1`: counted under that name, never offered twice.
    uses.sent(&a, &name("thumbsup"), NOW);
    assert_eq!(uses.top(&a, 8, NOW, all), ["rocket", "+1", "eyes", "white_check_mark", "pray", "joy", "tada", "heart"]);
    // Per workspace: another one learnt nothing.
    assert_eq!(uses.top(&ws("T2"), 3, NOW, all), ["eyes", "white_check_mark", "pray"]);
    // A name the caller rejects (a custom emoji gone from the workspace) is skipped.
    uses.sent(&a, &name("party_parrot"), NOW);
    let top = uses.top(&a, 3, NOW, |n| n != "party_parrot");
    assert_eq!(top, ["rocket", "+1", "eyes"]);
    // At most MAX names: the lowest scores go.
    for i in 0..(MAX + 10) {
        uses.seen_mine(&a, Ts(1), &name(&format!("e{i:02}")), NOW + 1);
    }
    let list = uses.list(&a).unwrap();
    assert_eq!(list.len(), MAX);
    assert!(list.get("rocket").is_some() && list.get("+1").is_some(), "the best stay");
    // No message or conversation in what is written: names, scores, times.
    let text = list.render();
    assert!(text.lines().skip(1).all(|l| l.split('\t').count() == 3), "{text}");
}

#[test]
fn scores_decay_with_a_half_life_of_fourteen_days_and_ties_go_to_the_latest() {
    let mut f = Frecency::default();
    f.add("old", 1.0, NOW - 28 * DAY);
    f.add("old", 1.0, NOW - 28 * DAY);
    f.add("new", 0.75, NOW);
    // 2.0 four weeks ago is 0.5 now: below 0.75 sent today.
    assert!((f.get("old").unwrap().decayed(NOW) - 0.5).abs() < 1e-6);
    assert_eq!(f.ranked(NOW), ["new", "old"]);
    // Equal scores now: the one used last comes first.
    let mut f = Frecency::default();
    f.add("a", 1.0, NOW - 14 * DAY);
    f.add("b", SEEN, NOW);
    f.add("b", SEEN, NOW);
    assert_eq!(f.ranked(NOW), ["b", "a"]);
    // Adding later decays what was there first.
    f.add("a", 1.0, NOW);
    assert!((f.get("a").unwrap().score - 1.5).abs() < 1e-6);
    assert_eq!(f.get("a").unwrap().last, NOW);
}

#[test]
fn a_reaction_of_ones_own_seen_counts_once_per_message_and_emoji() {
    let mut uses = EmojiUse::default();
    let a = ws("T1");
    uses.seen_mine(&a, Ts(1), &name("eyes"), NOW);
    uses.seen_mine(&a, Ts(1), &name("eyes"), NOW);
    uses.seen_mine(&a, Ts(2), &name("eyes"), NOW);
    uses.seen_mine(&a, Ts(1), &name("tada"), NOW);
    let list = uses.list(&a).unwrap();
    assert!((list.get("eyes").unwrap().score - 2.0 * SEEN).abs() < 1e-6);
    assert!((list.get("tada").unwrap().score - SEEN).abs() < 1e-6);
}

#[test]
fn a_list_is_written_only_once_read_and_what_was_learnt_before_is_added_in() {
    let mut uses = EmojiUse::default();
    let a = ws("T1");
    uses.sent(&a, &name("eyes"), NOW);
    assert!(uses.take_changed().is_empty(), "not before its file was read");
    assert_eq!(uses.unread(), std::slice::from_ref(&a));
    let mut file = Frecency::default();
    file.add("eyes", 2.0, NOW);
    file.add("tada", 1.0, NOW);
    uses.read(&a, &file, NOW);
    assert!(uses.unread().is_empty());
    let list = uses.list(&a).unwrap();
    assert!((list.get("eyes").unwrap().score - 3.0).abs() < 1e-6);
    let changed = uses.take_changed();
    assert_eq!(changed.len(), 1);
    assert_eq!(Frecency::parse(&changed[0].1), *uses.list(&a).unwrap());
    assert!(uses.take_changed().is_empty(), "written once");
    // Wanted, read empty, nothing learnt: nothing to write.
    uses.want(&ws("T2"));
    uses.read(&ws("T2"), &Frecency::default(), NOW);
    assert!(uses.take_changed().is_empty());
}

#[test]
fn a_file_is_read_line_by_line_and_garbage_is_nothing() {
    let mut f = Frecency::default();
    f.add("+1", 1.5, NOW);
    f.add("party-parrot", 0.25, NOW - DAY);
    assert_eq!(Frecency::parse(&f.render()), f);
    assert!(Frecency::parse("\u{0}\u{1}not a list").is_empty());
    let text = "eyes\t1\t5\nbad name\t1\t5\nthumbsup\t1\t5\nx\t-1\t5\ny\tNaN\t5\nz\t1\n:a:\t1\t5\nok\t2\t7\textra\n";
    let f = Frecency::parse(text);
    // Only names written as Slack keeps them, a score of 0 or more, a time.
    assert_eq!(f.ranked(10), ["eyes"]);
}

#[test]
fn a_last_use_in_the_future_is_read_as_now_so_it_decays() {
    let mut uses = EmojiUse::default();
    let a = ws("T1");
    uses.read(&a, &Frecency::parse("eyes\t1\t99999999999\n"), NOW);
    let e = uses.list(&a).unwrap().get("eyes").unwrap();
    assert_eq!(e.last, NOW);
    assert!((e.decayed(NOW + 28 * DAY) - 0.25).abs() < 1e-6, "{e:?}");
}

#[test]
fn the_reactions_counted_as_seen_stay_bounded_the_oldest_go_first() {
    let mut uses = EmojiUse::default();
    let a = ws("T1");
    let eyes = name("eyes");
    for i in 0..=SEEN_MAX as u64 {
        uses.seen_mine(&a, Ts(i + 1), &eyes, NOW);
    }
    assert!(uses.seen.len() <= SEEN_MAX && uses.seen_order.len() == uses.seen.len(), "{}", uses.seen.len());
    let score = |u: &EmojiUse| u.list(&a).unwrap().get("eyes").unwrap().score;
    let before = score(&uses);
    uses.seen_mine(&a, Ts(SEEN_MAX as u64 + 1), &eyes, NOW);
    assert_eq!(score(&uses), before, "the latest one is still counted once");
    uses.seen_mine(&a, Ts(1), &eyes, NOW);
    assert!(score(&uses) > before, "the oldest was forgotten, and counts again");
}
