//! Whom the list of people to mention offers beyond those met in this run: people kept from
//! earlier runs, and those a conversation's messages name by id only, whom Slack is asked for
//! once. They follow the people of the conversation, and move no row of a list that is open.

#[path = "support/demo.rs"]
mod demo;
#[path = "support/mentions.rs"]
mod mentions;
#[path = "support/posting.rs"]
mod posting;
#[path = "support/scripted.rs"]
mod scripted;

use mentions::{
    composer, enter, idle, names, on, person, picked, press, read_after, said, typed, with_people, with_snapshot,
    writing,
};
use posting::{ch, here, key, me, newest_ts, posts, push_live, sent_texts, slack_message};
use ratatui::crossterm::event::KeyCode;
use scripted::Scripted;
use slakio_core::backend::{Command, Envelope, Event, FailKind, Generation, Live, NAMES_MAX, Snapshot};
use slakio_core::i18n::Label;
use slakio_core::model::{Conversation, ConversationId, ConversationKind, Reaction, Target, Ts, User, UserId};
use slakio_core::sanitize::Remote;

/// `live` comes, a frame after it.
fn live(s: &mut Scripted, live: Live) {
    s.b.push(Envelope { generation: Generation::PUSHED, event: Event::Live(Box::new(live)) });
    s.pump();
    s.d.screen();
}

/// Someone of the first workspace: `id`, going by `name`.
fn who(s: &Scripted, id: &str, name: &str) -> User {
    let people: Vec<User> = s.d.app.model.people(here(s).workspace()).cloned().collect();
    person(&people, id, &name.to_lowercase().replace(' ', "."), name)
}

/// The cache hands on `people` (id, name), the one named last first.
fn kept(s: &mut Scripted, people: &[(&str, &str)]) {
    let users = people.iter().map(|(id, name)| who(s, id, name)).collect();
    let workspace = here(s).workspace().clone();
    live(s, Live::Kept { workspace, users });
}

/// `text` by `user` comes into `at`, the newest there; `reacted`: who reacted to it.
fn says(s: &mut Scripted, at: &Target, user: &str, text: &str, reacted: &[&str]) {
    let ts = Ts(newest_ts(s).0 + 1_000_000);
    let users: Vec<UserId> = reacted.iter().map(|id| UserId::new(*id)).collect();
    let count = users.len() as u32;
    let mut m = slack_message(ts, &UserId::new(user), text, None);
    if count > 0 {
        m.reactions = vec![Reaction { name: Remote::new("eyes"), count, mine: false, users }];
    }
    push_live(s, at, m);
}

/// The ids Slack was asked for, a list per request.
fn asked(s: &Scripted) -> Vec<Vec<String>> {
    let ids = |c: &Command| match c {
        Command::Names { who } => Some(who.iter().map(|w| w.id().as_str().to_string()).collect()),
        _ => None,
    };
    s.b.log.iter().chain(&s.b.held).filter_map(|r| ids(&r.command)).collect()
}

/// Clear the composer, the list with it, and type `text` anew.
fn again(s: &mut Scripted, text: &str) {
    press(s, "ctrl+u");
    typed(s, text);
}

/// Someone who wrote in the conversation of `s`, not the user.
fn writer(s: &Scripted) -> String {
    let me = me(s, &here(s));
    let messages = s.d.app.focused_pane().expect("a pane").messages();
    let by = messages.iter().map(|m| &m.user).find(|u| **u != me && !u.as_str().contains('~'));
    by.expect("someone wrote").as_str().to_string()
}

#[test]
fn people_kept_follow_everyone_met_in_this_run_the_last_named_first() {
    let more = |p: &[User]| {
        let app = User { bot: true, ..person(p, "U0ZAPP", "zq.app", "Zq App") };
        vec![person(p, "U0ZRUN", "zq.run", "Zq Run"), app]
    };
    let mut s = with_people(more, "backend");
    kept(&mut s, &[("U0ZLATE", "Zq Zoe"), ("U0ZEARLY", "Zq Ann")]);
    typed(&mut s, "@zq");
    assert_eq!(names(&s), ["Zq Run", "Zq App", "Zq Zoe", "Zq Ann"]);
    again(&mut s, "@zq an");
    assert_eq!(on(&s).as_deref(), Some("@Zq Ann"));
    enter(&mut s);
    typed(&mut s, "hi");
    s.d.now += std::time::Duration::from_secs(1);
    enter(&mut s);
    assert_eq!(sent_texts(&s), ["<@U0ZEARLY> hi"]);
}

