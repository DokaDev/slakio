//! The answers of a question whose yes sends take a click: a press and its release on the same
//! answer. The yes sends once, and not while the question is held, nor from input that may be
//! pasted; a click anywhere else sends nothing and answers nothing.

#[path = "support/demo.rs"]
mod demo;
#[path = "support/posting.rs"]
mod posting;
#[path = "support/scripted.rs"]
mod scripted;

use posting::{answer_post, key, posts, refused, sent_texts};
use ratatui::crossterm::event::{Event as Term, KeyCode, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::style::Modifier;
use scripted::Scripted;
use slakio_core::backend::FailKind;
use slakio_core::i18n::{I18n, Lang};
use slakio_tui::app::dialog::Question;
use slakio_tui::text::width;
use slakio_tui::theme::Theme;
use std::time::Duration;

const LEFT: MouseButton = MouseButton::Left;
const TEXT: &str = "all @channel";
/// Longer than the hold of a question.
const LATER: Duration = Duration::from_millis(750);

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// `text` written in backend's composer of `s`, and the question its `Enter` opens.
fn asked_by(mut s: Scripted, text: &str) -> Scripted {
    s.writing("backend");
    s.type_text(text);
    s.d.now += Duration::from_secs(1);
    s.keys("enter");
    assert!(s.d.app.question().is_some_and(Question::sends), "asked");
    s.d.screen();
    s
}

/// Asked whether to notify everyone.
fn asked() -> Scripted {
    asked_by(Scripted::posting(), TEXT)
}

/// The cells of the button `words`: its first column, the one past it, its row.
fn button(s: &Scripted, words: &str) -> (u16, u16, u16) {
    let (words, screen) = (format!("[ {words} ]"), s.d.screen());
    let (y, line) = screen.lines().enumerate().find(|(_, l)| l.contains(&words)).expect("the button");
    let x = width(&line[..line.find(&words).unwrap()]) as u16;
    (x, x + width(&words) as u16, y as u16)
}

/// A cell of the answer that sends, and one of the other.
fn yes(s: &Scripted) -> (u16, u16) {
    let (x, _, y) = button(s, "Send and notify");
    (x + 2, y)
}

fn no(s: &Scripted) -> (u16, u16) {
    let (x, _, y) = button(s, "Back to editing");
    (x + 2, y)
}

fn event(kind: MouseEventKind, (column, row): (u16, u16)) -> Term {
    Term::Mouse(MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE })
}

/// `events` read together, then a frame.
fn read(s: &mut Scripted, events: Vec<Term>) {
    s.burst(events);
    s.d.screen();
}

fn down(s: &mut Scripted, at: (u16, u16)) {
    read(s, vec![event(MouseEventKind::Down(LEFT), at)]);
}

fn up(s: &mut Scripted, at: (u16, u16)) {
    read(s, vec![event(MouseEventKind::Up(LEFT), at)]);
}

/// A hand's click at `at`.
fn click(s: &mut Scripted, at: (u16, u16)) {
    down(s, at);
    s.d.now += ms(80);
    up(s, at);
}

/// Nothing was sent, the question is still asked and the text is there.
fn untouched(s: &Scripted, what: &str) {
    assert!(posts(s).is_empty(), "{what}: sent {:?}", sent_texts(s));
    assert_eq!(s.d.app.question(), Some(Question::Broadcast), "{what}");
    assert_eq!(s.d.app.focused_pane().expect("a pane").composer_text(), TEXT, "{what}");
}

#[test]
fn a_click_on_an_answer_gives_it_and_a_yes_sends_once() {
    // Every cell of the button, its brackets too.
    let (x0, x1, y) = button(&asked(), "Send and notify");
    for x in x0..x1 {
        let mut s = asked();
        s.d.now += LATER;
        click(&mut s, (x, y));
        assert_eq!((sent_texts(&s).len(), s.d.app.question()), (1, None), "column {x}");
        // The rest of a double click, and more.
        for _ in 0..3 {
            s.d.now += ms(90);
            click(&mut s, (x, y));
        }
        assert_eq!(posts(&s).len(), 1, "column {x}");
    }
    let (x0, x1, y) = button(&asked(), "Back to editing");
    for x in x0..x1 {
        let mut s = asked();
        s.d.now += LATER;
        click(&mut s, (x, y));
        assert_eq!((posts(&s).len(), s.d.app.question()), (0, None), "column {x}");
        assert_eq!(s.d.app.focused_pane().expect("a pane").composer_text(), TEXT);
        assert!(s.d.app.typing_text(), "back in the composer");
    }
}

