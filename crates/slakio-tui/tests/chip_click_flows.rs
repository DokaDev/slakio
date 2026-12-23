//! A click on a reaction chip adds the user's own reaction on its emoji, or removes it when it is
//! theirs: only a left release over the chip pressed, with no motion off it, no modifier, no
//! drag, wheel or other button in between, and once per chip within a double click's time. A
//! release on chips that just moved, just after the terminal got the focus back, or the first
//! press after a long idle where the terminal says nothing of the focus only selects the message.
//! The chip's tip says what a click does while reactions are on; with them off a click sends
//! nothing.

#[path = "support/demo.rs"]
mod demo;
#[path = "support/pictures.rs"]
mod pictures;
#[path = "../../slakio-core/tests/support/scratch.rs"]
mod scratch;
#[path = "support/scripted.rs"]
mod scripted;

use pictures::{booted, open, reactions, text_at};
use ratatui::crossterm::event::{Event as Term, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use scripted::Scripted;
use slakio_core::backend::{Command, Envelope, Event, FailKind, Generation, Live, Reacted, Request, WriteOutcome};
use slakio_core::emoji_name::EmojiName;
use slakio_core::i18n::{I18n, Label, Lang};
use slakio_core::model::{Reaction, UserId};
use slakio_core::sanitize::Remote;
use slakio_tui::app::pane::{Tip, TipSpot};
use slakio_tui::app::tips::TIP_DELAY;
use slakio_tui::app::{PaneKind, WHICH_KEY_DELAY};
use std::time::Duration;

/// Longer than every settle time (a double click, chips moving).
const LATER: Duration = Duration::from_millis(600);

/// `deploys` open with "first" (no reactions) and "hello" with `tada` (not the user's) and `eyes`
/// (the user's), the first message selected; reactions on (`on`) or the backend read-only; drawn,
/// settled, and the pointer just moved over the text (input a moment ago).
fn ready(on: bool) -> Scripted {
    let mut s = booted(120, 40, false);
    if on {
        s.b.caps.reactions = true;
        s.d.app.backend = Some(s.b.caps);
    }
    let mut list = reactions(&["tada"]);
    list.push(Reaction { name: Remote::new("eyes"), count: 1, mine: true, users: Vec::new() });
    open(&mut s, vec![("first", Vec::new()), ("hello", list)]);
    s.d.app.select_message(0);
    s.d.screen();
    s.d.now += LATER;
    s.d.screen();
    let text = text_row(&s);
    let x = chip(&s, 0).x0;
    mouse(&mut s, MouseEventKind::Moved, (x, text), KeyModifiers::NONE);
    s
}

/// The spot of reaction `i` of "hello".
fn chip(s: &Scripted, i: usize) -> TipSpot {
    let spots = s.d.pane(PaneKind::Conversation).expect("a pane").tip_spots();
    spots.into_iter().find(|t| t.tip == Tip::Reaction(i)).expect("the chip")
}

/// A row of "hello"'s text (not its chips).
fn text_row(s: &Scripted) -> u16 {
    let rows = s.d.pane(PaneKind::Conversation).expect("a pane").drawn_rows();
    let chips = chip(s, 0).y;
    rows.into_iter().filter(|&(m, _)| m == 1).map(|(_, y)| y).rfind(|&y| y != chips).expect("its text")
}

fn mouse(s: &mut Scripted, kind: MouseEventKind, (column, row): (u16, u16), modifiers: KeyModifiers) -> bool {
    s.d.app.handle_event(Term::Mouse(MouseEvent { kind, column, row, modifiers }), s.d.now)
}

/// A left press and release on `spot` (modifiers `down` and `up`), then a turn of the loop and a
/// frame.
fn click_with(s: &mut Scripted, spot: &TipSpot, (down, up): (KeyModifiers, KeyModifiers)) {
    let at = (spot.x0 + 1, spot.y);
    mouse(s, MouseEventKind::Down(MouseButton::Left), at, down);
    mouse(s, MouseEventKind::Up(MouseButton::Left), at, up);
    s.pump();
    s.d.screen();
}

fn click(s: &mut Scripted, spot: &TipSpot) {
    click_with(s, spot, (KeyModifiers::NONE, KeyModifiers::NONE));
}

/// Every reaction request the backend got (held or carried out): (name, add).
fn writes(s: &Scripted) -> Vec<(String, bool)> {
    let of = |r: &Request| match &r.command {
        Command::React { name, add, .. } => Some((name.as_str().to_string(), *add)),
        _ => None,
    };
    s.b.log.iter().chain(&s.b.held).filter_map(of).collect()
}

fn selected(s: &Scripted) -> Option<usize> {
    s.d.pane(PaneKind::Conversation).expect("a pane").selected()
}

/// Run `:text` as typed, the backend the scripted one.
fn command(s: &mut Scripted, text: &str) {
    use ratatui::crossterm::event::{KeyCode, KeyEvent};
    s.keys(":");
    for c in text.chars() {
        s.d.app.handle_event(Term::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)), s.d.now);
    }
    s.keys("enter");
}