/// However many people are kept, and however well their names fit what is typed, the list starts
/// as it would without them and highlights whom it would: a word that is only inside the name of
/// someone met in this run (`@insu`) does not become a stranger whose name begins with it.
#[test]
fn a_longer_list_starts_as_the_short_one() {
    let words = ["", "m", "mi", "insu", "kim", "su", "a", "jo", "\u{BBFC}", "\u{1100}", "\u{314E}", "zz"];
    let mut s = writing("backend");
    let mut short = Vec::new();
    for word in words {
        again(&mut s, &format!("@{word}"));
        short.push((s.d.app.mention_names().unwrap_or_default(), on(&s)));
    }
    let more: Vec<(String, String)> = (words.iter().filter(|w| !w.is_empty()).enumerate())
        .flat_map(|(i, w)| (0..20).map(move |k| (format!("U0K{i:02}{k:02}"), format!("{w}{k} Kept"))))
        .collect();
    let more: Vec<(&str, &str)> = more.iter().map(|(id, name)| (id.as_str(), name.as_str())).collect();
    kept(&mut s, &more);
    for (word, (names, on_before)) in words.iter().zip(short) {
        again(&mut s, &format!("@{word}"));
        let now = s.d.app.mention_names().unwrap_or_default();
        // As many as fit are shown.
        assert!(now.len() > names.len() || names.len() == 8, "@{word}: {now:?}");
        assert_eq!(now[..names.len()], names, "@{word}");
        assert!(names.is_empty() || on(&s) == on_before, "@{word}: {:?}, not {on_before:?}", on(&s));
    }
}

/// The name this run knows goes before an old one, and an account known to be deactivated is
/// never offered: said by this run, by an earlier one that this one does not contradict, or by a
/// live change.
#[test]
fn the_newest_name_is_offered_and_no_one_whose_account_is_deactivated() {
    let more = |p: &[User]| {
        let back = User { deactivated: Some(false), ..person(p, "U0ZBACK", "zq.back", "Zq Back") };
        vec![person(p, "U0ZNEW", "zq.new", "Zq New"), person(p, "U0ZGONE", "zq.gone", "Zq Gone"), back]
    };
    let mut s = with_people(more, "backend");
    let left = |u: User| User { deactivated: Some(true), ..u };
    let real = |u: User| User { real_name: Some(Remote::new("Xanthe Bell")), ..u };
    let users = vec![
        real(who(&s, "U0ZNEW", "Zq Old")),
        left(who(&s, "U0ZGONE", "Zq Gone")),
        left(who(&s, "U0ZBACK", "Zq Back")),
        left(who(&s, "U0ZLEFT", "Zq Left")),
        who(&s, "U0ZSTAY", "Zq Stay"),
        who(&s, "U0ZLEAVE", "Zq Leave"),
    ];
    let workspace = here(&s).workspace().clone();
    live(&mut s, Live::Kept { workspace: workspace.clone(), users });
    typed(&mut s, "@zq");
    assert_eq!(names(&s), ["Zq Back", "Zq New", "Zq Stay", "Zq Leave"]);
    again(&mut s, "@xanthe");
    assert_eq!(names(&s), ["Zq New"], "found by the real name an earlier run knew");
    let users = vec![left(who(&s, "U0ZLEAVE", "Zq Leave")), who(&s, "U0ZSTAY", "Zq Stays")];
    live(&mut s, Live::People { workspace, users });
    again(&mut s, "@zq");
    assert_eq!(names(&s), ["Zq Back", "Zq New", "Zq Stays"]);
}