#[test]
fn each_question_in_turn_takes_a_click_of_its_own() {
    let mut s = asked_by(Scripted::asking(), TEXT);
    assert_eq!(s.d.app.question(), Some(Question::FirstSend));
    s.d.now += LATER;
    let (x, _, y) = button(&s, "Send");
    // A double click on the first answers the first alone, wherever the second question's yes is.
    click(&mut s, (x + 2, y));
    assert_eq!(s.d.app.question(), Some(Question::Broadcast));
    s.d.now += ms(90);
    let at = yes(&s);
    click(&mut s, at);
    untouched(&s, "the second question is held");
    s.d.now += LATER;
    click(&mut s, at);
    assert_eq!(posts(&s).len(), 1);
    // Refused by Slack, then sent again: asked, and answered by a click.
    answer_post(&mut s, refused(FailKind::Api { code: "not_in_channel".to_string() }), None);
    s.keys("esc G j j");
    s.d.now += Duration::from_secs(1);
    s.keys("m s");
    assert_eq!(s.d.app.question(), Some(Question::Broadcast), "{}", s.d.screen());
    let at = yes(&s);
    s.d.now += LATER;
    click(&mut s, at);
    assert_eq!(posts(&s).len(), 2, "{}", s.d.screen());
}

#[test]
fn a_click_on_yes_waits_for_the_hold_and_does_not_make_it_longer() {
    for pressed in [0, 100, 300, 450, 600, 690] {
        for held in [20, 80, 400] {
            let mut s = asked();
            let at = yes(&s);
            s.d.now += ms(pressed);
            down(&mut s, at);
            s.d.now += ms(held);
            up(&mut s, at);
            untouched(&s, &format!("pressed after {pressed} ms for {held} ms"));
            assert!(s.d.screen().contains("Too soon: wait, click again"), "{}", s.d.screen());
            // Once the 700 ms are over the next click counts.
            s.d.now += ms(701_u64.saturating_sub(pressed + held));
            click(&mut s, at);
            assert_eq!(posts(&s).len(), 1, "pressed after {pressed} ms for {held} ms, then again");
        }
    }
    // An `Enter` held on keeps a click from it too, whichever comes first.
    let mut s = asked();
    let at = yes(&s);
    for i in 0..100 {
        s.d.now += ms(30);
        read(&mut s, vec![key(KeyCode::Enter)]);
        match i % 4 {
            1 => down(&mut s, at),
            3 => up(&mut s, at),
            _ => {}
        }
    }
    untouched(&s, "Enter held while clicking");
}

#[test]
fn the_no_goes_back_at_once_but_not_just_as_it_came() {
    let mut s = asked();
    let at = no(&s);
    s.d.now += ms(100);
    click(&mut s, at);
    untouched(&s, "just as it came");
    s.d.now += ms(300);
    click(&mut s, at);
    assert_eq!((posts(&s).len(), s.d.app.question()), (0, None));
}