/// Let time go by and draw (nothing moves).
fn wait(s: &mut Scripted, d: Duration) {
    s.d.now += d;
    s.d.screen();
}

/// Answer the first reaction held with `outcome`, as carried out.
fn answer_write(s: &mut Scripted, outcome: WriteOutcome) {
    let i = s.b.held.iter().position(|r| matches!(r.command, Command::React { .. })).expect("a reaction held");
    let r = s.b.held.remove(i);
    s.b.log.push(r.clone());
    let Command::React { conversation, ts, name, add } = r.command else { unreachable!() };
    let event = Event::Reacted(Box::new(Reacted { request: r.id, conversation, ts, name, add, outcome }));
    s.b.push(Envelope { generation: r.id, event });
    s.pump();
    s.d.screen();
}

/// Slack's live word that someone else put on (`added`) or took off their `name` on "hello":
/// pushed, for the next turn of the loop.
fn live(s: &mut Scripted, name: &str, added: bool) {
    live_by(s, UserId::new("U0OTHER"), name, added);
}

/// [`live`], by `user`.
fn live_by(s: &mut Scripted, user: UserId, name: &str, added: bool) {
    let p = s.d.pane(PaneKind::Conversation).expect("a pane");
    let (target, ts) = (p.target().clone(), p.messages()[1].ts);
    let live = Live::Reaction {
        workspace: target.workspace().clone(),
        conversation: target.conversation().clone(),
        ts,
        name: EmojiName::parse(name).expect("a name"),
        user,
        added,
    };
    s.b.push(Envelope { generation: Generation::PUSHED, event: Event::Live(Box::new(live)) });
}

#[test]
fn releasing_on_a_chip_joins_and_on_your_own_removes() {
    let mut s = ready(true);
    let (tada, eyes) = (chip(&s, 0), chip(&s, 1));
    click(&mut s, &tada);
    assert_eq!(writes(&s), [("tada".to_string(), true)], "joined, sent once");
    assert_eq!(selected(&s), Some(1), "and its message selected");
    answer_write(&mut s, WriteOutcome::Applied);
    wait(&mut s, LATER);
    click(&mut s, &eyes);
    assert_eq!(writes(&s), [("tada".to_string(), true), ("eyes".to_string(), false)], "the user's own removed");
}

#[test]
fn pressing_then_moving_off_before_release_sends_nothing() {
    let mut s = ready(true);
    let tada = chip(&s, 0);
    let text = text_row(&s);
    let on = (tada.x0 + 1, tada.y);
    // Off and back on before the release: the press ended when it left.
    mouse(&mut s, MouseEventKind::Down(MouseButton::Left), on, KeyModifiers::NONE);
    mouse(&mut s, MouseEventKind::Moved, (tada.x0, text), KeyModifiers::NONE);
    mouse(&mut s, MouseEventKind::Moved, on, KeyModifiers::NONE);
    mouse(&mut s, MouseEventKind::Up(MouseButton::Left), on, KeyModifiers::NONE);
    s.pump();
    // Let go off the chip.
    wait(&mut s, LATER);
    mouse(&mut s, MouseEventKind::Down(MouseButton::Left), on, KeyModifiers::NONE);
    mouse(&mut s, MouseEventKind::Up(MouseButton::Left), (tada.x0, text), KeyModifiers::NONE);
    s.pump();
    // Let go on the next chip.
    wait(&mut s, LATER);
    let eyes = chip(&s, 1);
    mouse(&mut s, MouseEventKind::Down(MouseButton::Left), on, KeyModifiers::NONE);
    mouse(&mut s, MouseEventKind::Up(MouseButton::Left), (eyes.x0 + 1, eyes.y), KeyModifiers::NONE);
    s.pump();
    assert_eq!(writes(&s), [], "nothing sent");
    assert_eq!(selected(&s), Some(1), "the message selected all the same");
    // A plain click still writes: the harness is not what stopped them.
    wait(&mut s, LATER);
    click(&mut s, &tada);
    assert_eq!(writes(&s).len(), 1);
}

