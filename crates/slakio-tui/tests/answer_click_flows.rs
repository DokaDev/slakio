//! The questions that hold no key (quit, open a link, in the browser or a file, clear a saved item, the
//! icons) take a click on their answers as those before a send do: a press and its release on the same
//! answer, a yes only once the question has been up for 0.7 s, and once however often one clicks. And what
//! is typed on after a key answered one runs nothing, as after those that hold their keys.

#[path = "support/demo.rs"]
mod demo;
#[path = "support/posting.rs"]
mod posting;
#[path = "../../slakio-core/tests/support/scratch.rs"]
mod scratch;
#[path = "support/scripted.rs"]
mod scripted;

use posting::{key, posts};
use ratatui::crossterm::event::{Event as Term, KeyCode, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use scripted::Scripted;
use slakio_core::backend::{Command, Envelope, Event};
use slakio_core::i18n::{I18n, Label, Lang};
use slakio_core::model::{FILE_HOST, File, FileId, Message, Ts};
use slakio_core::sanitize::Remote;
use slakio_tui::app::Effect;
use slakio_tui::app::dialog::Question;
use slakio_tui::text::width;
use slakio_world::World;
use std::time::Duration;

const DOWN: MouseEventKind = MouseEventKind::Down(MouseButton::Left);
const UP: MouseEventKind = MouseEventKind::Up(MouseButton::Left);
/// Longer than the hold of a click on yes.
const LATER: Duration = Duration::from_millis(750);

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// `deploys` open with one message, `text` and `files`, selected.
fn shown(text: &str, files: Vec<File>) -> Scripted {
    let mut s = Scripted::booted(true, None);
    s.d.list_cursor_on("deploys");
    s.keys("enter");
    let mut e = s.b.reply(0);
    let Event::History(page) = &mut e.event else { panic!("a page") };
    page.messages = vec![Message {
        ts: Ts(1_767_603_600_000_000),
        user: page.messages[0].user.clone(),
        text: Remote::new(text),
        thread: None,
        reactions: Vec::new(),
        edited: false,
        emoji_pictures: Vec::new(),
        client_msg_id: None,
        parent: None,
        system: None,
        files,
    }];
    page.complete = true;
    s.b.push(e);
    s.pump();
    s.keys("G");
    s.d.screen();
    s
}

fn quit() -> Scripted {
    let mut s = Scripted::posting();
    s.writing("backend");
    s.type_text("half written");
    s.keys("ctrl+q");
    s
}

/// From the palette by a click, which the question comes up right after.
fn quit_by_a_click() -> Scripted {
    let mut s = shown("a message", Vec::new());
    s.keys(":");
    s.type_text("qa");
    s.d.screen();
    let list = s.d.app.palette_box().expect("the palette").list;
    s.d.now += LATER;
    click(&mut s, (list.x + 4, list.y));
    s
}

fn icons() -> Scripted {
    let mut s = shown("a message", Vec::new());
    s.d.app.ask_icons();
    // The first the app hears of the hand.
    mouse(&mut s, MouseEventKind::Moved, (1, 1));
    s
}

fn clear() -> Scripted {
    let mut s = Scripted::booted(false, None);
    s.keys("space o d");
    s
}

fn link() -> Scripted {
    let mut s = shown("<https://login.evil.test/x|https://docs.example.com/login>", Vec::new());
    s.keys("o");
    s
}

fn browser() -> Scripted {
    let mut s = shown("a message", Vec::new());
    let ws = World::demo().snapshot().workspaces[0].id.clone();
    s.keys(":");
    s.type_text(&format!("open https://app.slack.com/client/{ws}/C0NOTLISTED"));
    s.keys("enter");
    s
}

fn file() -> Scripted {
    let id = FileId::new("F1");
    let mut s = shown(
        "the report",
        vec![File {
            id: id.clone(),
            name: Remote::new("Q3-report.pdf"),
            kind: Remote::new("PDF"),
            size: Some(2000),
            download: Some(format!("https://{FILE_HOST}/files-pri/T-F1/download/x")),
            thumb: None,
        }],
    );
    let dir = scratch::folder("answer-click");
    (s.d.app.downloads.dir, s.d.app.downloads.max) = (Some(dir.clone()), 1024 * 1024);
    s.keys("f");
    let asked = s.b.held.pop().expect("a download asked for");
    let event = Event::Downloaded { file: id, path: dir.join("Q3-report.pdf"), bytes: 10, unmarked: false };
    s.b.push(Envelope { generation: asked.id, event });
    s.pump();
    s.d.app.take_effects();
    s
}

type Open = fn() -> Scripted;

/// How each question comes up, which it is, and its answers.
const ASKED: [(Open, Question, Label, Label); 7] = [
    (quit, Question::Quit, Label::DialogQuitNo, Label::DialogQuitYes),
    (quit_by_a_click, Question::QuitConfirm, Label::DialogQuitNo, Label::DialogQuitYes),
    (icons, Question::Icons, Label::DialogIconsNo, Label::DialogIconsYes),
    (clear, Question::Clear, Label::DialogClearNo, Label::DialogClearYes),
    (link, Question::Open, Label::DialogOpenNo, Label::DialogOpenYes),
    (browser, Question::Browser, Label::DialogBrowserNo, Label::DialogBrowserYes),
    (file, Question::File, Label::DialogFileNo, Label::DialogFileYes),
];

fn asked(open: Open, question: Question) -> Scripted {
    let s = open();
    s.d.screen();
    assert_eq!(s.d.app.question(), Some(question), "{}", s.d.screen());
    s
}

/// The cells of the answer `label`: its first column, the one past it, its row.
fn button(s: &Scripted, label: Label) -> (u16, u16, u16) {
    let (words, screen) = (format!("[ {} ]", s.d.app.i18n.label(label)), s.d.screen());
    let (y, line) =
        screen.lines().enumerate().find(|(_, l)| l.contains(&words)).unwrap_or_else(|| panic!("{words} in\n{screen}"));
    let x = width(&line[..line.find(&words).unwrap()]) as u16;
    (x, x + width(&words) as u16, y as u16)
}

fn mouse(s: &mut Scripted, kind: MouseEventKind, (column, row): (u16, u16)) {
    s.burst(vec![Term::Mouse(MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE })]);
    s.d.screen();
}