#[test]
fn a_click_that_is_not_on_one_answer_does_nothing() {
    let mut s = asked();
    s.d.now += LATER;
    let (size, buttons) = (s.d.app.size, [button(&s, "Back to editing"), button(&s, "Send and notify")]);
    for (x, y) in (0..size.height).flat_map(|y| (0..size.width).map(move |x| (x, y))) {
        if !buttons.iter().any(|(x0, x1, row)| *row == y && (*x0..*x1).contains(&x)) {
            click(&mut s, (x, y));
            s.d.now += ms(5);
        }
    }
    untouched(&s, "beside the answers");
    s.d.now += LATER;
    let (yes, no) = (yes(&s), no(&s));
    for (from, to) in [(yes, no), (no, yes), (yes, (1, 1)), ((1, 1), yes)] {
        down(&mut s, from);
        s.d.now += ms(80);
        up(&mut s, to);
        s.d.now += LATER;
        untouched(&s, &format!("pressed at {from:?}, let go at {to:?}"));
    }
    // Off the answer and back, a key pressed, the focus gone and back: the press is over.
    let between = [
        vec![event(MouseEventKind::Drag(LEFT), (1, 1)), event(MouseEventKind::Drag(LEFT), yes)],
        vec![key(KeyCode::F(9))],
        vec![Term::FocusLost, Term::FocusGained],
        vec![Term::Resize(size.width - 10, size.height)],
    ];
    for events in between {
        down(&mut s, yes);
        s.d.now += ms(40);
        read(&mut s, events.clone());
        s.d.now += LATER;
        up(&mut s, yes);
        untouched(&s, &format!("{events:?} between"));
        s.d.app.handle_event(Term::Resize(size.width, size.height), s.d.now);
        s.d.screen();
        s.d.now += LATER;
    }
    for b in [MouseButton::Right, MouseButton::Middle] {
        read(&mut s, vec![event(MouseEventKind::Down(b), yes)]);
        s.d.now += ms(80);
        read(&mut s, vec![event(MouseEventKind::Up(b), yes)]);
        untouched(&s, &format!("{b:?}"));
    }
    for modifiers in [KeyModifiers::CONTROL, KeyModifiers::SHIFT, KeyModifiers::ALT] {
        for kind in [MouseEventKind::Down(LEFT), MouseEventKind::Up(LEFT)] {
            s.d.now += ms(80);
            read(&mut s, vec![Term::Mouse(MouseEvent { kind, column: yes.0, row: yes.1, modifiers })]);
        }
        untouched(&s, &format!("{modifiers:?}"));
    }
    // And by hand it still sends.
    s.d.now += LATER;
    click(&mut s, yes);
    assert_eq!(posts(&s).len(), 1);
}

#[test]
fn a_click_that_may_be_pasted_never_sends_and_is_said() {
    let press = |at| [event(MouseEventKind::Down(LEFT), at), event(MouseEventKind::Up(LEFT), at)];
    // In one read; padded with moves; the press and the release each at the end of such a read.
    for pad in [0, 3, 20] {
        for split in [false, true] {
            let mut s = asked();
            let at = yes(&s);
            s.d.now += LATER;
            let moves = |n: u16| (0..n).map(|i| event(MouseEventKind::Moved, (i, 1))).collect::<Vec<_>>();
            let [down, up] = press(at);
            if split && pad > 16 {
                read(&mut s, [moves(pad), vec![down]].concat());
                s.d.now += ms(5);
                read(&mut s, [moves(pad), vec![up]].concat());
            } else if !split {
                read(&mut s, [moves(pad), vec![down, up]].concat());
            }
            untouched(&s, &format!("{pad} moves before it, split {split}"));
        }
    }
    // A paste, the `Enter` that asks, and a pointer that never rests from then on.
    let mut s = Scripted::posting();
    s.writing("backend");
    s.d.now += Duration::from_secs(1);
    read(&mut s, vec![Term::Paste(TEXT.into())]);
    s.d.now += ms(150);
    read(&mut s, vec![key(KeyCode::Enter)]);
    let at = yes(&s);
    for i in 0..12 {
        s.d.now += ms(100);
        read(&mut s, vec![event(MouseEventKind::Moved, (i, 1))]);
    }
    s.d.now += ms(100);
    click(&mut s, at);
    untouched(&s, "the pointer has not rested since the paste");
    assert!(s.d.screen().contains("Looked like a paste: click again"), "{}", s.d.screen());
    s.d.now += ms(250);
    click(&mut s, at);
    assert_eq!(posts(&s).len(), 1, "rested");
}

#[test]
fn an_answer_under_the_pointer_looks_as_other_buttons_there_do() {
    for theme in
        [Theme::terminal(), Theme::from_env("dark", |k| (k == "NO_COLOR").then(|| "1".into()), Default::default())]
    {
        let mut s = asked();
        s.d.app.theme = theme;
        let (yes, no) = (yes(&s), no(&s));
        let style = |s: &Scripted, at: (u16, u16)| s.d.buffer()[at].style();
        let (yes_away, no_away) = (style(&s, yes), style(&s, no));
        read(&mut s, vec![event(MouseEventKind::Moved, no)]);
        let on = s.d.app.theme.send_button(true);
        assert_ne!(style(&s, no), no_away);
        assert!(!style(&s, no).add_modifier.contains(Modifier::REVERSED), "without colours only the other is filled");
        assert_eq!(style(&s, no).fg, no_away.patch(on).fg);
        assert_eq!(style(&s, yes), yes_away, "the other one stays");
        read(&mut s, vec![event(MouseEventKind::Moved, yes)]);
        assert_eq!(style(&s, yes), yes_away.add_modifier(Modifier::UNDERLINED), "it keeps its fill");
        assert_eq!(style(&s, no), no_away);
        read(&mut s, vec![event(MouseEventKind::Moved, (1, 1))]);
        assert_eq!((style(&s, yes), style(&s, no)), (yes_away, no_away));
    }
}