#[test]
fn drag_wheel_right_button_and_modifier_presses_never_write() {
    let mut s = ready(true);
    let tada = chip(&s, 0);
    let on = (tada.x0 + 1, tada.y);
    let none = KeyModifiers::NONE;
    let left = |down: bool| {
        if down { MouseEventKind::Down(MouseButton::Left) } else { MouseEventKind::Up(MouseButton::Left) }
    };
    // A drag within the chip.
    mouse(&mut s, left(true), on, none);
    mouse(&mut s, MouseEventKind::Drag(MouseButton::Left), (tada.x0 + 2, tada.y), none);
    mouse(&mut s, left(false), on, none);
    // The wheel between press and release.
    for wheel in [MouseEventKind::ScrollUp, MouseEventKind::ScrollDown] {
        wait(&mut s, LATER);
        mouse(&mut s, left(true), on, none);
        mouse(&mut s, wheel, on, none);
        mouse(&mut s, left(false), on, none);
    }
    // The right and the middle buttons, and a left release with no press before it.
    for b in [MouseButton::Right, MouseButton::Middle] {
        wait(&mut s, LATER);
        mouse(&mut s, MouseEventKind::Down(b), on, none);
        mouse(&mut s, MouseEventKind::Up(b), on, none);
        mouse(&mut s, left(false), on, none);
    }
    // A modifier held on the press or on the release.
    for m in [KeyModifiers::SHIFT, KeyModifiers::CONTROL, KeyModifiers::ALT] {
        wait(&mut s, LATER);
        click_with(&mut s, &tada, (m, none));
        wait(&mut s, LATER);
        click_with(&mut s, &tada, (none, m));
    }
    s.pump();
    assert_eq!(writes(&s), [], "nothing sent");
    wait(&mut s, LATER);
    // One of them closed the right-click's menu there: the pointer leaves the place first.
    mouse(&mut s, MouseEventKind::Moved, (on.0, on.1 - 2), none);
    click(&mut s, &tada);
    assert_eq!(writes(&s).len(), 1, "a plain click does");
}

#[test]
fn chip_press_never_starts_a_double_click_and_a_repeat_within_400ms_is_dropped() {
    let mut s = ready(true);
    let tada = chip(&s, 0);
    let spots = s.d.pane(PaneKind::Conversation).unwrap().tip_spots();
    click(&mut s, &tada);
    answer_write(&mut s, WriteOutcome::Applied);
    assert_eq!(s.d.pane(PaneKind::Conversation).unwrap().tip_spots(), spots, "the chips did not move");
    // A fast second click: no thread opens, and nothing more is sent.
    s.d.now += Duration::from_millis(300);
    click(&mut s, &tada);
    assert!(s.d.pane(PaneKind::Thread).is_none(), "no thread opened");
    assert_eq!(writes(&s), [("tada".to_string(), true)]);
    // Once a double click's time is over, a click on it again removes it.
    wait(&mut s, LATER);
    click(&mut s, &tada);
    assert_eq!(writes(&s), [("tada".to_string(), true), ("tada".to_string(), false)]);
    // A double click on the message's text does open its thread (what the chip must not do).
    wait(&mut s, LATER);
    let text = (tada.x0, text_row(&s));
    for _ in 0..2 {
        mouse(&mut s, MouseEventKind::Down(MouseButton::Left), text, KeyModifiers::NONE);
        mouse(&mut s, MouseEventKind::Up(MouseButton::Left), text, KeyModifiers::NONE);
    }
    s.pump();
    assert!(s.d.pane(PaneKind::Thread).is_some(), "a double click on the text opens the thread");
}

