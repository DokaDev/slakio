//! The message actions with quick reactions a terminal draws two cells wide although they are
//! written as one character and a variation selector (a heart, a keycap): the `m` guide, the
//! menu and the strip keep every row in place, their borders and the glyphs beside them, and
//! leave nothing behind once closed.

#[path = "support/demo.rs"]
mod demo;
#[path = "support/pictures.rs"]
mod pictures;
#[path = "../../slakio-core/tests/support/scratch.rs"]
mod scratch;
#[path = "support/scripted.rs"]
#[expect(dead_code, reason = "the shared harness has more than these tests use")]
mod scripted;
#[path = "support/terminal.rs"]
mod terminal;

use pictures::{booted, open, reactions};
use slakio_core::emoji_name::EmojiName;
use slakio_tui::app::WHICH_KEY_DELAY;
use terminal::{drawn, terminal_differs};

const HEART: &str = "\u{2764}\u{FE0F}";
const KEYCAP: &str = "#\u{FE0F}\u{20E3}";
const THUMBS: &str = "\u{1F44D}";

/// Booted at 80x24 with reactions on, `deploys` open with "first" and "hello" (reacted `tada` by
/// others), "hello" selected; the user reacts most with `heart`, then `hash`, then `+1`.
fn ready() -> scripted::Scripted {
    let mut s = booted(80, 24, false);
    s.b.caps.reactions = true;
    s.d.app.backend = Some(s.b.caps);
    let ws = open(&mut s, vec![("first", Vec::new()), ("hello", reactions(&["tada"]))]);
    let now = s.d.app.now_ts().secs();
    for (name, times) in [("heart", 5), ("hash", 4), ("+1", 3)] {
        let name = EmojiName::parse(name).unwrap();
        for _ in 0..times {
            s.d.app.emoji_use.sent(&ws, &name, now);
        }
    }
    s.d.app.select_message(1);
    s.d.screen();
    s
}

/// Every frame so far, as a terminal shows it, is the frame meant.
fn each_frame_as_meant(frames: &[ratatui::buffer::Buffer], s: &scripted::Scripted) {
    for k in 1..=frames.len() {
        let differs = terminal_differs(&frames[..k]);
        assert!(differs.is_empty(), "frame {k}: {differs:?}\n{}", s.d.screen());
    }
}

#[test]
fn the_guide_and_the_menu_keep_their_rows_with_a_heart_and_a_keycap() {
    let mut s = ready();
    let mut frames = vec![drawn(&s)];
    s.keys("m");
    s.d.now += WHICH_KEY_DELAY;
    frames.push(drawn(&s));
    let screen = s.d.screen();
    let row = screen.lines().find(|l| l.contains("1\u{2026}3")).unwrap_or_else(|| panic!("1…3:\n{screen}"));
    assert!(row.contains(&format!("{HEART} {KEYCAP} {THUMBS}")), "{row}");
    s.keys("esc");
    frames.push(drawn(&s));
    s.keys("m m");
    frames.push(drawn(&s));
    let screen = s.d.screen();
    assert!(screen.contains(&format!("{HEART}  :heart:")), "{screen}");
    assert!(screen.contains(&format!("{KEYCAP}  :hash:")), "{screen}");
    s.keys("esc");
    frames.push(drawn(&s));
    each_frame_as_meant(&frames, &s);
}

#[test]
fn the_strip_keeps_its_row_with_a_heart_and_a_keycap() {
    let s = ready();
    let frames = vec![drawn(&s)];
    let spots = s.d.pane(slakio_tui::app::query::PaneKind::Conversation).expect("a pane").strip_spots();
    assert_eq!(spots.iter().map(|t| t.name.as_str()).take(3).collect::<Vec<_>>(), ["heart", "hash", "+1"]);
    each_frame_as_meant(&frames, &s);
}