#[test]
fn who_reacted_or_is_mentioned_here_comes_after_who_wrote_and_before_dms() {
    let more = |s: &mut Snapshot| {
        let people = s.users.clone();
        let who = |id: &str, name: &str| person(&people, id, &name.to_lowercase().replace(' ', "."), name);
        s.users.extend([
            who("U0ZA", "Zq Alone"),
            who("U0ZD", "Zq Dm"),
            who("U0ZM", "Zq Mentioned"),
            who("U0ZR", "Zq Reacted"),
            who("U0ZW", "Zq Wrote"),
        ]);
        let dm = |c: &Conversation| matches!(c.kind, ConversationKind::Dm { .. }) && c.workspace == people[0].workspace;
        let like = s.conversations.iter().find(|c| dm(c)).expect("a DM").clone();
        let kind = ConversationKind::Dm { user: UserId::new("U0ZD") };
        let id = ConversationId::new("D0ZD");
        s.conversations.push(Conversation { id, kind, latest: Some(Ts(u64::MAX / 4)), ..like });
    };
    let mut s = with_snapshot(more, "backend");
    let at = here(&s);
    says(&mut s, &at, "U0ZW", "hi", &[]);
    let by = writer(&s);
    says(&mut s, &at, &by, "ask <@U0ZM> and <@U0ZKEPT>", &[]);
    let by = writer(&s);
    says(&mut s, &at, &by, "done", &["U0ZR", "U0ZW"]);
    kept(&mut s, &[("U0ZOTHER", "Zq Other"), ("U0ZKEPT", "Zq Kept")]);
    typed(&mut s, "@zq");
    let order = ["Zq Wrote", "Zq Reacted", "Zq Kept", "Zq Mentioned", "Zq Dm", "Zq Alone", "Zq Other"];
    assert_eq!(names(&s), order, "someone kept who is named here too");
}

/// O GA EUN, O SI WON and O SI U: with each syllable of the last one someone else is on top.
const OHS: [(&str, &str); 3] = [
    ("U0OHGAEUN", "\u{C624}\u{AC00}\u{C740}"),
    ("U0OHSIWON", "\u{C624}\u{C2DC}\u{C6D0}"),
    ("U0OHSIU", "\u{C624}\u{C2DC}\u{C6B0}"),
];

/// An `Enter` that comes with a syllable, or right after it, is not about whom only an earlier
/// run met: the writer has not seen them, and may mean someone slakio does not know. It picks no
/// one, then or later, however long it is held; they stay highlighted, and the next one picks.
/// Someone on screen already is picked at once, as anyone is.
#[test]
fn an_enter_that_comes_with_a_syllable_picks_no_one_only_an_earlier_run_met() {
    let word = OHS[2].1;
    for count in 1..=3 {
        let typed_so_far: String = word.chars().take(count - 1).collect();
        let last = word.chars().nth(count - 1).expect("a syllable");
        // Someone else on top before the last syllable, or the same one already.
        for (kept_here, seen) in [(&OHS[..], false), (&OHS[2..], count > 1)] {
            for (gap, enter_first) in [(0, false), (0, true), (5, false), (20, false), (45, false)] {
                let what = format!("{count}, seen: {seen}, {gap} ms, {enter_first}");
                let mut s = writing("backend");
                kept(&mut s, kept_here);
                typed(&mut s, &format!("@{typed_so_far}"));
                let enter_key = key(KeyCode::Enter);
                match (gap, enter_first) {
                    (0, false) => read_after(&mut s, 80, vec![ch(last), enter_key.clone()]),
                    (0, true) => read_after(&mut s, 80, vec![enter_key.clone(), ch(last)]),
                    _ => {
                        read_after(&mut s, 80, vec![ch(last)]);
                        read_after(&mut s, gap, vec![enter_key.clone()]);
                    }
                }
                idle(&mut s, 60);
                if seen || gap == 45 {
                    assert_eq!((picked(&s).len(), posts(&s).len()), (1, 0), "{what}: on screen when it came");
                    continue;
                }
                let top = kept_here[count.min(kept_here.len()) - 1].1;
                for _ in 0..40 {
                    read_after(&mut s, 30, vec![enter_key.clone()]);
                }
                idle(&mut s, 1000);
                assert_eq!(composer(&s), format!("@{typed_so_far}{last}"), "{what}");
                assert_eq!((picked(&s).len(), posts(&s).len()), (0, 0), "{what}");
                assert_eq!(on(&s), Some(format!("@{top}")), "{what}: there to pick");
                enter(&mut s);
                assert_eq!((picked(&s), posts(&s).len()), (vec![format!("@{top}")], 0), "{what}: the next one");
                typed(&mut s, "ok");
                s.d.now += std::time::Duration::from_secs(1);
                enter(&mut s);
                let id = kept_here.iter().find(|(_, name)| *name == top).expect("kept").0;
                assert_eq!(sent_texts(&s), [format!("<@{id}> ok")], "{what}");
            }
        }
    }
}