fn click(s: &mut Scripted, at: (u16, u16)) {
    mouse(s, DOWN, at);
    s.d.now += ms(80);
    mouse(s, UP, at);
}

/// How often a yes was carried out since the last call.
fn done(s: &mut Scripted) -> usize {
    let effects = s.d.app.take_effects();
    let yes = |e: &&Effect| match e {
        Effect::OpenLink(_) | Effect::OpenFile(_) => true,
        Effect::Save { key, value } => *key == "icons" && value == "on",
        _ => false,
    };
    let cleared = s.b.held.extract_if(.., |r| matches!(r.command, Command::Save { .. })).count();
    effects.iter().filter(yes).count() + cleared + usize::from(std::mem::take(&mut s.d.app.quit))
}

#[test]
fn a_click_on_any_cell_of_an_answer_gives_it_once() {
    for (open, question, no, yes) in ASKED {
        for (label, does) in [(no, 0), (yes, 1)] {
            let (x0, x1, y) = button(&asked(open, question), label);
            for x in [x0, x0 + 1, x1 - 1] {
                let mut s = asked(open, question);
                s.d.now += LATER;
                click(&mut s, (x, y));
                assert_eq!((s.d.app.question(), done(&mut s)), (None, does), "{question:?}, {label:?}, column {x}");
                // The rest of a double click, and more, reaches nothing.
                let before = (s.d.app.focus(), s.d.app.open_panes().len(), s.d.screen());
                for _ in 0..3 {
                    s.d.now += ms(120);
                    click(&mut s, (x, y));
                }
                assert_eq!(done(&mut s), 0, "{question:?}, {label:?}: once");
                let after = (s.d.app.focus(), s.d.app.open_panes().len(), s.d.screen());
                assert_eq!(after, before, "{question:?}, {label:?}: nothing behind it");
            }
        }
    }
}