#[test]
fn the_answers_are_clicked_where_they_are_drawn_on_every_screen() {
    for lang in [Lang::En, Lang::Ko] {
        for (w, h) in [(120, 40), (80, 24), (81, 25), (50, 14)] {
            for answer in ["dialog.broadcast_no", "dialog.broadcast_yes"] {
                let mut s = asked();
                s.d.app.i18n = I18n::new(lang);
                s.d.app.handle_event(Term::Resize(w, h), s.d.now);
                let words = match answer {
                    "dialog.broadcast_no" => slakio_core::i18n::Label::DialogBroadcastNo,
                    _ => slakio_core::i18n::Label::DialogBroadcastYes,
                };
                let words = s.d.app.i18n.label(words).to_string();
                let (x0, x1, y) = button(&s, &words);
                s.d.now += LATER;
                // The cells just beside it are not it.
                for x in [x0 - 1, x1] {
                    click(&mut s, (x, y));
                    s.d.now += ms(500);
                }
                untouched(&s, &format!("beside {words}, {w}x{h}"));
                click(&mut s, (if w % 2 == 0 { x0 } else { x1 - 1 }, y));
                assert_eq!(s.d.app.question(), None, "{words}, {w}x{h}");
                assert_eq!(posts(&s).len(), usize::from(answer.ends_with("yes")), "{words}, {w}x{h}");
            }
        }
    }
}

/// Only "The terminal is ..." shows: nothing sends, `Esc` goes back. Once the question is drawn
/// again it is held as if it had just come.
#[test]
fn a_question_that_is_not_drawn_sends_nothing_and_is_held_anew_once_it_is() {
    let size = |s: &mut Scripted, w, h| read(s, vec![Term::Resize(w, h)]);
    for (w, h) in [(100, 9), (49, 14)] {
        let shrunk = || {
            let mut s = asked();
            size(&mut s, 100, 14);
            let (at, back) = (yes(&s), no(&s));
            s.d.now += LATER;
            size(&mut s, w, h);
            assert!(!s.d.screen().contains("Send and notify"), "{}", s.d.screen());
            s.d.now += LATER;
            // Nor does a click where the other answer was.
            click(&mut s, back);
            untouched(&s, &format!("{w}x{h}, no"));
            s.d.now += LATER;
            (s, at)
        };
        let (mut s, _) = shrunk();
        s.keys("esc");
        assert_eq!((posts(&s).len(), s.d.app.question()), (0, None), "{w}x{h}");
        for by_key in [true, false] {
            let answer = |s: &mut Scripted, at| if by_key { read(s, vec![key(KeyCode::Enter)]) } else { click(s, at) };
            let (mut s, at) = shrunk();
            for _ in 0..3 {
                answer(&mut s, at);
                untouched(&s, &format!("{w}x{h}, by key {by_key}"));
                s.d.now += LATER;
            }
            size(&mut s, 100, 14);
            assert!(s.d.screen().contains("Send and notify"), "{}", s.d.screen());
            s.d.now += ms(600);
            answer(&mut s, at);
            untouched(&s, &format!("just drawn again, by key {by_key}"));
            s.d.now += LATER;
            answer(&mut s, at);
            assert_eq!(posts(&s).len(), 1, "{w}x{h}, by key {by_key}");
        }
        // Pressed before, let go once it is back.
        let mut s = asked();
        size(&mut s, 100, 14);
        let at = yes(&s);
        s.d.now += LATER;
        down(&mut s, at);
        size(&mut s, w, h);
        size(&mut s, 100, 14);
        s.d.now += LATER;
        up(&mut s, at);
        untouched(&s, &format!("pressed before {w}x{h}"));
    }
}