/// Written on without a look, such a word mentions no one: that is said before the text goes.
/// `Tab` is no different, and its next press needs no wait. Someone the conversation names is one
/// of its people: picked by the `Enter` that came with their syllable.
#[test]
fn a_word_no_one_was_picked_for_is_said_before_it_goes() {
    let last = '\u{C624}';
    let mut s = writing("backend");
    kept(&mut s, &OHS);
    typed(&mut s, "@");
    read_after(&mut s, 80, vec![ch(last), key(KeyCode::Enter)]);
    typed(&mut s, " ok");
    s.d.now += std::time::Duration::from_secs(1);
    enter(&mut s);
    assert!(posts(&s).is_empty() && said(&s, Label::MentionNoOne), "{}", s.d.status_line());
    s.d.now += std::time::Duration::from_secs(1);
    enter(&mut s);
    assert_eq!(sent_texts(&s), [format!("@{last} ok")]);

    let tab = ratatui::crossterm::event::Event::Key(slakio_tui::keymap::parse_keys("tab").unwrap()[0].to_event());
    let mut s = writing("backend");
    kept(&mut s, &OHS);
    typed(&mut s, "@");
    read_after(&mut s, 80, vec![ch(last), tab]);
    idle(&mut s, 60);
    assert!(picked(&s).is_empty() && on(&s).is_some());
    press(&mut s, "tab");
    assert_eq!(picked(&s), [format!("@{}", OHS[0].1)]);

    let mut s = writing("backend");
    let (at, by) = (here(&s), writer(&s));
    says(&mut s, &at, &by, "ask <@U0OHSIU>", &[]);
    kept(&mut s, &OHS);
    typed(&mut s, "@");
    read_after(&mut s, 80, vec![ch(last), key(KeyCode::Enter)]);
    idle(&mut s, 60);
    assert_eq!((picked(&s), posts(&s).len()), (vec![format!("@{}", OHS[2].1)], 0));
}

/// A list that found no one has no row that could move: whoever comes is in it at once, no one
/// highlighted, so the `Enter` that was to keep the text picks no one. One that hid stays hidden.
#[test]
fn a_list_that_found_no_one_shows_whoever_comes() {
    let found = |text: &str, by_lookup: bool| {
        let mut s = writing("backend");
        let (at, by) = (here(&s), writer(&s));
        says(&mut s, &at, &by, "ask <@U0ZASKED>", &[]);
        typed(&mut s, text);
        if !by_lookup {
            kept(&mut s, &[("U0ZASKED", "Zq Asked")]);
            return s;
        }
        let i = s.b.held.iter().position(|r| matches!(r.command, Command::Names { .. })).expect("asked");
        let id = s.b.held.remove(i).id;
        let users = vec![who(&s, "U0ZASKED", "Zq Asked")];
        s.b.push(Envelope { generation: id, event: Event::Names { users } });
        s.pump();
        s.d.screen();
        s
    };
    for by_lookup in [true, false] {
        let mut s = found("@zq", by_lookup);
        assert_eq!((names(&s), on(&s)), (vec!["Zq Asked".to_string()], None));
        enter(&mut s);
        assert!(picked(&s).is_empty() && said(&s, Label::MentionChoose), "{}", s.d.status_line());
        s.d.now += std::time::Duration::from_secs(1);
        press(&mut s, "down enter");
        assert_eq!((picked(&s), posts(&s).len()), (vec!["@Zq Asked".to_string()], 0));
        // Typed on, they are highlighted as anyone is.
        let mut s = found("@zq", by_lookup);
        typed(&mut s, " a");
        assert_eq!(on(&s).as_deref(), Some("@Zq Asked"));
        assert!(found("@zq hello", by_lookup).d.app.mention_names().is_none(), "text by then");
    }
}