/// Quitting or opening something by a click is meant: not as the question comes, nor by half a click.
#[test]
fn a_click_that_may_not_be_meant_answers_nothing() {
    for (open, question, _, yes) in ASKED {
        let up = |s: &mut Scripted, what: &str| {
            assert_eq!((s.d.app.question(), done(s)), (Some(question), 0), "{question:?}: {what}");
        };
        for pressed in [0, 100, 300, 500, 600] {
            let mut s = asked(open, question);
            let (x, _, y) = button(&s, yes);
            s.d.now += ms(pressed);
            click(&mut s, (x + 2, y));
            up(&mut s, "just as it came");
            assert!(s.d.status_line().contains("Too soon"), "{question:?}: {}", s.d.status_line());
            // Then one that is meant.
            s.d.now += LATER;
            click(&mut s, (x + 2, y));
            assert_eq!((s.d.app.question(), done(&mut s)), (None, 1), "{question:?}");
        }
        let mut s = asked(open, question);
        let (x0, x1, y) = button(&s, yes);
        s.d.now += LATER;
        for beside in [(x0 - 1, y), (x1, y), (x0 + 2, y - 1), (x0 + 2, y + 1), (0, 0)] {
            click(&mut s, beside);
            up(&mut s, "beside it");
        }
        mouse(&mut s, DOWN, (x0 - 1, y));
        mouse(&mut s, UP, (x0 + 1, y));
        up(&mut s, "pressed beside it");
        mouse(&mut s, DOWN, (x0 + 1, y));
        mouse(&mut s, UP, (x1, y));
        up(&mut s, "let go beside it");
        let event = |kind| Term::Mouse(MouseEvent { kind, column: x0 + 1, row: y, modifiers: KeyModifiers::NONE });
        s.burst(vec![event(DOWN), event(UP)]);
        up(&mut s, "read together, as pasted");
        s.burst(vec![Term::Paste("text".into())]);
        s.d.now += ms(50);
        click(&mut s, (x0 + 1, y));
        up(&mut s, "right after a paste");
    }
}

/// A double click on the row that quits asks, and answers nothing, wherever the answers come up.
#[test]
fn quick_clicks_never_reach_the_answers_of_the_question_they_opened() {
    for gap in [90, 200, 350, 450] {
        let mut s = asked(quit_by_a_click, Question::QuitConfirm);
        let (x, _, y) = button(&s, Label::DialogQuitYes);
        for i in 0..8 {
            s.d.now += ms(gap);
            click(&mut s, (x + 2, y));
            assert_eq!((s.d.app.question(), done(&mut s)), (Some(Question::QuitConfirm), 0), "{gap} ms, click {i}");
        }
        s.d.now += LATER;
        click(&mut s, (x + 2, y));
        assert_eq!(done(&mut s), 1, "{gap} ms: then one that is meant");
    }
}

/// The yes of a question asked where one just like it was a moment ago waits anew.
#[test]
fn a_question_asked_again_waits_again() {
    let mut s = asked(link, Question::Open);
    let (x, _, y) = button(&s, Label::DialogOpenYes);
    s.d.now += LATER;
    s.keys("n");
    s.d.now += ms(1500);
    s.keys("o");
    s.d.screen();
    assert_eq!(s.d.app.question(), Some(Question::Open));
    s.d.now += ms(100);
    click(&mut s, (x + 2, y));
    assert_eq!((s.d.app.question(), done(&mut s)), (Some(Question::Open), 0));
}

#[test]
fn the_answers_are_clicked_where_they_are_drawn_at_every_size() {
    for lang in [Lang::En, Lang::Ko] {
        for (w, h) in [(50, 10), (50, 12), (80, 24), (120, 40)] {
            for (open, question, no, yes) in ASKED {
                for (label, does) in [(no, 0), (yes, 1)] {
                    let mut s = asked(open, question);
                    s.d.app.i18n = I18n::new(lang);
                    s.burst(vec![Term::Resize(w, h)]);
                    let (x0, x1, y) = button(&s, label);
                    s.d.now += LATER;
                    click(&mut s, ((x0 + x1) / 2, y));
                    let what = format!("{lang:?} {w}x{h} {question:?} {label:?}");
                    assert_eq!((s.d.app.question(), done(&mut s)), (None, does), "{what}");
                }
            }
        }
    }
}

/// Reactions and messages may be sent where the question is asked: a key that runs would write.
fn writable(open: Open, question: Question) -> Scripted {
    let mut s = asked(open, question);
    (s.b.caps.reactions, s.b.caps.messages) = (true, true);
    s.d.app.backend = Some(s.b.caps);
    s.accept_first_sends();
    s.d.now += LATER;
    s
}

