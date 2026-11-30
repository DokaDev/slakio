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