#[test]
fn a_release_on_chips_that_moved_within_400ms_only_selects() {
    let mut s = ready(true);
    let tada = chip(&s, 0);
    // A chip comes on "hello": the chips are drawn where they were not.
    s.d.app.select_message(1);
    command(&mut s, "react rocket");
    s.d.now += Duration::from_millis(100);
    s.d.screen();
    assert_eq!(s.d.pane(PaneKind::Conversation).unwrap().tip_spots().len(), 3, "a third chip");
    assert_eq!(chip(&s, 0), tada, "tada where it was");
    s.d.app.select_message(0);
    s.d.now += Duration::from_millis(300);
    // The pointer comes onto it (the typing was input enough).
    mouse(&mut s, MouseEventKind::Moved, (tada.x0 + 1, tada.y), KeyModifiers::NONE);
    click(&mut s, &tada);
    assert_eq!(writes(&s), [("rocket".to_string(), true)], "the click on tada sent nothing");
    assert_eq!(selected(&s), Some(1), "it selected its message");
    wait(&mut s, LATER);
    click(&mut s, &tada);
    assert_eq!(writes(&s), [("rocket".to_string(), true), ("tada".to_string(), true)], "settled: it does");
}

#[test]
fn a_release_right_after_focus_gained_only_selects() {
    let mut s = ready(true);
    let tada = chip(&s, 0);
    s.d.app.handle_event(Term::FocusGained, s.d.now);
    s.d.now += Duration::from_millis(100);
    click(&mut s, &tada);
    assert_eq!(writes(&s), [], "too soon after the focus came back");
    assert_eq!(selected(&s), Some(1));
    // While away: nothing.
    wait(&mut s, LATER);
    s.d.app.handle_event(Term::FocusLost, s.d.now);
    s.d.now += Duration::from_millis(500);
    click(&mut s, &tada);
    assert_eq!(writes(&s), []);
    // Back, and a moment later: it writes.
    wait(&mut s, LATER);
    s.d.app.handle_event(Term::FocusGained, s.d.now);
    s.d.now += Duration::from_millis(200);
    click(&mut s, &tada);
    assert_eq!(writes(&s), [("tada".to_string(), true)]);
}

#[test]
fn a_click_on_a_popup_over_a_chip_only_closes_it() {
    let mut s = ready(true);
    let tada = chip(&s, 0);
    let drawn = |s: &Scripted| text_at(&s.d.buffer(), tada.y, tada.x0, tada.x1);
    let was = drawn(&s);
    // `Space` held past the which-key popup's wait: the popup is up, over the chip.
    s.keys("space");
    s.d.now += WHICH_KEY_DELAY;
    assert!(s.d.app.which_key_visible(s.d.now));
    assert_ne!(drawn(&s), was, "the popup over the chip\n{}", s.d.screen());
    click(&mut s, &tada);
    assert_eq!(writes(&s), [], "a click on the popup");
    assert!(!s.d.app.which_key_visible(s.d.now), "the popup gone");
    // The second click of a double click on it lands on the chip just shown again: nothing.
    s.d.now += Duration::from_millis(200);
    click(&mut s, &tada);
    assert_eq!(writes(&s), [], "the second click of a double click");
    wait(&mut s, LATER);
    click(&mut s, &tada);
    assert_eq!(writes(&s), [("tada".to_string(), true)], "then a click on the chip writes");
}

#[test]
fn chips_back_after_the_terminal_was_too_small_count_as_just_moved() {
    // Too small for the panes and drawn so, then the size it had: the chips are where they were,
    // but they were not on screen in between. 100 ms after: nothing; 500 ms after: it writes.
    for (after, wrote) in [(100, 0), (500, 1)] {
        let mut s = ready(true);
        let tada = chip(&s, 0);
        s.d.app.resize(40, 10);
        s.d.screen();
        s.d.app.resize(120, 40);
        s.d.screen();
        assert_eq!(chip(&s, 0), tada, "where it was");
        s.d.now += Duration::from_millis(after);
        click(&mut s, &tada);
        assert_eq!(writes(&s).len(), wrote, "{after} ms after they came back");
    }
}

#[test]
fn a_press_right_after_focus_gained_only_selects_however_late_the_release() {
    let mut s = ready(true);
    let tada = chip(&s, 0);
    let at = (tada.x0 + 1, tada.y);
    s.d.app.handle_event(Term::FocusGained, s.d.now);
    s.d.now += Duration::from_millis(10);
    mouse(&mut s, MouseEventKind::Down(MouseButton::Left), at, KeyModifiers::NONE);
    s.d.now += Duration::from_millis(200);
    mouse(&mut s, MouseEventKind::Up(MouseButton::Left), at, KeyModifiers::NONE);
    s.pump();
    assert_eq!(writes(&s), [], "pressed 10 ms after the focus came back, let go 200 ms after");
    assert_eq!(selected(&s), Some(1));
    wait(&mut s, LATER);
    click(&mut s, &tada);
    assert_eq!(writes(&s), [("tada".to_string(), true)], "a click well after the focus came back writes");
}