#[test]
fn a_word_typed_as_the_answer_runs_nothing_behind_the_question() {
    let mut ran = Vec::new();
    for (open, question, ..) in ASKED {
        for (word, does) in [("yes", 1), ("no thanks", 0)] {
            for gap in [120, 450, 750, 1000, 1300] {
                let mut s = writable(open, question);
                let (panes, target) = (s.d.app.open_panes().len(), s.d.app.open_target().cloned());
                let mut chars = word.chars();
                s.burst(vec![key(KeyCode::Char(chars.next().unwrap()))]);
                // Done at once; what quits is over then.
                let what = format!("{question:?}, {word} at {gap} ms");
                assert_eq!((s.d.app.question(), done(&mut s)), (None, does), "{what}");
                if does == 1 && matches!(question, Question::Quit | Question::QuitConfirm) {
                    continue;
                }
                let writing = s.d.app.typing_text();
                let mut opened = false;
                for k in chars.map(KeyCode::Char).chain([KeyCode::Enter]) {
                    s.d.now += ms(gap);
                    s.burst(vec![key(k)]);
                    let app = &s.d.app;
                    opened |= app.overlay().is_some() || app.message_menu().is_some() || app.picker().is_some();
                    opened |= app.typing_text() != writing;
                }
                let app = &s.d.app;
                let same = app.open_panes().len() == panes && app.open_target() == target.as_ref();
                let wrote = s.b.held.iter().chain(&s.b.log).any(|r| matches!(r.command, Command::React { .. }));
                if opened || !same || wrote || !posts(&s).is_empty() || done(&mut s) != 0 {
                    ran.push(what);
                    continue;
                }
                // Nothing is stuck after a rest.
                s.d.now += ms(1500);
                if writing {
                    let text = s.d.app.focused_pane().unwrap().composer_text().to_string();
                    assert_eq!(text, "half writteno thanks", "{what}: what is typed shows, and is not sent");
                    s.keys("enter");
                    assert_eq!(posts(&s).len(), 1, "{what}: meant now");
                } else {
                    s.keys("?");
                    assert!(s.d.app.overlay().is_some(), "{what}: a key after a rest works");
                }
            }
        }
    }
    assert!(ran.is_empty(), "{}", ran.join("\n"));
}

fn draft(s: &Scripted) -> String {
    s.d.app.focused_pane().expect("a pane").composer_text().to_string()
}

fn type_apart(s: &mut Scripted, text: &str, gap: u64) {
    for c in text.chars() {
        s.d.now += ms(gap);
        s.burst(vec![key(if c == '\r' { KeyCode::Enter } else { KeyCode::Char(c) })]);
    }
}

/// Whatever the letters: the answer's own again, too, in Latin and in Hangul (U, U).
#[test]
fn every_letter_typed_on_after_staying_goes_into_the_text() {
    for (answer, more) in [('n', "nice"), ('n', "nn"), ('\u{315C}', "\u{315C}\u{315C}")] {
        for gap in [80, 150, 300, 600, 750] {
            let mut s = writable(quit, Question::Quit);
            s.burst(vec![key(KeyCode::Char(answer))]);
            type_apart(&mut s, more, gap);
            assert_eq!(draft(&s), format!("half written{more}"), "{gap} ms");
            s.d.now += ms(gap);
            s.burst(vec![key(KeyCode::Enter)]);
            assert!(posts(&s).is_empty(), "{more} at {gap} ms");
            assert!(s.d.status_line().contains(AGAIN), "{}", s.d.status_line());
        }
    }
}

