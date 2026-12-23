//! Where the things with a tip were drawn: each reaction chip, caps or pads included, and each
//! workspace's own emoji drawn as its picture in a message's text, over exactly their cells.
//! With pictures off an emoji is its `:name:` in text and has no spot.

#[path = "support/demo.rs"]
mod demo;
#[path = "support/pictures.rs"]
mod pictures;
#[path = "../../slakio-core/tests/support/scratch.rs"]
mod scratch;
#[path = "support/scripted.rs"]
#[expect(dead_code, reason = "the shared harness has more than these tests use")]
mod scripted;

use pictures::{booted, cells, drawn, open, reactions, text_at};
use scripted::Scripted;
use slakio_tui::app::PaneKind;
use slakio_tui::app::pane::{Tip, TipSpot};
use slakio_tui::ui::timeline::chips::{CAP_LEFT, CAP_RIGHT};

fn spots(s: &Scripted) -> Vec<TipSpot> {
    s.d.pane(PaneKind::Conversation).expect("a pane").tip_spots()
}

/// Every reaction of the newest message has one spot, reading as its chip: its two ends, the
/// emoji, its count.
fn chips_read_as_drawn(s: &Scripted, names: &[&str]) -> Vec<u16> {
    let buf = s.d.buffer();
    let chips: Vec<TipSpot> = spots(s).into_iter().filter(|t| matches!(t.tip, Tip::Reaction(_))).collect();
    assert_eq!(chips.len(), names.len(), "{chips:?}");
    let capped = s.d.app.settings.icons && s.d.app.theme.reaction_chip(false).cap.is_some();
    for (i, (spot, name)) in chips.iter().zip(names).enumerate() {
        assert_eq!(spot.tip, Tip::Reaction(i));
        let face = slakio_tui::emoji::get(name).expect("a standard emoji");
        let want = if capped { format!("{CAP_LEFT}{face} 2{CAP_RIGHT}") } else { format!(" {face} 2 ") };
        assert_eq!(text_at(&buf, spot.y, spot.x0, spot.x1), want, "{spot:?}");
        // Nothing of the chip outside its spot.
        assert_eq!(buf[(spot.x0 - 1, spot.y)].symbol(), " ", "{spot:?}");
        assert!(spot.x1 >= buf.area.width || buf[(spot.x1, spot.y)].symbol() == " ", "{spot:?}");
    }
    let mut rows: Vec<u16> = chips.iter().map(|t| t.y).collect();
    rows.dedup();
    rows
}

#[test]
fn a_chip_s_spot_is_its_cells_with_icons_on_and_off() {
    let names = ["+1", "eyes", "tada"];
    for icons in [false, true] {
        let mut s = booted(120, 40, false);
        s.d.app.settings.icons = icons;
        open(&mut s, vec![("hello", reactions(&names))]);
        s.d.screen();
        assert_eq!(chips_read_as_drawn(&s, &names).len(), 1, "icons {icons}");
    }
}

#[test]
fn wrapped_chips_have_their_spots_on_each_row() {
    let names = ["+1", "eyes", "tada", "rocket", "heart", "fire", "clap", "pray", "wave", "smile", "joy", "100"];
    for icons in [false, true] {
        let mut s = booted(64, 40, false);
        s.d.app.settings.icons = icons;
        open(&mut s, vec![("hello", reactions(&names))]);
        s.d.screen();
        assert!(chips_read_as_drawn(&s, &names).len() >= 2, "icons {icons}: the chips wrap");
    }
}

#[test]
fn a_picture_emoji_s_spot_is_its_two_cells() {
    let mut s = booted(120, 40, true);
    open(&mut s, vec![("ship it :party-blob: now", Vec::new())]);
    drawn(&mut s);
    let buf = s.d.buffer();
    let rows = cells(&buf);
    assert_eq!(rows.len(), 1, "{rows:?}");
    let (y, xs) = &rows[0];
    let emoji: Vec<TipSpot> = spots(&s).into_iter().filter(|t| matches!(t.tip, Tip::Emoji(_))).collect();
    let ts = emoji.first().map(|t| t.ts).expect("a spot");
    assert_eq!(
        emoji,
        [TipSpot { y: *y, x0: xs[0], x1: xs[0] + 2, ts, tip: Tip::Emoji("party-blob".into()), name: String::new() }]
    );
    assert_eq!(xs, &[xs[0], xs[0] + 1]);
}

#[test]
fn a_chip_of_a_picture_holds_its_two_cells() {
    let mut s = booted(120, 40, true);
    open(&mut s, vec![("hello", reactions(&["party-blob"]))]);
    drawn(&mut s);
    let buf = s.d.buffer();
    let rows = cells(&buf);
    assert_eq!(rows.len(), 1, "{rows:?}");
    let (y, xs) = &rows[0];
    let all = spots(&s);
    assert_eq!(all.len(), 1, "a chip, and no emoji spot of its own: {all:?}");
    assert_eq!((all[0].y, &all[0].tip), (*y, &Tip::Reaction(0)));
    // A pad or a cap, the picture, the count, a pad or a cap.
    assert_eq!((all[0].x0, all[0].x1), (xs[0] - 1, xs[0] + 5));
}

#[test]
fn pictures_off_an_emoji_is_text_and_has_no_spot() {
    let mut s = booted(120, 40, false);
    open(&mut s, vec![("ship it :party-blob: now", Vec::new())]);
    drawn(&mut s);
    assert!(s.d.screen().contains(":party-blob:"));
    assert!(spots(&s).is_empty(), "{:?}", spots(&s));
}