/// The lookup's answer: `id` is `name`.
fn named(s: &mut Scripted, id: &str, name: &str) {
    let i = s.b.held.iter().position(|r| matches!(r.command, Command::Names { .. })).expect("asked");
    let asked = s.b.held.remove(i).id;
    let users = vec![who(s, id, name)];
    s.b.push(Envelope { generation: asked, event: Event::Names { users } });
    s.pump();
    s.d.screen();
}

/// They came while the list still had rows, which stay; the letter that leaves it none finds them.
#[test]
fn a_letter_that_leaves_no_one_finds_whoever_came_since_the_list_opened() {
    for by_lookup in [true, false] {
        for apart in [true, false] {
            let mut s = with_people(|p| vec![person(p, "U0ZRUN", "zq.run", "Zq Run")], "backend");
            let (at, by) = (here(&s), writer(&s));
            says(&mut s, &at, &by, "ask <@U0ZASKED>", &[]);
            typed(&mut s, "@z");
            let before = names(&s);
            if by_lookup {
                named(&mut s, "U0ZASKED", "Zz Asked");
            } else {
                kept(&mut s, &[("U0ZASKED", "Zz Asked")]);
            }
            assert_eq!(names(&s), before, "no row moves");
            if apart {
                typed(&mut s, "z");
                assert_eq!((names(&s), on(&s)), (vec!["Zz Asked".to_string()], Some("@Zz Asked".to_string())));
                s.d.now += std::time::Duration::from_secs(1);
                enter(&mut s);
                assert_eq!(picked(&s), ["@Zz Asked"]);
            } else {
                // No one has seen them yet: the `Enter` that comes with the letter picks no one.
                read_after(&mut s, 200, vec![ch('z'), key(KeyCode::Enter)]);
                idle(&mut s, 300);
                assert!(picked(&s).is_empty() && s.d.app.mention_names().is_some());
            }
            assert!(posts(&s).is_empty());
        }
    }
}

/// A blank typed on after no one was found says nothing of someone who came since.
#[test]
fn someone_who_came_is_found_by_a_name_of_two_words() {
    let mut s = with_people(|p| vec![person(p, "U0ZRUN", "zq.run", "Zq Run")], "backend");
    typed(&mut s, "@zq");
    kept(&mut s, &[("U0ZASKED", "Zq Asked")]);
    typed(&mut s, " a");
    assert_eq!(names(&s), ["Zq Asked"]);
    typed(&mut s, "sk");
    assert_eq!(names(&s), ["Zq Asked"]);
}

/// "No one found" is up, the answer fills the list, and a letter comes with its `Enter` before the
/// list that filled was seen: no one is picked. Once it was, they are, as from any list.
#[test]
fn an_enter_just_after_the_list_filled_picks_no_one() {
    for (seen, want) in [(5, 0), (200, 1)] {
        let mut s = writing("backend");
        let (at, by) = (here(&s), writer(&s));
        says(&mut s, &at, &by, "ask <@U0ZASKED>", &[]);
        typed(&mut s, "@z");
        typed(&mut s, "q");
        s.d.now += std::time::Duration::from_millis(500);
        s.d.screen();
        named(&mut s, "U0ZASKED", "Zqa Asked");
        read_after(&mut s, seen, vec![ch('a'), key(KeyCode::Enter)]);
        idle(&mut s, 300);
        assert_eq!((picked(&s).len(), posts(&s).len()), (want, 0), "{seen} ms after it filled");
    }
}