#[test]
fn the_first_click_after_a_long_idle_or_as_the_focus_comes_back_sends_nothing() {
    // The terminal says nothing of the focus: the first press only wakes it.
    let mut s = asked();
    let at = yes(&s);
    s.d.now += ms(2100);
    click(&mut s, at);
    untouched(&s, "after an idle");
    s.d.now += ms(600);
    click(&mut s, at);
    assert_eq!(posts(&s).len(), 1, "the next one");
    // It says so: not while it is away, nor just as it is back.
    let mut s = asked();
    s.d.now += LATER;
    read(&mut s, vec![Term::FocusLost]);
    s.d.now += ms(300);
    click(&mut s, at);
    untouched(&s, "away");
    read(&mut s, vec![Term::FocusGained]);
    s.d.now += ms(50);
    down(&mut s, at);
    s.d.now += ms(300);
    up(&mut s, at);
    untouched(&s, "just back");
    s.d.now += ms(300);
    click(&mut s, at);
    assert_eq!(posts(&s).len(), 1, "back for a while");
}

/// The second question's yes is where the first one's was: clicks that follow each other quickly are
/// one gesture and answer the first alone, and a single one after the hold, the pointer still, is meant.
#[test]
fn quick_clicks_on_the_first_question_never_answer_the_second() {
    for (clicks, gap) in [(2, 90), (2, 450), (3, 340), (3, 450), (4, 250), (4, 340), (6, 250), (8, 150)] {
        for beside in [0, 6] {
            let mut s = asked_by(Scripted::asking(), TEXT);
            s.d.now += LATER;
            let (_, x1, y) = button(&s, "Send");
            let at = (x1 - 1, y);
            click(&mut s, at);
            // On the first button's place, or beside it, where only the second question's yes is.
            for _ in 1..clicks {
                s.d.now += ms(gap);
                click(&mut s, (at.0 + beside, y));
            }
            let what = format!("{clicks} clicks, {gap} ms apart, {beside} beside");
            untouched(&s, &what);
            assert!(s.d.screen().contains("Too soon"), "{what}");
            let (x0, x1, _) = button(&s, "Send and notify");
            assert!((x0..x1).contains(&(at.0 + beside)), "{what}: on its yes");
            s.d.now += ms(710);
            click(&mut s, (at.0 + beside, y));
            assert_eq!(posts(&s).len(), 1, "{what}, then one that is meant");
        }
    }
    // One click on each, the second right after its hold.
    let mut s = asked_by(Scripted::asking(), TEXT);
    s.d.now += LATER;
    let (x, _, y) = button(&s, "Send");
    click(&mut s, (x + 2, y));
    s.d.now += ms(710);
    click(&mut s, (x + 2, y));
    assert_eq!(posts(&s).len(), 1);
}

/// Refused, it says so, and the event asks for the frame that shows it: whole at 60 columns too.
#[test]
fn a_click_too_soon_is_drawn_at_once_and_whole_on_a_narrow_screen() {
    let says = |s: &mut Scripted, kind, at| s.d.app.handle_events(vec![event(kind, at)], s.d.now);
    for lang in [Lang::En, Lang::Ko] {
        for (w, h) in [(60, 20), (80, 24), (120, 40)] {
            let mut s = asked();
            s.d.app.i18n = I18n::new(lang);
            s.d.app.handle_event(Term::Resize(w, h), s.d.now);
            let words = s.d.app.i18n.label(slakio_core::i18n::Label::DialogBroadcastYes).to_string();
            let (x, _, y) = button(&s, &words);
            let at = (x + 2, y);
            // The pointer is on it already: nothing else asks for a frame.
            read(&mut s, vec![event(MouseEventKind::Moved, at)]);
            s.d.now += ms(100);
            assert!(says(&mut s, MouseEventKind::Down(LEFT), at), "{lang:?} {w}x{h}: a frame");
            let said = s.d.app.i18n.label(slakio_core::i18n::Label::SendTooSoon).to_string();
            assert!(s.d.screen().contains(&said), "{lang:?} {w}x{h}: {}", s.d.status_line());
        }
    }
    // One swallowed after the first question's answer too.
    let mut s = asked_by(Scripted::asking(), TEXT);
    s.d.now += LATER;
    let (x, _, y) = button(&s, "Send");
    click(&mut s, (x + 2, y));
    s.d.now += ms(90);
    assert!(says(&mut s, MouseEventKind::Down(LEFT), (x + 2, y)), "a frame");
}