/// UM, CHUM, NUN, JUN, GWON hold the key of no; YO, YONG that of yes: each is that answer and no more.
#[test]
fn a_syllable_that_answers_a_question_only_answers_it() {
    let no = [
        ('\u{C6C0}', "\u{3141}"),
        ('\u{CDA4}', "\u{3141}"),
        ('\u{B208}', "\u{3134}"),
        ('\u{C900}', "\u{3134}"),
        ('\u{AD8C}', "\u{3153}\u{3134}"),
    ];
    let yes = [('\u{315B}', ""), ('\u{C694}', ""), ('\u{C6A9}', "")];
    for (open, question, ..) in ASKED {
        for (c, left, does) in no.map(|(c, l)| (c, l, 0)).into_iter().chain(yes.map(|(c, l)| (c, l, 1))) {
            let mut s = writable(open, question);
            let (panes, focus) = (s.d.app.open_panes().len(), s.d.app.focus());
            s.burst(vec![key(KeyCode::Char(c))]);
            let what = format!("{question:?}, U+{:X}", c as u32);
            assert_eq!((s.d.app.question(), done(&mut s)), (None, does), "{what}");
            assert_eq!((s.d.app.open_panes().len(), s.d.app.focus()), (panes, focus), "{what}");
            assert!(s.d.app.overlay().is_none() && posts(&s).is_empty(), "{what}");
            assert_eq!(s.d.app.typing_text(), question == Question::Quit, "{what}");
            if question == Question::Quit && does == 0 {
                assert_eq!(draft(&s), format!("half written{left}"), "{what}");
            }
        }
    }
}

/// A Slack link of a workspace not signed in to, whose text names another host: two questions.
fn second_question() -> Scripted {
    let mut s = shown("<https://elsewhere.slack.com/archives/C0NOTHERE|https://docs.example.com/login>", Vec::new());
    s.keys("o");
    assert_eq!(s.d.app.question(), Some(Question::Browser), "{}", s.d.screen());
    s.d.now += LATER;
    s
}

#[test]
fn a_question_right_after_another_goes_back_at_once_but_takes_no_yes() {
    // YONG and YO too: the first question's yes only.
    for answer in ['y', '\u{C6A9}', '\u{C694}'] {
        for back in ["esc", "ctrl+c"] {
            let mut s = second_question();
            s.burst(vec![key(KeyCode::Char(answer))]);
            assert_eq!(s.d.app.question(), Some(Question::Open));
            type_apart(&mut s, "yes", 300);
            assert_eq!((s.d.app.question(), done(&mut s)), (Some(Question::Open), 0), "typed on");
            s.d.now += ms(100);
            s.keys(back);
            assert_eq!((s.d.app.question(), done(&mut s)), (None, 0), "{back}");
        }
    }
}

/// Not drawn for a moment, then again on the same place: a click waits as for one that just came.
#[test]
fn a_question_drawn_again_waits_again() {
    for (open, question, _, yes) in ASKED {
        let mut s = asked(open, question);
        let (x, _, y) = button(&s, yes);
        let size = s.d.app.size;
        s.d.now += LATER;
        s.burst(vec![Term::Resize(40, 8)]);
        s.d.screen();
        s.burst(vec![Term::Resize(size.width, size.height)]);
        s.d.screen();
        s.d.now += ms(300);
        click(&mut s, (x + 2, y));
        assert_eq!((s.d.app.question(), done(&mut s)), (Some(question), 0), "{question:?}");
        s.d.now += LATER;
        click(&mut s, (x + 2, y));
        assert_eq!((s.d.app.question(), done(&mut s)), (None, 1), "{question:?}: then one that is meant");
    }
}

const AGAIN: &str = "Not sent: Enter again sends";

/// Staying, then what `typed` types, and one `Enter` right after: nothing sent.
fn refused_once(typed: impl Fn(&mut Scripted)) -> Scripted {
    let mut s = writable(quit, Question::Quit);
    s.burst(vec![key(KeyCode::Char('n'))]);
    typed(&mut s);
    s.d.now += ms(200);
    s.burst(vec![key(KeyCode::Enter)]);
    assert!(posts(&s).is_empty() && s.d.status_line().contains(AGAIN), "{}", s.d.status_line());
    s
}

#[test]
fn one_more_enter_sends_what_was_written_on_after_staying() {
    let on = " at noon in the big room, as ever";
    // Five seconds of writing without a rest.
    let written = || refused_once(|s| type_apart(s, on, 160));
    let text = format!("half written{on}");
    for gap in [700, 800, 1200] {
        let mut s = written();
        s.d.now += ms(gap);
        s.burst(vec![key(KeyCode::Enter)]);
        assert_eq!(posting::sent_texts(&s), [text.as_str()], "{gap} ms");
        assert!(!s.d.status_line().contains(AGAIN), "{}", s.d.status_line());
        // Once, however often it is pressed.
        type_apart(&mut s, "\r\r", 800);
        assert_eq!(posts(&s).len(), 1, "{gap} ms");
    }
    // Quicker presses: one half a second after it may be the key held down, the next is a hand's.
    let mut s = written();
    s.d.now += ms(500);
    s.burst(vec![key(KeyCode::Enter)]);
    assert!(posts(&s).is_empty());
    s.d.now += ms(500);
    s.burst(vec![key(KeyCode::Enter)]);
    assert_eq!(posts(&s).len(), 1);
    // Written on after it, the next is a first one again.
    let mut s = written();
    type_apart(&mut s, " ok", 300);
    assert!(!s.d.status_line().contains(AGAIN), "{}", s.d.status_line());
    s.d.now += ms(800);
    s.burst(vec![key(KeyCode::Enter)]);
    assert!(posts(&s).is_empty());
}