/// Whoever comes while the list is open joins at the next `@`: not on the next letter either.
#[test]
fn people_who_come_while_the_list_is_open_move_no_row() {
    let mut s = with_people(|p| vec![person(p, "U0ZRUN", "zq.run", "Zq Run")], "backend");
    let at = here(&s);
    let by = writer(&s);
    says(&mut s, &at, &by, "ask <@U0ZASKED>", &[]);
    typed(&mut s, "@z");
    let before = names(&s);
    press(&mut s, "down");
    let chosen = on(&s);
    kept(&mut s, &[("U0ZKEPT", "Zq Kept")]);
    let (workspace, reacted) = (at.workspace().clone(), who(&s, "U0ZREACT", "Zq Aaron"));
    live(&mut s, Live::Named { workspace, users: vec![reacted] });
    let i = s.b.held.iter().position(|r| matches!(r.command, Command::Names { .. })).expect("asked");
    let id = s.b.held.remove(i).id;
    let users = vec![who(&s, "U0ZASKED", "Zq Asked")];
    s.b.push(Envelope { generation: id, event: Event::Names { users } });
    s.pump();
    s.d.screen();
    assert_eq!((names(&s), on(&s)), (before, chosen));
    typed(&mut s, "q");
    assert_eq!(names(&s), ["Zq Run"], "nor as it is typed on");
    again(&mut s, "@zq");
    assert_eq!(names(&s), ["Zq Asked", "Zq Aaron", "Zq Run", "Zq Kept"]);
}

/// Slack is asked once for the people a conversation names by id only, its threads counted with
/// it, whatever comes of it; a conversation that names no such person asks nothing.
#[test]
fn slack_is_asked_who_they_are_once_per_conversation() {
    let mut s = writing("backend");
    typed(&mut s, "@");
    assert_eq!(asked(&s), Vec::<Vec<String>>::new(), "everyone is known: nothing to ask");
    press(&mut s, "backspace");
    let at = here(&s);
    let (by, me) = (writer(&s), me(&s, &at));
    kept(&mut s, &[("U0KEPT", "Old Name")]);
    let not_asked = format!("<@{me}> <@{by}> <@USLACKBOT> <@B0BOT> <@U0lower>");
    says(&mut s, &at, &by, &format!("first <@U0FIRST> {not_asked}"), &[]);
    says(&mut s, &at, &by, "then <@U0KEPT> <@U0FIRST|label>", &["U0REACTED"]);
    says(&mut s, &at, &by, "last <@U0LAST>", &[]);
    assert_eq!(asked(&s).len(), 0, "nothing is asked before the list opens");
    typed(&mut s, "@");
    // The newest first; one an earlier run named, last.
    assert_eq!(asked(&s), [["U0LAST", "U0FIRST", "U0REACTED", "U0KEPT"]]);
    typed(&mut s, "zz");
    again(&mut s, "@");
    assert_eq!(asked(&s).len(), 1, "on its way: not again");
    let i = s.b.held.iter().position(|r| matches!(r.command, Command::Names { .. })).expect("held");
    s.b.fail(i, FailKind::Network);
    s.pump();
    says(&mut s, &at, &by, "<@U0LATER>", &[]);
    again(&mut s, "@");
    assert_eq!(asked(&s).len(), 0, "nor once it failed, nor for someone new");
}

/// With nobody known but the user there is no list to show, and Slack is asked all the same: the
/// next `@` lists them.
#[test]
fn slack_is_asked_who_they_are_with_nobody_to_list_yet() {
    let alone = |s: &mut Snapshot| {
        let me = s.workspaces[0].me.clone();
        s.users.retain(|u| u.id == me);
    };
    let mut s = with_snapshot(alone, "backend");
    let at = here(&s);
    let (me, like) = (me(&s, &at), slakio_world::World::demo().snapshot().users.clone());
    says(&mut s, &at, me.as_str(), "ask <@U0NONAME>", &[]);
    typed(&mut s, "@");
    assert!(s.d.app.mention_names().is_none(), "nobody to list");
    assert_eq!(asked(&s).concat().first().map(String::as_str), Some("U0NONAME"));
    let i = s.b.held.iter().position(|r| matches!(r.command, Command::Names { .. })).expect("held");
    let id = s.b.held.remove(i).id;
    let users = vec![person(&like, "U0NONAME", "zq.found", "Zq Found")];
    s.b.push(Envelope { generation: id, event: Event::Names { users } });
    s.pump();
    again(&mut s, "@");
    assert_eq!(names(&s), ["Zq Found"]);
}

