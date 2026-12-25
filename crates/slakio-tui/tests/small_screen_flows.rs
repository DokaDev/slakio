//! Below 50x10 only the words that the terminal is too small show: nothing typed, pasted or clicked there
//! does anything unseen, the draft is as it was, and quitting works (its question shows).

#[path = "support/demo.rs"]
mod demo;
#[path = "support/posting.rs"]
mod posting;
#[path = "support/scripted.rs"]
mod scripted;

use posting::{key, posts, sent_texts};
use ratatui::crossterm::event::{Event as Term, KeyCode, MouseButton, MouseEventKind};
use scripted::Scripted;
use slakio_core::i18n::{I18n, Lang};
use slakio_tui::app::dialog::Question;
use std::time::Duration;

const SMALL: [(u16, u16); 3] = [(49, 20), (100, 9), (20, 5)];
const LATER: Duration = Duration::from_secs(1);

fn size(s: &mut Scripted, w: u16, h: u16) {
    s.burst(vec![Term::Resize(w, h)]);
    s.d.screen();
}

/// `text` written in backend's composer, then the terminal `w`x`h`.
fn shrunk(text: &str, w: u16, h: u16) -> Scripted {
    let mut s = Scripted::posting();
    s.writing("backend");
    s.type_text(text);
    s.d.now += LATER;
    size(&mut s, w, h);
    s
}

fn draft(s: &Scripted) -> String {
    s.d.app.focused_pane().expect("a pane").composer_text().to_string()
}

#[test]
fn nothing_typed_unseen_is_written_or_sent_and_the_draft_stays() {
    for (w, h) in SMALL {
        let mut s = shrunk("hello", w, h);
        let panes = s.d.app.open_panes().len();
        s.type_text(" more");
        s.d.now += LATER;
        s.keys("enter backspace ctrl+u esc");
        s.burst(vec![Term::Paste("pasted".into())]);
        s.d.now += LATER;
        s.keys("enter i d j enter ctrl+w :");
        s.type_text("qa");
        s.keys("enter");
        for kind in [MouseEventKind::Down(MouseButton::Left), MouseEventKind::Up(MouseButton::Left)] {
            s.d.now += Duration::from_millis(60);
            s.d.mouse(kind, 10, 2);
        }
        assert!(posts(&s).is_empty() && !s.d.app.quit && s.d.app.overlay().is_none(), "{w}x{h}");
        assert_eq!((draft(&s).as_str(), s.d.app.open_panes().len()), ("hello", panes), "{w}x{h}");
        // Drawn again, one writes on and sends.
        size(&mut s, 50, 10);
        assert!(s.d.app.typing_text(), "{w}x{h}: still in the composer");
        s.type_text("!");
        s.d.now += LATER;
        s.keys("enter");
        assert_eq!(sent_texts(&s), ["hello!"], "{w}x{h}");
    }
}

#[test]
fn quitting_works_and_asks_about_the_draft_in_words() {
    for lang in [Lang::En, Lang::Ko] {
        for (w, h) in SMALL {
            let what = format!("{lang:?} {w}x{h}");
            let mut s = shrunk("", w, h);
            s.keys("ctrl+q");
            assert!(s.d.app.quit, "{what}: nothing to lose");
            let mut s = shrunk("hello", w, h);
            s.d.app.i18n = I18n::new(lang);
            s.keys("ctrl+q");
            assert!(!s.d.app.quit && s.d.app.question() == Some(Question::Quit), "{what}");
            let title = s.d.app.i18n.label(slakio_core::i18n::Label::DialogQuitTitle).to_string();
            let squeeze = |t: &str| t.split_whitespace().collect::<String>();
            let screen = squeeze(&s.d.screen());
            assert!(screen.contains(&squeeze(&title)) && screen.contains('y'), "{what}: {}", s.d.screen());
            s.keys("n");
            assert!(!s.d.app.quit && s.d.app.question().is_none() && draft(&s) == "hello", "{what}");
            s.keys("ctrl+q y");
            assert!(s.d.app.quit, "{what}: answered");
        }
    }
}

/// A popup or a question from before takes nothing unseen either; `Esc` goes back from a
/// question and closes a popup.
#[test]
fn nothing_answers_or_runs_in_what_was_up_before() {
    for (w, h) in SMALL {
        let mut s = shrunk("all @channel", 120, 40);
        s.keys("enter");
        assert_eq!(s.d.app.question(), Some(Question::Broadcast));
        size(&mut s, w, h);
        s.d.now += LATER;
        s.type_text("yes");
        s.d.now += LATER;
        s.burst(vec![key(KeyCode::Enter)]);
        assert_eq!((posts(&s).len(), s.d.app.question()), (0, Some(Question::Broadcast)), "{w}x{h}");
        assert_eq!(draft(&s), "all @channel", "{w}x{h}");
        s.keys("ctrl+q");
        assert_eq!((posts(&s).len(), s.d.app.question()), (0, Some(Question::Quit)), "{w}x{h}");
        s.keys("y");
        assert!(s.d.app.quit, "{w}x{h}");

        let mut s = shrunk("", 120, 40);
        s.keys("esc :");
        s.type_text("qa");
        size(&mut s, w, h);
        s.keys("enter");
        assert!(!s.d.app.quit && s.d.app.overlay().is_some(), "{w}x{h}: the palette");
        s.keys("esc");
        assert!(!s.d.app.quit && s.d.app.overlay().is_none(), "{w}x{h}: closed");
        s.keys("ctrl+q");
        assert!(s.d.app.quit, "{w}x{h}");
    }
}
