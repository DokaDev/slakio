use super::super::{EMOJI_PER_FRAME, ENTRIES_MAX, Images, Look};
use crate::app::requests::Requests;
use slakio_core::images::{EMOJI_HOSTS, Source};
use slakio_core::model::{FILE_HOST, WorkspaceId};
use std::time::Instant;

fn ws() -> WorkspaceId {
    WorkspaceId::new("T1")
}

fn emoji(n: usize) -> String {
    format!("https://{}/T1/e{n}/x.png", EMOJI_HOSTS[0])
}

fn thumb(n: usize) -> Source {
    Source::Thumb(format!("https://{FILE_HOST}/files-tmb/T1-F{n}/x.png"))
}

fn photo(n: usize) -> Source {
    Source::Avatar(format!("https://{}/T1-U{n}/x.png", slakio_core::images::AVATAR_HOSTS[0]))
}

/// A frame drawn showing `others` (previews, photos) and emoji `0..emoji_count`, then asked
/// for: how many emoji were in the share (looked at), and how many past it.
fn frame(images: &mut Images, others: &[Source], emoji_count: usize) -> (usize, usize) {
    for source in others {
        images.look(&ws(), source);
    }
    let looks: Vec<Option<Look>> = (0..emoji_count).map(|n| images.look_emoji_in_share(&ws(), &emoji(n))).collect();
    images.ask(&mut Requests::default(), Instant::now());
    (looks.iter().filter(|l| l.is_some()).count(), looks.iter().filter(|l| l.is_none()).count())
}

#[test]
fn the_emoji_share_is_what_other_pictures_on_screen_leave_up_to_its_ceiling() {
    let mut images = Images { on: true, ..Images::default() };
    assert_eq!(images.emoji_share(), EMOJI_PER_FRAME);
    assert_eq!(EMOJI_PER_FRAME, ENTRIES_MAX - 32);
    // No other picture: the ceiling, whatever the emoji asked or held.
    assert_eq!(frame(&mut images, &[], 200), (EMOJI_PER_FRAME, 200 - EMOJI_PER_FRAME));
    assert_eq!(images.emoji_share(), EMOJI_PER_FRAME, "the emoji never shrink their own share");
    // Fewer others than the 32 kept for them: still the ceiling.
    let few: Vec<Source> = (0..20).map(thumb).collect();
    frame(&mut images, &few, 0);
    assert_eq!(images.emoji_share(), EMOJI_PER_FRAME);
    // 50 others (the latest frame and the one before, counted once): the share shrinks to 110.
    let mut many: Vec<Source> = (0..30).map(thumb).collect();
    many.extend((0..20).map(photo));
    frame(&mut images, &many, 0);
    assert_eq!(images.emoji_share(), ENTRIES_MAX - 50);
    let (in_share, past) = frame(&mut images, &many, 200);
    assert_eq!((in_share, past), (ENTRIES_MAX - 50, 200 - (ENTRIES_MAX - 50)), "the frame keeps to it");
    assert_eq!(images.emoji_share(), ENTRIES_MAX - 50, "drawing to the share changes it not");
    // More others than the room: none at all, never below.
    let crowd: Vec<Source> = (0..200).map(thumb).collect();
    frame(&mut images, &crowd, 0);
    assert_eq!(images.emoji_share(), 0);
    // Both frames without them: the ceiling again.
    frame(&mut images, &[], 0);
    assert_eq!(images.emoji_share(), 0, "the frame before still showed them");
    frame(&mut images, &[], 0);
    assert_eq!(images.emoji_share(), EMOJI_PER_FRAME);
}

#[test]
fn pictures_off_reset_the_share() {
    let mut images = Images { on: true, ..Images::default() };
    let crowd: Vec<Source> = (0..100).map(thumb).collect();
    frame(&mut images, &crowd, 0);
    assert_eq!(images.emoji_share(), ENTRIES_MAX - 100);
    images.tty = false;
    images.resolve();
    assert_eq!(images.emoji_share(), EMOJI_PER_FRAME);
    assert_eq!(images.look_emoji_in_share(&ws(), &emoji(0)), Some(Look::Pending), "off: text, no box");
}

/// Emoji drawn as boxes past a share that grew after the frame (the other pictures left the
/// screen): the loop wakes once for a frame that draws them, and then settles.
#[test]
fn a_frame_past_a_share_that_grew_wakes_the_loop_once() {
    let mut images = Images { on: true, ..Images::default() };
    let others: Vec<Source> = (0..40).map(thumb).collect();
    frame(&mut images, &others, 0);
    assert_eq!(images.emoji_share(), ENTRIES_MAX - 40);
    // Past the share with the others still on screen: no room, no wake.
    assert_eq!(frame(&mut images, &others, 125).1, 5);
    assert_eq!(images.retry_at(), None);
    frame(&mut images, &[], 125);
    assert_eq!(images.retry_at(), None, "the frame before still showed them");
    // The others gone from both frames: room for the five drawn as boxes.
    assert_eq!(frame(&mut images, &[], 125).1, 5, "past the share it was drawn with");
    assert_eq!(images.emoji_share(), EMOJI_PER_FRAME);
    let at = images.retry_at().expect("a wake for one more frame");
    assert!(images.woke(at), "the loop draws again");
    assert_eq!(images.retry_at(), None, "once");
    assert_eq!(frame(&mut images, &[], 125), (125, 0), "that frame draws them all");
    assert_eq!(images.retry_at(), None, "settled");
    assert!(!images.woke(Instant::now()));
}

/// A frame whose message only measured gave its part of the share back after the emoji shown
/// below it were drawn past the share: one more frame, never two in a row for the same layout.
#[test]
fn a_frame_that_gave_its_share_back_wakes_the_loop_once_not_twice_in_a_row() {
    let mut images = Images { on: true, ..Images::default() };
    let late = |images: &mut Images| {
        let from = images.mark();
        for n in 0..10 {
            images.look_emoji_in_share(&ws(), &emoji(1000 + n));
        }
        let to = images.mark();
        let past = (0..130).filter(|n| images.look_emoji_in_share(&ws(), &emoji(*n)).is_none()).count();
        images.not_shown(from, to);
        images.ask(&mut Requests::default(), Instant::now());
        past
    };
    assert_eq!(late(&mut images), 12, "the measured message took ten of the share");
    let at = images.retry_at().expect("room after all: one more frame");
    assert!(images.woke(at));
    assert_eq!(late(&mut images), 12, "the same layout again");
    assert_eq!(images.retry_at(), None, "not twice in a row: the loop settles");
    frame(&mut images, &[], 0);
    late(&mut images);
    assert!(images.retry_at().is_some(), "after a frame that needed none, again");
}