#[test]
fn a_thread_counts_with_its_conversation() {
    let mut s = Scripted::posting();
    s.writing("long-threads");
    s.keys("esc g g enter");
    s.answer_reads();
    s.keys("i");
    let thread = here(&s);
    assert!(matches!(thread, Target::Thread { .. }));
    let by = writer(&s);
    says(&mut s, &thread, &by, "<@U0INTHREAD>", &[]);
    typed(&mut s, "@");
    assert_eq!(asked(&s), [["U0INTHREAD"]]);
    press(&mut s, "esc ctrl+u esc h");
    s.keys("i");
    let whole = here(&s);
    assert!(matches!(whole, Target::Conversation { .. }), "{whole:?}");
    let by = writer(&s);
    says(&mut s, &whole, &by, "<@U0INCHANNEL>", &[]);
    typed(&mut s, "@");
    assert_eq!(asked(&s).len(), 1);
}

#[test]
fn at_most_one_request_s_worth_of_people_is_asked_for() {
    let mut s = writing("backend");
    let (at, by) = (here(&s), writer(&s));
    for k in 0..3 {
        let text: String = (0..40).map(|i| format!("<@U0N{:03}> ", k * 40 + i)).collect();
        says(&mut s, &at, &by, &text, &[]);
    }
    typed(&mut s, "@");
    let asked = asked(&s);
    assert_eq!((asked.len(), asked[0].len()), (1, NAMES_MAX));
    assert!(!asked[0].iter().any(|id| id.as_str() < "U0N040"), "the newest messages' people");
}

/// With the network off nothing is asked, and the conversation is not marked: it is asked for
/// once the network is on again.
#[test]
fn nothing_is_asked_while_the_network_is_off() {
    let mut s = writing("backend");
    let (at, by) = (here(&s), writer(&s));
    says(&mut s, &at, &by, "<@U0NONAME>", &[]);
    s.d.app.model.net.off = true;
    typed(&mut s, "@");
    assert_eq!(asked(&s).len(), 0);
    s.d.app.model.net.off = false;
    again(&mut s, "@");
    assert_eq!(asked(&s), [["U0NONAME"]]);
}

/// A message that mentions someone only an earlier run knew says their name, and that they are an
/// app when they are.
#[test]
fn a_mention_of_someone_kept_is_drawn_by_name() {
    let mut s = writing("backend");
    let (at, by) = (here(&s), writer(&s));
    says(&mut s, &at, &by, "ask <@U0ZKEPT> or <@U0ZAPP>", &[]);
    assert!(s.d.screen().contains("U0ZKEPT"), "by the id at first");
    let users = vec![who(&s, "U0ZKEPT", "Zq Kept"), User { bot: true, ..who(&s, "U0ZAPP", "Zq Helper") }];
    live(&mut s, Live::Kept { workspace: at.workspace().clone(), users });
    let screen = s.d.screen();
    assert!(screen.contains("ask @Zq Kept or @Zq Helper app"), "{screen}");
}

/// A workspace shown from the cache, Slack not answering yet, asks for nobody: the conversation is
/// still to be asked for once it has.
#[test]
fn nothing_is_asked_before_slack_has_answered() {
    let mut s = writing("backend");
    let (at, by) = (here(&s), writer(&s));
    says(&mut s, &at, &by, "<@U0NONAME>", &[]);
    let snapshot = slakio_world::World::demo().snapshot().clone();
    let fresh = std::mem::replace(&mut s.d.app.model, slakio_tui::app::model::Model::cached(snapshot));
    typed(&mut s, "@");
    assert_eq!(asked(&s).len(), 0);
    s.d.app.model = fresh;
    again(&mut s, "@");
    assert_eq!(asked(&s), [["U0NONAME"]]);
}