/// A click no hand makes: what it is, the read with its press, and the read with its release when
/// it comes apart.
type Case = (&'static str, Vec<Term>, Option<Vec<Term>>);

/// `events` read in one burst, run as the binary's loop runs them: taken whole, then an event a
/// turn, the backend's turn and a frame between, all at the time they were read.
fn read_together(s: &mut Scripted, events: Vec<Term>) {
    s.d.app.take_events(events, s.d.now);
    while s.d.app.next_event(s.d.now).is_some() {
        s.pump();
        s.d.screen();
    }
}

#[test]
fn a_press_and_its_release_read_together_or_with_a_paste_write_nothing() {
    let tada = chip(&ready(true), 0);
    let left = |b| {
        let kind = MouseEventKind::Down(MouseButton::Left);
        let kind = if b { kind } else { MouseEventKind::Up(MouseButton::Left) };
        Term::Mouse(MouseEvent { kind, column: tada.x0 + 1, row: tada.y, modifiers: KeyModifiers::NONE })
    };
    let (down, up, paste) = (left(true), left(false), Term::Paste(" pasted".into()));
    // What a hand never does: typed or pasted bytes, read together; the press, then the release
    // in a read of its own 300 ms later, where there is one.
    let cases: [Case; 3] = [
        ("a press and its release read together", vec![down.clone(), up.clone()], None),
        ("a bracketed paste and a click", vec![paste.clone(), down.clone(), up.clone()], None),
        ("a press read with a bracketed paste", vec![paste, down], Some(vec![up])),
    ];
    for (case, press, release) in cases {
        let mut s = ready(true);
        read_together(&mut s, press);
        if let Some(release) = release {
            s.d.now += Duration::from_millis(300);
            read_together(&mut s, release);
        }
        assert_eq!(writes(&s), [], "{case}");
        wait(&mut s, LATER);
        click(&mut s, &tada);
        assert_eq!(writes(&s), [("tada".to_string(), true)], "{case}: then a click writes");
    }
}

#[test]
fn a_paste_split_across_reads_around_a_click_on_a_chip_writes_nothing() {
    let tada = chip(&ready(true), 0);
    let at = |kind| Term::Mouse(MouseEvent { kind, column: tada.x0 + 1, row: tada.y, modifiers: KeyModifiers::NONE });
    let pad = |last: Option<Term>| {
        let mut read = vec![at(MouseEventKind::Moved); 20];
        read.extend(last);
        read
    };
    let (down, up) = (MouseEventKind::Down(MouseButton::Left), MouseEventKind::Up(MouseButton::Left));
    // A paste larger than the terminal's buffer, read in pieces, 20 pointer moves over the chip in
    // each: text in a bracketed paste the clipboard's own end mark cut short, or pointer bytes
    // only; then the press on the chip; then its release.
    for first in [Some(Term::Paste(" pasted".into())), None] {
        let mut s = ready(true);
        for read in [pad(first.clone()), pad(Some(at(down))), pad(Some(at(up)))] {
            read_together(&mut s, read);
        }
        assert_eq!(writes(&s), [], "{first:?}");
        wait(&mut s, LATER);
        click(&mut s, &tada);
        assert_eq!(writes(&s), [("tada".to_string(), true)], "{first:?}: then a click writes");
    }
}

#[test]
fn without_focus_events_the_first_press_after_2s_idle_only_selects() {
    let mut s = ready(true);
    let tada = chip(&s, 0);
    wait(&mut s, Duration::from_secs(3));
    click(&mut s, &tada);
    assert_eq!(writes(&s), [], "the click that brought the window forward");
    assert_eq!(selected(&s), Some(1));
    wait(&mut s, LATER);
    click(&mut s, &tada);
    assert_eq!(writes(&s), [("tada".to_string(), true)], "the next one writes");
    // Once the terminal said anything of the focus, it is what counts, not the idle time.
    let mut s = ready(true);
    s.d.app.handle_event(Term::FocusGained, s.d.now);
    wait(&mut s, Duration::from_secs(3));
    click(&mut s, &tada);
    assert_eq!(writes(&s), [("tada".to_string(), true)]);
}

#[test]
fn one_pending_write_per_chip_key() {
    let mut s = ready(true);
    let tada = chip(&s, 0);
    click(&mut s, &tada);
    for _ in 0..3 {
        wait(&mut s, LATER);
        click(&mut s, &tada);
    }
    assert_eq!(writes(&s), [("tada".to_string(), true)], "one on its way");
    assert!(s.d.status_line().contains("Still sending the last reaction"), "{}", s.d.status_line());
    // Another emoji of the same message may go at once.
    wait(&mut s, LATER);
    let eyes = chip(&s, 1);
    click(&mut s, &eyes);
    assert_eq!(writes(&s), [("tada".to_string(), true), ("eyes".to_string(), false)]);
}

/// Rest the pointer on `spot` until its tip shows: the screen then.
fn tip_on(s: &mut Scripted, spot: &TipSpot) -> String {
    mouse(s, MouseEventKind::Moved, (spot.x0, text_row(s)), KeyModifiers::NONE);
    mouse(s, MouseEventKind::Moved, (spot.x0 + 1, spot.y), KeyModifiers::NONE);
    s.d.now += TIP_DELAY;
    assert!(s.d.app.on_tick(s.d.now), "the tip shows");
    s.d.screen()
}

/// The Korean words of `label`.
fn ko(label: Label) -> String {
    I18n::new(Lang::Ko).label(label).to_string()
}

#[test]
fn chip_tip_says_click_to_add_or_remove_or_not_sure() {
    let mut s = ready(true);
    let (tada, eyes) = (chip(&s, 0), chip(&s, 1));
    assert!(tip_on(&mut s, &tada).contains("Click to add yours"));
    assert!(tip_on(&mut s, &eyes).contains("Click to remove yours"));
    s.d.app.i18n = I18n::new(Lang::Ko);
    assert!(tip_on(&mut s, &tada).contains(&ko(Label::ReactTipAdd)));
    assert!(tip_on(&mut s, &eyes).contains(&ko(Label::ReactTipRemove)));
    s.d.app.i18n = I18n::new(Lang::En);
    // Sent, and the answer could not say.
    wait(&mut s, LATER);
    click(&mut s, &tada);
    let unknown = WriteOutcome::Unknown { kind: FailKind::Network, detail: "timed out".to_string() };
    answer_write(&mut s, unknown);
    let screen = tip_on(&mut s, &tada);
    assert!(screen.contains("Not sure it was sent: checking"), "{screen}");
    assert!(!screen.contains("Click to"), "{screen}");
    s.d.app.i18n = I18n::new(Lang::Ko);
    assert!(tip_on(&mut s, &tada).contains(&ko(Label::ReactTipUnsure)));
    // Reactions off: the tip says who reacted, and nothing of a click.
    let mut s = ready(false);
    let tada = chip(&s, 0);
    let screen = tip_on(&mut s, &tada);
    assert!(screen.contains("reacted with"), "{screen}");
    assert!(!screen.contains("Click to"), "{screen}");
}

#[test]
fn chip_tip_says_still_sending_while_its_reaction_is_on_its_way() {
    let mut s = ready(true);
    let tada = chip(&s, 0);
    wait(&mut s, LATER);
    click(&mut s, &tada);
    assert_eq!(writes(&s), [("tada".to_string(), true)], "one on its way");
    let screen = tip_on(&mut s, &tada);
    assert!(screen.contains("Still sending"), "{screen}");
    assert!(!screen.contains("Click to"), "{screen}");
    s.d.app.i18n = I18n::new(Lang::Ko);
    let screen = tip_on(&mut s, &tada);
    assert!(screen.contains(&ko(Label::ReactTipSending)), "{screen}");
    assert!(!screen.contains(&ko(Label::ReactTipRemove)), "{screen}");
}

#[test]
fn with_reactions_off_a_chip_click_sends_nothing() {
    // The backend read-only, the setting off, the run's switch off, the network off.
    let offs: [fn(&mut Scripted); 4] = [
        |_| {},
        |s| s.d.app.prefs.config.reactions = "off".to_string(),
        |s| s.d.app.prefs.writes_env = Some("off".to_string()),
        |s| s.d.app.model.net.off = true,
    ];
    for (k, off) in offs.into_iter().enumerate() {
        let mut s = ready(k != 0);
        off(&mut s);
        let before = s.d.status_line();
        let tada = chip(&s, 0);
        click(&mut s, &tada);
        assert_eq!(writes(&s), [], "case {k}");
        assert!(s.b.held.iter().chain(&s.b.log).all(|r| !matches!(r.command, Command::React { .. })), "case {k}");
        assert_eq!(selected(&s), Some(1), "case {k}: the message selected");
        assert_eq!(s.d.status_line(), before, "case {k}: a click on a chip says nothing then");
    }
}

#[test]
fn a_press_held_while_the_chip_under_it_changes_writes_nothing() {
    let mut s = ready(true);
    let tada = chip(&s, 0);
    let at = (tada.x0 + 1, tada.y);
    mouse(&mut s, MouseEventKind::Down(MouseButton::Left), at, KeyModifiers::NONE);
    // While the button is held, both who reacted with tada take it off: eyes slides under it.
    live(&mut s, "tada", false);
    live(&mut s, "tada", false);
    s.pump();
    s.d.screen();
    assert_eq!(s.d.pane(PaneKind::Conversation).unwrap().tip_spots().len(), 1, "tada is gone");
    assert_eq!((chip(&s, 0).x0, chip(&s, 0).y), (tada.x0, tada.y), "eyes where tada was");
    // Let go long after the chips settled again.
    s.d.now += LATER;
    mouse(&mut s, MouseEventKind::Up(MouseButton::Left), at, KeyModifiers::NONE);
    s.pump();
    s.d.screen();
    assert_eq!(writes(&s), [], "the user's own eyes is not taken off");
    assert_eq!(selected(&s), Some(1), "the message selected");
    // A plain click on eyes still writes.
    wait(&mut s, LATER);
    let eyes = chip(&s, 0);
    click(&mut s, &eyes);
    assert_eq!(writes(&s), [("eyes".to_string(), false)]);
}

#[test]
fn a_press_held_while_another_chip_comes_only_selects() {
    let mut s = ready(true);
    let tada = chip(&s, 0);
    let at = (tada.x0 + 1, tada.y);
    mouse(&mut s, MouseEventKind::Down(MouseButton::Left), at, KeyModifiers::NONE);
    // While the button is held, rocket comes after the others: tada stays where it is.
    live(&mut s, "rocket", true);
    s.pump();
    s.d.screen();
    assert_eq!(chip(&s, 0), tada, "tada where it was");
    // Let go long after the chips settled again.
    s.d.now += LATER;
    mouse(&mut s, MouseEventKind::Up(MouseButton::Left), at, KeyModifiers::NONE);
    s.pump();
    assert_eq!(writes(&s), [], "the chips changed under the press");
    assert_eq!(selected(&s), Some(1), "the message selected");
    wait(&mut s, LATER);
    click(&mut s, &tada);
    assert_eq!(writes(&s), [("tada".to_string(), true)], "a click after it does");
}

#[test]
fn a_press_held_while_your_own_reaction_on_it_changes_only_selects() {
    let mut s = ready(true);
    let tada = chip(&s, 0);
    let at = (tada.x0 + 1, tada.y);
    let me = s.d.app.model.me(&s.d.app.model.workspaces()[0].id).expect("the user").clone();
    mouse(&mut s, MouseEventKind::Down(MouseButton::Left), at, KeyModifiers::NONE);
    // While the button is held, the user's own tada comes (from another device): the chip is
    // drawn where it was, as wide.
    live_by(&mut s, me, "tada", true);
    s.pump();
    s.d.screen();
    assert_eq!(chip(&s, 0), tada, "tada where it was");
    s.d.now += LATER;
    mouse(&mut s, MouseEventKind::Up(MouseButton::Left), at, KeyModifiers::NONE);
    s.pump();
    assert_eq!(writes(&s), [], "not taken off against what the press was on");
    assert_eq!(selected(&s), Some(1), "the message selected");
    wait(&mut s, LATER);
    click(&mut s, &tada);
    assert_eq!(writes(&s), [("tada".to_string(), false)], "a click after it removes it");
}

#[test]
fn chips_that_change_names_in_place_count_as_moved() {
    let mut s = ready(true);
    let (tada, eyes) = (chip(&s, 0), chip(&s, 1));
    // In one turn of the loop tada goes and rocket comes: [tada, eyes] becomes [eyes, rocket],
    // every chip as wide as before and drawn where one was.
    live(&mut s, "tada", false);
    live(&mut s, "tada", false);
    live(&mut s, "rocket", true);
    s.pump();
    s.d.screen();
    let at = |t: &TipSpot| (t.y, t.x0, t.x1);
    assert_eq!((at(&chip(&s, 0)), at(&chip(&s, 1))), (at(&tada), at(&eyes)), "the same cells");
    s.d.now += Duration::from_millis(100);
    click(&mut s, &tada);
    assert_eq!(writes(&s), [], "a click on the old tada cell sends nothing");
    assert_eq!(selected(&s), Some(1), "it selected its message");
    // Settled: a click there takes the user's own eyes off.
    wait(&mut s, LATER);
    click(&mut s, &tada);
    assert_eq!(writes(&s), [("eyes".to_string(), false)]);
}

#[test]
fn a_press_held_over_frames_that_change_no_chip_still_writes() {
    let mut s = ready(true);
    let tada = chip(&s, 0);
    let at = (tada.x0 + 1, tada.y);
    let before = s.d.pane(PaneKind::Conversation).unwrap().tip_spots();
    // The press selects the message and the screen is drawn again before the release.
    mouse(&mut s, MouseEventKind::Down(MouseButton::Left), at, KeyModifiers::NONE);
    s.pump();
    s.d.screen();
    assert_eq!(s.d.pane(PaneKind::Conversation).unwrap().tip_spots(), before, "nothing moved");
    s.d.now += Duration::from_millis(80);
    mouse(&mut s, MouseEventKind::Up(MouseButton::Left), at, KeyModifiers::NONE);
    s.pump();
    assert_eq!(writes(&s), [("tada".to_string(), true)]);
}

#[test]
fn a_chip_tip_stops_saying_checking_once_the_read_failed() {
    // The screen but its status line (which says what happened in its own words).
    let tip = |s: &mut Scripted, spot: &TipSpot| {
        let screen = tip_on(s, spot);
        let lines: Vec<&str> = screen.lines().collect();
        lines[..lines.len() - 1].join("\n")
    };
    let mut s = ready(true);
    let tada = chip(&s, 0);
    click(&mut s, &tada);
    answer_write(&mut s, WriteOutcome::Unknown { kind: FailKind::Network, detail: "timed out".to_string() });
    assert!(tip(&mut s, &tada).contains("Not sure it was sent: checking"));
    // The read that was to settle it fails: nothing checks any more.
    let i = s.b.held.iter().position(|r| matches!(r.command, Command::Reread { .. })).expect("a read held");
    s.b.log.push(s.b.held[i].clone());
    s.b.fail(i, FailKind::Network);
    assert!(s.pump(), "drawn again at once");
    s.d.screen();
    let screen = tip(&mut s, &tada);
    assert!(screen.contains("Not sure it was sent"), "{screen}");
    assert!(!screen.contains("checking") && !screen.contains("Click to"), "{screen}");
    s.d.app.i18n = I18n::new(Lang::Ko);
    let screen = tip(&mut s, &tada);
    assert!(screen.contains(&ko(Label::ReactTipUnknown)) && !screen.contains(&ko(Label::ReactTipUnsure)), "{screen}");
}

#[test]
fn a_reread_refused_for_the_sign_in_signs_the_workspace_out() {
    let mut s = ready(true);
    let tada = chip(&s, 0);
    let ws = s.d.app.model.workspaces()[0].id.clone();
    click(&mut s, &tada);
    answer_write(&mut s, WriteOutcome::Unknown { kind: FailKind::Network, detail: "timed out".to_string() });
    let i = s.b.held.iter().position(|r| matches!(r.command, Command::Reread { .. })).expect("a read held");
    s.b.log.push(s.b.held[i].clone());
    s.b.fail(i, FailKind::Auth);
    assert!(s.pump(), "drawn again");
    assert!(s.d.app.signed_out_in(&ws), "signed out as for any other request");
    let said = s.d.app.i18n.label(Label::SignedOut).to_string();
    assert!(s.d.status_line().contains(&said), "{}", s.d.status_line());
}

#[test]
fn a_key_after_focus_lost_counts_as_the_focus_back() {
    // The terminal said it lost the focus and never says it got it back (some multiplexers).
    let mut s = ready(true);
    let tada = chip(&s, 0);
    s.d.app.handle_event(Term::FocusLost, s.d.now);
    wait(&mut s, LATER);
    click(&mut s, &tada);
    assert_eq!(writes(&s), [], "away: only selects");
    // A key typed is the terminal's: it has the focus.
    s.keys("esc");
    wait(&mut s, LATER);
    click(&mut s, &tada);
    assert_eq!(writes(&s), [("tada".to_string(), true)], "chip clicks write again");
}