#[test]
fn an_enter_held_down_after_staying_never_sends() {
    for first in [310, 400, 500, 650] {
        for with in ["", "nks"] {
            let mut s = refused_once(|s| type_apart(s, with, 200));
            for i in 0..200 {
                s.d.now += ms(if i == 0 { first } else { 30 });
                s.burst(vec![key(KeyCode::Enter)]);
            }
            assert!(posts(&s).is_empty(), "first repeat after {first} ms, {with:?}");
        }
    }
}

#[test]
fn that_one_more_enter_sends_is_said_whole_at_60_columns() {
    for lang in [Lang::En, Lang::Ko] {
        for (w, h) in [(60, 20), (80, 24), (120, 40)] {
            let mut s = refused_once(|_| ());
            s.d.app.i18n = I18n::new(lang);
            s.burst(vec![Term::Resize(w, h)]);
            let words = s.d.app.i18n.label(Label::SendEnterAgain).to_string();
            assert!(s.d.status_line().contains(&words), "{lang:?} {w}x{h}: {}", s.d.status_line());
        }
    }
}

#[test]
fn that_a_key_was_ignored_is_said_until_keys_work_again() {
    let mut s = writable(link, Question::Open);
    type_apart(&mut s, "no", 300);
    assert!(s.d.status_line().contains("Key ignored"), "{}", s.d.status_line());
    s.d.now += ms(1400);
    s.d.app.on_tick(s.d.now);
    assert!(s.d.status_line().contains("Key ignored"), "{}", s.d.status_line());
    s.d.now += ms(100);
    assert!(s.d.app.on_tick(s.d.now), "drawn away");
    assert!(!s.d.status_line().contains("Key ignored"), "{}", s.d.status_line());
}

/// A download that ends while one writes takes none of the letters.
#[test]
fn a_file_saved_while_one_writes_is_asked_about_once_one_stops() {
    let mut s = file();
    s.keys("n");
    s.d.now += ms(1500);
    (s.b.caps.reactions, s.b.caps.messages) = (true, true);
    s.d.app.backend = Some(s.b.caps);
    s.accept_first_sends();
    s.keys("f i");
    type_apart(&mut s, "only ", 100);
    let i = s.b.held.iter().position(|r| matches!(r.command, Command::Download { .. })).expect("a download");
    let asked = s.b.held.remove(i);
    let path = s.d.app.downloads.dir.clone().unwrap().join("Q3-report.pdf");
    let event = Event::Downloaded { file: FileId::new("F1"), path, bytes: 10, unmarked: false };
    s.b.push(Envelope { generation: asked.id, event });
    s.pump();
    assert!(s.d.app.question().is_none() && s.d.status_line().contains("Saved Q3-report.pdf"), "{}", s.d.screen());
    type_apart(&mut s, "yesterday they said", 100);
    assert_eq!((draft(&s).as_str(), done(&mut s)), ("only yesterday they said", 0));
    // Sent, one may write the next: still not asked.
    s.d.now += LATER;
    s.burst(vec![key(KeyCode::Enter)]);
    assert_eq!((posts(&s).len(), s.d.app.question()), (1, None));
    s.keys("esc");
    assert_eq!(s.d.app.question(), Some(Question::File));
    // What follows the `Esc` was not meant for it.
    type_apart(&mut s, "ky", 200);
    assert_eq!((s.d.app.question(), done(&mut s)), (Some(Question::File), 0));
    s.d.now += ms(1500);
    s.burst(vec![key(KeyCode::Char('y'))]);
    assert_eq!((s.d.app.question(), done(&mut s)), (None, 1), "asked once, and opened");
}
