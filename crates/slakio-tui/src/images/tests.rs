use super::*;
use crate::app::requests::Requests;
use slakio_core::backend::{Command, FailKind, Request};
use slakio_core::images::BYTES_MAX;
use slakio_core::model::FILE_HOST;

fn ws() -> WorkspaceId {
    WorkspaceId::new("T1")
}

fn thumb(n: usize) -> Source {
    Source::Thumb(format!("https://{FILE_HOST}/files-tmb/T1-F{n}/x.png"))
}

fn on() -> Images {
    Images { on: true, ..Images::default() }
}

/// `job` made ready as a picture of `png` bytes, 3 × 2 cells.
fn ready(job: &Job, png: usize) -> Prepared {
    let bytes = vec![0; png];
    Prepared {
        id: job.id,
        cols: 3,
        rows: 2,
        bytes: png,
        transmit: graphics::transmit(job.id, 3, 2, &bytes),
        from: (6, 4, "png"),
        moving: Default::default(),
    }
}

fn key(job: &Job) -> (Source, Generation) {
    (job.source.clone(), job.request)
}

/// `source` drawn, asked for and answered: its job.
fn fetch(images: &mut Images, requests: &mut Requests, source: &Source) -> Job {
    let now = Instant::now();
    assert_eq!(images.look(&ws(), source), Look::Pending);
    assert!(images.ask(requests, now));
    let r = requests.take().pop().expect("asked");
    assert_eq!(r.command, Command::Image { source: source.clone(), max: BYTES_MAX, list: false });
    assert_eq!(r.workspace, Some(ws()));
    images.answered(r.id, vec![1, 2, 3]).expect("a job")
}

#[test]
fn off_nothing_is_wanted_or_asked() {
    let (mut images, mut requests) = (Images::default(), Requests::default());
    assert_eq!(images.look(&ws(), &thumb(1)), Look::Pending);
    assert!(!images.ask(&mut requests, Instant::now()));
    assert!(requests.take().is_empty());
}

#[test]
fn a_picture_drawn_is_asked_for_once_decoded_and_sent_to_the_terminal() {
    let (mut images, mut requests) = (on(), Requests::default());
    let job = fetch(&mut images, &mut requests, &thumb(1));
    assert_eq!(job.shape, Shape::Preview);
    // Drawn again while it comes: not asked again.
    assert_eq!(images.look(&ws(), &thumb(1)), Look::Pending);
    assert!(!images.ask(&mut requests, Instant::now()));
    images.decoded(key(&job), Ok(ready(&job, 10)));
    let sent = images.take_graphics();
    assert!(sent.starts_with("\x1b_Ga=T,U=1,f=100,t=d,i=1,c=3,r=2,q=2"), "{sent:?}");
    assert_eq!(images.take_graphics(), "", "sent once");
    assert_eq!(images.look(&ws(), &thumb(1)), Look::Ready { id: 1, cols: 3, rows: 2 });
}

#[test]
fn at_most_a_few_are_asked_at_once() {
    let (mut images, mut requests) = (on(), Requests::default());
    for n in 0..10 {
        images.look(&ws(), &thumb(n));
    }
    images.ask(&mut requests, Instant::now());
    assert_eq!(requests.take().len(), IN_FLIGHT_MAX);
}

#[test]
fn a_failure_says_why_and_only_a_passing_one_is_asked_again_later() {
    let (mut images, mut requests) = (on(), Requests::default());
    let now = Instant::now();
    for (n, kind, why, again) in [
        (1, FailKind::TooLarge, Why::TooLarge, false),
        (2, FailKind::Api { code: "not_an_image".into() }, Why::Unreadable, false),
        (3, FailKind::Api { code: "file_not_available".into() }, Why::NotLoaded, false),
        (4, FailKind::Network, Why::NotLoaded, true),
        (5, FailKind::CapReached, Why::NotLoaded, true),
    ] {
        images.look(&ws(), &thumb(n));
        images.ask(&mut requests, now);
        let r = requests.take().pop().unwrap();
        assert!(images.failed(r.id, &kind, now));
        assert_eq!(images.look(&ws(), &thumb(n)), Look::Failed(why), "{kind:?}");
        assert!(!images.ask(&mut requests, now), "{kind:?}: not at once");
        images.look(&ws(), &thumb(n));
        assert_eq!(images.ask(&mut requests, now + RETRY_AFTER), again, "{kind:?}");
        requests.take();
    }
    assert!(!images.failed(Generation(999), &FailKind::Network, now), "not a picture's request");
}

#[test]
fn a_refused_picture_is_never_asked_again() {
    let (mut images, mut requests) = (on(), Requests::default());
    let job = fetch(&mut images, &mut requests, &thumb(1));
    images.decoded(key(&job), Err(Refused::TooLarge));
    assert_eq!(images.look(&ws(), &thumb(1)), Look::Failed(Why::TooLarge));
    assert!(!images.ask(&mut requests, Instant::now() + RETRY_AFTER * 2));
    assert_eq!(images.take_graphics(), "");
}

#[test]
fn the_terminal_holds_at_most_so_many_pictures_and_bytes() {
    let (mut images, mut requests) = (on(), Requests::default());
    for n in 0..ENTRIES_MAX + 3 {
        let job = fetch(&mut images, &mut requests, &thumb(n));
        images.decoded(key(&job), Ok(ready(&job, 100)));
    }
    assert_eq!(images.held().0, ENTRIES_MAX);
    let out = images.take_graphics();
    assert!(out.contains("a=d,d=I,i=1,q=2") && out.contains("a=d,d=I,i=3,q=2"), "the oldest went");
    assert!(!out.contains("a=d,d=I,i=4,"));
    assert_eq!(images.look(&ws(), &thumb(0)), Look::Pending, "gone: fetched again when drawn");
    // A frame drawing none of those held: they are no longer on screen.
    images.ask(&mut requests, Instant::now());
    requests.take();
    // Bytes: a large one pushes the others out, never itself.
    let job = fetch(&mut images, &mut requests, &thumb(1000));
    images.decoded(key(&job), Ok(ready(&job, BYTES_CAP)));
    assert_eq!(images.held(), (1, BYTES_CAP));
}

#[test]
fn the_least_recently_drawn_goes_first() {
    let (mut images, mut requests) = (on(), Requests::default());
    for n in 0..ENTRIES_MAX {
        let job = fetch(&mut images, &mut requests, &thumb(n));
        images.decoded(key(&job), Ok(ready(&job, 10)));
    }
    images.take_graphics();
    // The first one is drawn again: the second is now the oldest.
    images.look(&ws(), &thumb(0));
    images.ask(&mut requests, Instant::now());
    let job = fetch(&mut images, &mut requests, &thumb(999));
    images.decoded(key(&job), Ok(ready(&job, 10)));
    let out = images.take_graphics();
    assert!(out.contains("a=d,d=I,i=2,q=2"), "{out:?}");
    assert!(matches!(images.look(&ws(), &thumb(0)), Look::Ready { .. }));
}

#[test]
fn a_late_or_unknown_answer_changes_nothing() {
    let (mut images, mut requests) = (on(), Requests::default());
    assert!(images.answered(Generation(5), vec![1]).is_none());
    let stray = Job {
        source: thumb(1),
        request: Generation(77),
        id: 9,
        bytes: Vec::new(),
        shape: Shape::Preview,
        from_cache: false,
        empty: false,
        stored: false,
        epoch: 0,
    };
    images.decoded(key(&stray), Ok(ready(&stray, 10)));
    assert_eq!(images.take_graphics(), "", "never asked: not sent");
    let job = fetch(&mut images, &mut requests, &thumb(2));
    images.decoded(key(&job), Ok(ready(&job, 10)));
    images.decoded(key(&job), Ok(ready(&job, 10)));
    assert_eq!(images.held().0, 1, "decoded twice: held once");
}

#[test]
fn a_photo_is_decoded_for_the_picture_slot() {
    let (mut images, mut requests) = (on(), Requests::default());
    let photo = Source::Avatar(format!("https://{}/x.png", slakio_core::images::AVATAR_HOSTS[0]));
    assert_eq!(fetch(&mut images, &mut requests, &photo).shape, Shape::Photo { cols: 4, rows: 2 });
}

#[test]
fn a_photo_in_the_list_s_chip_is_a_picture_of_its_own_beside_the_slot_s() {
    let (mut images, mut requests) = (on(), Requests::default());
    let photo = Source::Avatar(format!("https://{}/x.png", slakio_core::images::AVATAR_HOSTS[0]));
    let slot = fetch(&mut images, &mut requests, &photo);
    assert_eq!(images.look_as(&ws(), &photo, CHIP_PHOTO), Look::Pending, "the chip's is not the slot's");
    assert!(images.ask(&mut requests, Instant::now()));
    assert!(requests.take().is_empty(), "nothing asked again: made from the slot's bytes");
    let chip = images.take_lookups().pop().expect("the chip's job");
    assert_eq!((chip.bytes.as_slice(), chip.from_cache), (&[1, 2, 3][..], false), "the bytes fetched");
    assert_eq!(chip.shape, Shape::Photo { cols: 2, rows: 1 });
    assert_ne!(chip.id, slot.id);
    // Each result goes to its own picture, whichever comes first.
    let made = |job: &Job, cols, rows| Prepared {
        id: job.id,
        cols,
        rows,
        bytes: 5,
        transmit: graphics::transmit(job.id, cols, rows, &[0; 5]),
        from: (4, 4, "png"),
        moving: Default::default(),
    };
    images.decoded(key(&chip), Ok(made(&chip, 2, 1)));
    images.decoded(key(&slot), Ok(made(&slot, 4, 2)));
    assert_eq!(images.look_as(&ws(), &photo, CHIP_PHOTO), Look::Ready { id: chip.id, cols: 2, rows: 1 });
    assert_eq!(images.look(&ws(), &photo), Look::Ready { id: slot.id, cols: 4, rows: 2 });
    assert_eq!(images.held(), (2, 10));
    // Photos off: both leave the terminal.
    images.take_graphics();
    images.forget_photos();
    let sent = images.take_graphics();
    assert!(sent.contains(&graphics::delete(chip.id)) && sent.contains(&graphics::delete(slot.id)), "{sent:?}");
    assert_eq!(images.held(), (0, 0));
}

fn kitty() -> detect::Env {
    detect::Env { term: "xterm-kitty".into(), ..detect::Env::default() }
}

#[test]
fn turned_off_every_picture_leaves_the_terminal_at_once() {
    let mut images = Images { env: kitty(), setting: "auto".into(), tty: true, ..Images::default() };
    images.resolve();
    assert!(images.on);
    let mut requests = Requests::default();
    let job = fetch(&mut images, &mut requests, &thumb(1));
    images.decoded(key(&job), Ok(ready(&job, 10)));
    images.take_graphics();
    assert_eq!(images.choose("off"), Chosen::Done);
    assert!(!images.on);
    assert_eq!(
        images.take_graphics(),
        "\x1b_Ga=d,d=I,i=1,q=2\x1b\\\x1b_Ga=d,d=A,q=2\x1b\\",
        "each by its id (a virtual placement may outlive a delete of all), then all"
    );
    assert_eq!(images.look(&ws(), &thumb(1)), Look::Pending);
    assert!(!images.ask(&mut requests, Instant::now()), "nothing asked while off");
    assert_eq!(images.held(), (0, 0));
    // On again: what is drawn is asked for again.
    assert_eq!(images.choose("auto"), Chosen::Done);
    assert_eq!(images.take_graphics(), "", "nothing written turning on");
    images.look(&ws(), &thumb(1));
    assert!(images.ask(&mut requests, Instant::now()));
}

#[test]
fn on_where_slakio_cannot_tell_is_said_and_the_variable_pins_the_choice() {
    let plain = detect::Env { term: "xterm-256color".into(), ..detect::Env::default() };
    let mut images = Images { env: plain, setting: "auto".into(), tty: true, ..Images::default() };
    images.resolve();
    assert!(!images.on);
    assert_eq!(images.choose("on"), Chosen::Forced);
    assert!(images.on);
    let pinned = detect::Env { images: Some("off".into()), ..kitty() };
    let mut images = Images { env: pinned, setting: "auto".into(), tty: true, ..Images::default() };
    images.resolve();
    assert_eq!(images.choose("on"), Chosen::Pinned("off".into()));
    assert!(!images.on, "the variable wins");
    assert_eq!(images.choose("off"), Chosen::Done, "the same as the variable: nothing to say");
}

#[test]
fn leaving_photos_removes_them_from_the_terminal_and_keeps_previews() {
    let (mut images, mut requests) = (on(), Requests::default());
    let photo = Source::Avatar(format!("https://{}/x.png", slakio_core::images::AVATAR_HOSTS[0]));
    for s in [thumb(1), photo.clone()] {
        let job = fetch(&mut images, &mut requests, &s);
        images.decoded(key(&job), Ok(ready(&job, 10)));
    }
    images.take_graphics();
    images.forget_photos();
    assert_eq!(images.take_graphics(), "\x1b_Ga=d,d=I,i=2,q=2\x1b\\");
    assert_eq!(images.held(), (1, 10));
    assert!(matches!(images.look(&ws(), &thumb(1)), Look::Ready { .. }));
}

#[test]
fn a_result_for_a_request_no_longer_waited_for_changes_nothing() {
    let mut images = Images { env: kitty(), setting: "auto".into(), tty: true, ..Images::default() };
    images.resolve();
    let mut requests = Requests::default();
    let old = fetch(&mut images, &mut requests, &thumb(1));
    images.choose("off");
    images.choose("auto");
    images.take_graphics();
    let new = fetch(&mut images, &mut requests, &thumb(1));
    assert_ne!(old.request, new.request);
    images.decoded(key(&old), Ok(ready(&old, 10)));
    assert_eq!(images.take_graphics(), "", "the old request's picture is not sent");
    assert_eq!(images.look(&ws(), &thumb(1)), Look::Pending);
    images.decoded(key(&new), Ok(ready(&new, 10)));
    assert!(matches!(images.look(&ws(), &thumb(1)), Look::Ready { id, .. } if id == new.id));
}

#[test]
fn what_a_frame_only_laid_out_is_neither_asked_for_nor_drawn() {
    let (mut images, mut requests) = (on(), Requests::default());
    let held = fetch(&mut images, &mut requests, &thumb(0));
    images.decoded(key(&held), Ok(ready(&held, 10)));
    images.look(&ws(), &thumb(1));
    let from = images.mark();
    // A message measured above the screen: its pictures are only laid out.
    images.look(&ws(), &thumb(2));
    images.look(&ws(), &thumb(0));
    images.not_shown(from, images.mark());
    images.look(&ws(), &thumb(3));
    images.ask(&mut requests, Instant::now());
    let asked: Vec<Source> = requests
        .take()
        .into_iter()
        .filter_map(|r| match r.command {
            Command::Image { source, .. } => Some(source),
            _ => None,
        })
        .collect();
    assert_eq!(asked, [thumb(1), thumb(3)]);
}

#[test]
fn a_busy_or_offline_backend_is_asked_again_soon() {
    let (mut images, mut requests) = (on(), Requests::default());
    let now = Instant::now();
    for (n, kind) in [(1, FailKind::Busy), (2, FailKind::Offline)] {
        images.look(&ws(), &thumb(n));
        images.ask(&mut requests, now);
        let r = requests.take().pop().unwrap();
        images.failed(r.id, &kind, now);
        images.look(&ws(), &thumb(n));
        assert!(!images.ask(&mut requests, now + RETRY_SOON / 2), "{kind:?}");
        images.look(&ws(), &thumb(n));
        assert!(images.ask(&mut requests, now + RETRY_SOON), "{kind:?}: in seconds, not a minute");
        requests.take();
    }
}

#[test]
fn failures_kept_are_bounded() {
    let (mut images, mut requests) = (on(), Requests::default());
    let now = Instant::now();
    for n in 0..2000 {
        images.look(&ws(), &thumb(n));
        images.ask(&mut requests, now);
        let r = requests.take().pop().unwrap();
        images.failed(r.id, &FailKind::TooLarge, now);
    }
    assert_eq!(images.failures(), FAILED_MAX);
    assert!(images.entries.len() <= FAILED_MAX);
    assert_eq!(images.look(&ws(), &thumb(1999)), Look::Failed(Why::TooLarge), "the newest are kept");
}

#[test]
fn photos_on_their_way_are_not_waited_for_once_photos_are_off() {
    let (mut images, mut requests) = (on(), Requests::default());
    let photo = Source::Avatar(format!("https://{}/x.png", slakio_core::images::AVATAR_HOSTS[0]));
    images.look(&ws(), &photo);
    images.ask(&mut requests, Instant::now());
    let r = requests.take().pop().unwrap();
    images.forget_photos();
    assert!(images.answered(r.id, vec![1]).is_none(), "its answer is dropped");
    assert_eq!(images.held(), (0, 0));
}

#[test]
fn auto_where_the_terminal_shows_no_pictures_says_so() {
    let plain = detect::Env { term: "xterm-256color".into(), ..detect::Env::default() };
    let mut images = Images { env: plain, setting: "off".into(), tty: true, ..Images::default() };
    images.resolve();
    assert_eq!(images.choose("auto"), Chosen::NotHere);
    assert!(!images.on);
}

/// One shown frame drawing `shown`, then what it asked for, each answered and made ready at once
/// unless `hold`: the requests (still on their way when held).
fn frame_of(images: &mut Images, requests: &mut Requests, shown: &[Source], hold: bool) -> Vec<Generation> {
    for source in shown {
        images.look(&ws(), source);
    }
    images.ask(requests, Instant::now());
    let mut out = Vec::new();
    for r in requests.take() {
        out.push(r.id);
        if !hold {
            let job = images.answered(r.id, vec![1]).expect("a job");
            images.decoded(key(&job), Ok(ready(&job, 10)));
        }
    }
    out
}

#[test]
fn more_pictures_on_screen_than_the_terminal_holds_are_asked_once_and_none_shown_is_removed() {
    let (mut images, mut requests) = (on(), Requests::default());
    let shown: Vec<Source> = (0..ENTRIES_MAX + 10).map(thumb).collect();
    let mut asked = 0;
    for round in 0..40 {
        let now = frame_of(&mut images, &mut requests, &shown, false);
        assert!(now.len() <= IN_FLIGHT_MAX);
        asked += now.len();
        assert!(!images.take_graphics().contains("a=d"), "round {round}: a picture on screen left the terminal");
    }
    assert_eq!(asked, ENTRIES_MAX, "each asked once, as many as the terminal holds");
    assert_eq!(images.held().0, ENTRIES_MAX);
    assert!(frame_of(&mut images, &mut requests, &shown, false).is_empty(), "settled");
    let ready = shown.iter().filter(|s| matches!(images.look(&ws(), s), Look::Ready { .. })).count();
    assert_eq!(ready, ENTRIES_MAX, "the rest stand in for themselves");
}

#[test]
fn a_picture_with_no_room_left_is_parked_until_the_screen_changes() {
    let (mut images, mut requests) = (on(), Requests::default());
    let held: Vec<Source> = (0..ENTRIES_MAX).map(thumb).collect();
    for _ in 0..ENTRIES_MAX {
        frame_of(&mut images, &mut requests, &held, false);
    }
    assert_eq!(images.held().0, ENTRIES_MAX);
    images.take_graphics();
    // Only the newcomer on screen for two frames: the others may make room, so it is asked.
    let extra = [thumb(999)];
    assert!(frame_of(&mut images, &mut requests, &extra, true).is_empty(), "the frame before still showed them all");
    let ids = frame_of(&mut images, &mut requests, &extra, true);
    assert_eq!(ids.len(), 1);
    // They are all back on screen with it before its bytes come: nothing shown is removed, it
    // waits.
    let all: Vec<Source> = held.iter().chain(&extra).cloned().collect();
    frame_of(&mut images, &mut requests, &all, true);
    let job = images.answered(ids[0], vec![1]).expect("a job");
    images.decoded(key(&job), Ok(ready(&job, 10)));
    assert_eq!(images.take_graphics(), "", "neither sent nor anything removed");
    assert_eq!(images.held().0, ENTRIES_MAX);
    // The same screen: parked, not asked.
    for _ in 0..3 {
        assert!(frame_of(&mut images, &mut requests, &all, true).is_empty());
        assert_eq!(images.entries.get(&(extra[0].clone(), Shape::Preview)), Some(&Entry::Parked { bytes: 10 }));
    }
    // The screen changes: asked again once there is room (the frame before still showed the
    // others).
    assert!(frame_of(&mut images, &mut requests, &extra, true).is_empty());
    assert_eq!(frame_of(&mut images, &mut requests, &extra, true).len(), 1);
}

#[test]
fn a_frame_draws_at_most_so_many_emoji_pictures() {
    let images = on();
    let address = |n: usize| format!("https://{}/T1/e{n}/0.png", slakio_core::images::EMOJI_HOSTS[0]);
    for n in 0..EMOJI_PER_FRAME + 5 {
        images.look_emoji(&ws(), &address(n));
    }
    // One already looked at is looked at again, whatever the count.
    images.look_emoji(&ws(), &address(0));
    let wanted: Vec<Source> = images.wanted.borrow().iter().map(|w| w.1.0.clone()).collect();
    assert_eq!(wanted.len(), EMOJI_PER_FRAME + 1);
    assert!(wanted.iter().all(|s| *s != Source::Emoji(address(EMOJI_PER_FRAME))));
}

#[test]
fn a_list_photo_yields_its_room_to_a_timeline_picture() {
    let (mut images, mut requests) = (on(), Requests::default());
    let photo = |n: usize| Source::Avatar(format!("https://{}/p{n}.png", slakio_core::images::AVATAR_HOSTS[0]));
    let chips: Vec<Source> = (0..ENTRIES_MAX).map(photo).collect();
    let draw_chips = |images: &Images| {
        for c in &chips {
            images.look_as(&ws(), c, CHIP_PHOTO);
        }
    };
    for _ in 0..ENTRIES_MAX {
        draw_chips(&images);
        images.ask(&mut requests, Instant::now());
        for r in requests.take() {
            let job = images.answered(r.id, vec![1]).expect("a job");
            images.decoded(key(&job), Ok(ready(&job, 10)));
        }
    }
    assert_eq!(images.held().0, ENTRIES_MAX);
    images.take_graphics();
    // A timeline picture and one more list photo on screen with them: the picture is asked
    // first, the photo not at all (no room).
    let preview = thumb(1);
    draw_chips(&images);
    images.look_as(&ws(), &photo(999), CHIP_PHOTO);
    images.look(&ws(), &preview);
    images.ask(&mut requests, Instant::now());
    let asked = requests.take();
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert_eq!(asked[0].command, Command::Image { source: preview.clone(), max: BYTES_MAX, list: false });
    let job = images.answered(asked[0].id, vec![1]).expect("a job");
    images.decoded(key(&job), Ok(ready(&job, 10)));
    let sent = images.take_graphics();
    assert!(sent.contains("a=d,d=I,i=1,q=2"), "the oldest list photo made room: {sent:?}");
    assert!(matches!(images.look(&ws(), &preview), Look::Ready { .. }));
    assert_eq!(images.held().0, ENTRIES_MAX);
}

#[test]
fn emoji_only_laid_out_give_the_frame_s_share_back_and_what_is_shown_keeps_it() {
    let images = on();
    let address = |n: usize| format!("https://{}/T1/e{n}/0.png", slakio_core::images::EMOJI_HOSTS[0]);
    // Shown first: e0. Then a message measured off screen looks at e0 and a share's worth more.
    images.look_emoji(&ws(), &address(0));
    let from = images.mark();
    for n in 0..=EMOJI_PER_FRAME {
        images.look_emoji(&ws(), &address(n));
    }
    images.not_shown(from, images.mark());
    // What is shown next has the share back, all but e0, which what is shown still holds.
    for n in 100..100 + EMOJI_PER_FRAME {
        images.look_emoji(&ws(), &address(n));
    }
    let wanted: Vec<Source> = images.wanted.borrow().iter().filter(|w| w.2).map(|w| w.1.0.clone()).collect();
    let mut expected: Vec<Source> =
        [0].into_iter().chain(100..99 + EMOJI_PER_FRAME).map(|n| Source::Emoji(address(n))).collect();
    expected.sort_by_key(|s| s.address().to_string());
    let mut got = wanted.clone();
    got.sort_by_key(|s| s.address().to_string());
    assert_eq!(got, expected, "the share holds for what is shown: {EMOJI_PER_FRAME}");
}

/// A diagnostics file of its own for test `name`, and what reads it.
fn diag_file(name: &str) -> (Diag, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("slakio-tui-diag-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("pictures.log");
    (Diag::to(path.clone()), path)
}

#[test]
fn with_the_diagnostics_on_each_stage_of_a_picture_has_a_line_naming_no_address() {
    let (diag, path) = diag_file("stages");
    let (mut images, mut requests) = (on(), Requests::default());
    images.set_diag(diag.clone());
    let job = fetch(&mut images, &mut requests, &thumb(1));
    images.decoded(key(&job), Ok(ready(&job, 10)));
    for _ in 0..3 {
        assert!(matches!(images.look(&ws(), &thumb(1)), Look::Ready { .. }));
    }
    let job = fetch(&mut images, &mut requests, &thumb(2));
    images.decoded(key(&job), Err(Refused::Unreadable));
    assert_eq!(images.look(&ws(), &thumb(3)), Look::Pending);
    images.ask(&mut requests, Instant::now());
    let r = requests.take().pop().expect("asked");
    assert!(images.failed(r.id, &FailKind::Network, Instant::now()));
    diag.flush();
    let text = std::fs::read_to_string(&path).unwrap();
    let id = diag.id(thumb(1).address());
    for line in [
        format!("thumb asked ui id={id} shape=preview again=false"),
        format!("thumb decoded ok id={id} shape=preview w=6 h=4 format=png bytes=10"),
        format!("thumb drawn ok id={id} shape=preview"),
        format!("thumb refused decode-unreadable id={}", diag.id(thumb(2).address())),
        format!("thumb failed network id={} shape=preview retry=60", diag.id(thumb(3).address())),
    ] {
        assert!(text.contains(&line), "no `{line}` in\n{text}");
    }
    assert_eq!(text.matches(" drawn ").count(), 1, "drawn once: {text}");
    assert!(!text.contains("files-tmb") && !text.contains("T1-F"), "{text}");
    // Off: the same flow writes nothing.
    let (mut off, mut requests) = (on(), Requests::default());
    let job = fetch(&mut off, &mut requests, &thumb(1));
    off.decoded(key(&job), Ok(ready(&job, 10)));
    diag.flush();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
}

#[test]
fn with_the_diagnostics_on_a_parked_picture_says_so() {
    let (diag, path) = diag_file("parked");
    let (mut images, mut requests) = (on(), Requests::default());
    images.set_diag(diag.clone());
    let held: Vec<Source> = (0..ENTRIES_MAX).map(thumb).collect();
    for _ in 0..ENTRIES_MAX {
        frame_of(&mut images, &mut requests, &held, false);
    }
    let extra = [thumb(999)];
    frame_of(&mut images, &mut requests, &extra, true);
    let ids = frame_of(&mut images, &mut requests, &extra, true);
    let all: Vec<Source> = held.iter().chain(&extra).cloned().collect();
    frame_of(&mut images, &mut requests, &all, true);
    let job = images.answered(ids[0], vec![1]).expect("a job");
    images.decoded(key(&job), Ok(ready(&job, 10)));
    diag.flush();
    let text = std::fs::read_to_string(&path).unwrap();
    let line = format!(
        "thumb parked room id={} shape=preview held={ENTRIES_MAX} bytes={}",
        diag.id(extra[0].address()),
        10 * ENTRIES_MAX
    );
    assert!(text.contains(&line), "no `{line}` in\n{text}");
}

#[test]
fn with_the_diagnostics_on_the_frame_s_emoji_share_and_the_in_flight_cap_are_told_once() {
    let (diag, path) = diag_file("skips");
    let (mut images, mut requests) = (on(), Requests::default());
    images.set_diag(diag.clone());
    let emoji = |n: usize| format!("https://emoji.example/T1/e{n}/x.png");
    for _ in 0..2 {
        for n in 0..=EMOJI_PER_FRAME {
            let _ = images.look_emoji(&ws(), &emoji(n));
        }
        images.ask(&mut requests, Instant::now());
    }
    diag.flush();
    let text = std::fs::read_to_string(&path).unwrap();
    let past = diag.id(&emoji(EMOJI_PER_FRAME));
    let share = format!("emoji skipped share id={past} shape=emoji share={EMOJI_PER_FRAME}");
    assert_eq!(text.matches(&share).count(), 1, "once: {text}");
    let cap = format!("in_flight={CDN_IN_FLIGHT_MAX}");
    let fifth = text.lines().filter(|l| l.contains("emoji skipped in-flight") && l.contains(&cap)).count();
    assert_eq!(fifth, 1, "the first one past the cap, once: {text}");
    assert!(!text.contains("example"), "{text}");
}

mod room;

#[test]
fn a_photo_on_its_way_for_one_place_is_waited_for_by_the_other() {
    let (mut images, mut requests) = (on(), Requests::default());
    let photo = Source::Avatar(format!("https://{}/x.png", slakio_core::images::AVATAR_HOSTS[0]));
    // The chip's asked for first, as the list's.
    images.look_as(&ws(), &photo, CHIP_PHOTO);
    images.ask(&mut requests, Instant::now());
    let r = requests.take().pop().expect("asked for the chip");
    assert_eq!(r.command, Command::Image { source: photo.clone(), max: BYTES_MAX, list: true });
    // The slot wants it while it is on its way: not asked twice.
    for _ in 0..3 {
        assert_eq!(images.look(&ws(), &photo), Look::Pending);
        images.look_as(&ws(), &photo, CHIP_PHOTO);
        images.ask(&mut requests, Instant::now());
        assert!(requests.take().is_empty() && images.take_lookups().is_empty(), "the slot waits");
    }
    let chip = images.answered(r.id, vec![7, 7]).expect("a job");
    images.look(&ws(), &photo);
    images.ask(&mut requests, Instant::now());
    assert!(requests.take().is_empty());
    let slot = images.take_lookups().pop().expect("the slot's job, from the chip's bytes");
    assert_eq!((slot.bytes.as_slice(), slot.shape), (&[7, 7][..], PHOTO));
    images.decoded(key(&slot), Ok(ready(&slot, 5)));
    images.decoded(key(&chip), Ok(ready(&chip, 5)));
    assert!(matches!(images.look(&ws(), &photo), Look::Ready { id, .. } if id == slot.id));
    // Failed for the chip, the slot asks for it itself (as the timeline's).
    let other = Source::Avatar(format!("https://{}/y.png", slakio_core::images::AVATAR_HOSTS[0]));
    images.look_as(&ws(), &other, CHIP_PHOTO);
    images.ask(&mut requests, Instant::now());
    let r = requests.take().pop().expect("asked for the chip");
    assert!(images.failed(r.id, &FailKind::CapReached, Instant::now()));
    images.look(&ws(), &other);
    images.ask(&mut requests, Instant::now());
    let r = requests.take().pop().expect("asked for the slot");
    assert_eq!(r.command, Command::Image { source: other, max: BYTES_MAX, list: false });
}

#[test]
fn the_bytes_of_the_last_photos_fetched_are_kept_and_forgotten_with_them() {
    let (mut images, mut requests) = (on(), Requests::default());
    let photo = |n: usize| Source::Avatar(format!("https://{}/{n}.png", slakio_core::images::AVATAR_HOSTS[0]));
    for n in 0..=FETCHED_MAX {
        let job = fetch(&mut images, &mut requests, &photo(n));
        images.decoded(key(&job), Ok(ready(&job, 5)));
    }
    assert_eq!(images.fetched.len(), FETCHED_MAX, "at most so many");
    assert!(images.fetched.iter().all(|f| f.0 != photo(0)), "the oldest went first");
    // The first one's chip: fetched again, its bytes gone.
    images.look_as(&ws(), &photo(0), CHIP_PHOTO);
    images.ask(&mut requests, Instant::now());
    assert_eq!(requests.take().len(), 1);
    // A photo no one's any more, photos off, someone else signed in: its bytes go too.
    images.forget_photo(photo(1).address());
    assert!(images.fetched.iter().all(|f| f.0 != photo(1)));
    images.forget_photos();
    assert!(images.fetched.is_empty());
    let job = fetch(&mut images, &mut requests, &photo(70));
    images.decoded(key(&job), Ok(ready(&job, 5)));
    images.forget_kept();
    assert!(images.fetched.is_empty());
    // A file's preview or an emoji fills one place only: its bytes are not kept.
    let job = fetch(&mut images, &mut requests, &thumb(1));
    images.decoded(key(&job), Ok(ready(&job, 5)));
    assert!(images.fetched.is_empty());
}

#[test]
fn the_photos_bytes_kept_for_their_other_place_stay_within_a_few_mebibytes() {
    let (mut images, mut requests) = (on(), Requests::default());
    let photo = |n: usize| Source::Avatar(format!("https://{}/{n}.png", slakio_core::images::AVATAR_HOSTS[0]));
    let mib = 1024 * 1024;
    let mut answer = |images: &mut Images, n: usize, len: usize| {
        images.look(&ws(), &photo(n));
        images.ask(&mut requests, Instant::now());
        let r = requests.take().pop().expect("asked");
        let job = images.answered(r.id, vec![0; len]).expect("a job");
        images.decoded(key(&job), Ok(ready(&job, 5)));
    };
    for n in 0..=FETCHED_BYTES_MAX / mib {
        answer(&mut images, n, mib);
    }
    assert_eq!(images.fetched.iter().map(|f| f.1.len()).sum::<usize>(), FETCHED_BYTES_MAX, "the oldest went");
    assert!(images.fetched.iter().all(|f| f.0 != photo(0)));
    // One larger than the cache on disk keeps is not kept here either.
    answer(&mut images, 100, slakio_core::picture_cache::FILE_MAX as usize + 1);
    assert!(images.fetched.iter().all(|f| f.0 != photo(100)));
    assert_eq!(images.fetched.len(), FETCHED_BYTES_MAX / mib);
}

#[test]
fn a_photo_that_failed_for_one_place_is_not_asked_again_for_the_other_until_its_wait_is_over() {
    let photo = Source::Avatar(format!("https://{}/x.png", slakio_core::images::AVATAR_HOSTS[0]));
    for kind in [FailKind::Api { code: "file_not_available".into() }, FailKind::TooLarge] {
        let (mut images, mut requests, now) = (on(), Requests::default(), Instant::now());
        images.look_as(&ws(), &photo, CHIP_PHOTO);
        images.ask(&mut requests, now);
        let r = requests.take().pop().expect("asked for the chip");
        // The slot waits for it, then takes its failure as its own.
        images.look(&ws(), &photo);
        images.ask(&mut requests, now);
        assert!(images.failed(r.id, &kind, now));
        for _ in 0..3 {
            images.look_as(&ws(), &photo, CHIP_PHOTO);
            assert!(matches!(images.look(&ws(), &photo), Look::Failed(_)), "{kind:?}");
            images.ask(&mut requests, now);
            assert!(requests.take().is_empty(), "not asked again: {kind:?}");
        }
        // Its wait over, it is asked once for both.
        images.look_as(&ws(), &photo, CHIP_PHOTO);
        images.look(&ws(), &photo);
        images.ask(&mut requests, now + RETRY_AFTER);
        let again = requests.take().len();
        assert_eq!(again, 0, "{kind:?}: it cannot be shown in either");
    }
}

fn photo(n: usize) -> Source {
    Source::Avatar(format!("https://{}/2026-01-05/T1-P{n}_72.png", slakio_core::images::AVATAR_HOSTS[0]))
}

fn emoji(n: usize) -> Source {
    Source::Emoji(format!("https://{}/T1/e{n}/0.png", slakio_core::images::EMOJI_HOSTS[0]))
}

#[test]
fn a_screen_of_photos_and_emoji_asks_twelve_at_once() {
    let (mut images, mut requests) = (on(), Requests::default());
    for n in 0..15 {
        images.look(&ws(), &photo(n));
        images.look(&ws(), &emoji(n));
    }
    images.ask(&mut requests, Instant::now());
    assert_eq!(requests.take().len(), CDN_IN_FLIGHT_MAX);
    assert_eq!(CDN_IN_FLIGHT_MAX, 12);
}

#[test]
fn previews_keep_to_four_while_photos_take_twelve() {
    let (mut images, mut requests) = (on(), Requests::default());
    for n in 0..6 {
        images.look(&ws(), &thumb(n));
    }
    for n in 0..20 {
        images.look(&ws(), &photo(n));
    }
    images.ask(&mut requests, Instant::now());
    let asked = requests.take();
    let previews =
        asked.iter().filter(|r| matches!(&r.command, Command::Image { source: Source::Thumb(_), .. })).count();
    assert_eq!((previews, asked.len() - previews), (IN_FLIGHT_MAX, CDN_IN_FLIGHT_MAX));
    // A preview ended: one more preview, no more photos.
    for n in 0..6 {
        images.look(&ws(), &thumb(n));
    }
    for n in 0..20 {
        images.look(&ws(), &photo(n));
    }
    let first = asked.iter().find(|r| matches!(&r.command, Command::Image { source: Source::Thumb(_), .. })).unwrap();
    assert!(images.failed(first.id, &FailKind::Api { code: "file_not_available".into() }, Instant::now()));
    images.ask(&mut requests, Instant::now());
    let more = requests.take();
    assert_eq!(more.len(), 1, "{more:?}");
    assert!(matches!(&more[0].command, Command::Image { source: Source::Thumb(_), .. }));
}

/// `source` drawn and asked at `at`, then failed for `kind`: whether it was asked.
fn ask_then_fail(images: &mut Images, requests: &mut Requests, source: &Source, kind: &FailKind, at: Instant) -> bool {
    images.look(&ws(), source);
    images.ask(requests, at);
    let Some(r) = requests.take().pop() else { return false };
    assert!(images.failed(r.id, kind, at));
    true
}

/// `source` drawn at `at`: whether it is asked again then.
fn asked_at(images: &mut Images, requests: &mut Requests, source: &Source, at: Instant) -> bool {
    images.look(&ws(), source);
    images.ask(requests, at);
    !requests.take().is_empty()
}

#[test]
fn a_photo_refused_by_the_budget_is_asked_again_after_two_then_five_then_fifteen_seconds() {
    let (mut images, mut requests) = (on(), Requests::default());
    let mut at = Instant::now();
    assert!(ask_then_fail(&mut images, &mut requests, &photo(0), &FailKind::CapReached, at));
    for wait in [2, 5, 15, 15] {
        let wait = Duration::from_secs(wait);
        assert!(!asked_at(&mut images, &mut requests, &photo(0), at + wait - Duration::from_millis(100)), "{wait:?}");
        at += wait;
        images.look(&ws(), &photo(0));
        images.ask(&mut requests, at);
        let r = requests.take().pop().unwrap_or_else(|| panic!("asked again after {wait:?}"));
        assert!(images.failed(r.id, &FailKind::CapReached, at));
    }
    // It comes: the next failure starts from two seconds again.
    images.look(&ws(), &photo(0));
    at += Duration::from_secs(15);
    images.ask(&mut requests, at);
    let r = requests.take().pop().expect("asked");
    let job = images.answered(r.id, vec![1]).expect("a job");
    images.decoded(key(&job), Ok(ready(&job, 10)));
    assert!(matches!(images.look(&ws(), &photo(0)), Look::Ready { .. }));
    images.forget_photo(photo(0).address());
    assert!(ask_then_fail(&mut images, &mut requests, &photo(0), &FailKind::Network, at));
    assert!(asked_at(&mut images, &mut requests, &photo(0), at + Duration::from_secs(2)));
}

#[test]
fn a_429_waits_what_it_says_when_longer() {
    let (mut images, mut requests, now) = (on(), Requests::default(), Instant::now());
    let said = FailKind::RateLimited { retry_after: Some(Duration::from_secs(40)) };
    assert!(ask_then_fail(&mut images, &mut requests, &emoji(0), &said, now));
    assert!(!asked_at(&mut images, &mut requests, &emoji(0), now + Duration::from_secs(39)));
    assert!(asked_at(&mut images, &mut requests, &emoji(0), now + Duration::from_secs(40)));
}

#[test]
fn a_preview_still_waits_a_minute_after_the_budget() {
    let (mut images, mut requests, now) = (on(), Requests::default(), Instant::now());
    assert!(ask_then_fail(&mut images, &mut requests, &thumb(0), &FailKind::CapReached, now));
    assert!(!asked_at(&mut images, &mut requests, &thumb(0), now + RETRY_AFTER - Duration::from_secs(1)));
    assert!(asked_at(&mut images, &mut requests, &thumb(0), now + RETRY_AFTER));
}

#[test]
fn the_loop_wakes_for_a_two_second_retry() {
    let (mut images, mut requests, now) = (on(), Requests::default(), Instant::now());
    assert!(ask_then_fail(&mut images, &mut requests, &photo(0), &FailKind::CapReached, now));
    assert_eq!(images.retry_at(), Some(now + Duration::from_secs(2)));
    assert!(images.woke(now + Duration::from_secs(2)));
}

/// Photo 0 asked as a DM row's chip while the slot waits for it, then the chip failed for
/// `kind`: what the next frame asks.
fn chip_failed_then(kind: &FailKind) -> (Images, Vec<Request>) {
    let (mut images, mut requests, now) = (on(), Requests::default(), Instant::now());
    images.look_as(&ws(), &photo(0), CHIP_PHOTO);
    images.ask(&mut requests, now);
    let r = requests.take().pop().expect("asked for the chip");
    images.look(&ws(), &photo(0));
    images.ask(&mut requests, now);
    assert!(requests.take().is_empty(), "the slot waits for the chip's fetch");
    assert!(images.failed(r.id, kind, now));
    images.look(&ws(), &photo(0));
    images.ask(&mut requests, now);
    (images, requests.take())
}

#[test]
fn a_chip_rate_limited_leaves_the_slot_photo_to_be_asked() {
    let (_, asked) = chip_failed_then(&FailKind::RateLimited { retry_after: Some(Duration::from_secs(5)) });
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert_eq!(asked[0].command, Command::Image { source: photo(0), max: BYTES_MAX, list: false });
}

#[test]
fn a_chip_that_timed_out_leaves_the_slot_photo_free() {
    for kind in [FailKind::Network, FailKind::Stalled, FailKind::CapReached] {
        let (_, asked) = chip_failed_then(&kind);
        assert_eq!(asked.len(), 1, "{kind:?}: {asked:?}");
    }
}

#[test]
fn a_photo_gone_in_one_shape_is_gone_in_the_other() {
    let (mut images, asked) = chip_failed_then(&FailKind::Api { code: "file_not_available".into() });
    assert!(asked.is_empty());
    assert_eq!(images.look(&ws(), &photo(0)), Look::Failed(Why::NotLoaded));
    assert!(!images.ask(&mut Requests::default(), Instant::now() + RETRY_AFTER * 2));
}

#[test]
fn the_other_shape_is_made_from_the_bytes_in_the_same_wake() {
    let (mut images, mut requests, now) = (on(), Requests::default(), Instant::now());
    images.look_as(&ws(), &photo(0), CHIP_PHOTO);
    images.ask(&mut requests, now);
    let r = requests.take().pop().expect("asked for the chip");
    images.look(&ws(), &photo(0));
    images.ask(&mut requests, now);
    let job = images.answered(r.id, vec![1, 2, 3]).expect("a job");
    images.decoded(key(&job), Ok(ready(&job, 10)));
    images.look(&ws(), &photo(0));
    assert!(images.ask(&mut requests, now), "made from the bytes");
    assert!(requests.take().is_empty(), "nothing asked of the network");
    let made = images.take_lookups();
    assert_eq!(made.len(), 1);
    assert_eq!((made[0].shape, made[0].bytes.as_slice()), (PHOTO, &[1u8, 2, 3][..]));
}

/// After a passing failure of one shape, both shapes wanted again ask once; the other shape is
/// made from those bytes, nothing more asked.
#[test]
fn after_a_passing_failure_both_shapes_ask_once_and_share_the_bytes() {
    let kinds = [
        FailKind::RateLimited { retry_after: Some(Duration::from_secs(5)) },
        FailKind::Network,
        FailKind::Stalled,
        FailKind::CapReached,
    ];
    for kind in kinds {
        let (mut images, mut requests, now) = (on(), Requests::default(), Instant::now());
        images.look_as(&ws(), &photo(0), CHIP_PHOTO);
        images.ask(&mut requests, now);
        let r = requests.take().pop().expect("asked for the chip");
        assert!(images.failed(r.id, &kind, now));
        let later = now + Duration::from_secs(20);
        images.look_as(&ws(), &photo(0), CHIP_PHOTO);
        images.look(&ws(), &photo(0));
        images.ask(&mut requests, later);
        let asked = requests.take();
        assert_eq!(asked.len(), 1, "{kind:?}: one request for both shapes: {asked:?}");
        let job = images.answered(asked[0].id, vec![1, 2, 3]).expect("a job");
        images.decoded(key(&job), Ok(ready(&job, 10)));
        images.look_as(&ws(), &photo(0), CHIP_PHOTO);
        images.look(&ws(), &photo(0));
        assert!(images.ask(&mut requests, later), "{kind:?}: the other shape made from the bytes");
        assert!(requests.take().is_empty(), "{kind:?}: nothing more asked of the network");
        let made = images.take_lookups();
        assert_eq!(made.len(), 1, "{kind:?}");
        assert_eq!(made[0].bytes.as_slice(), &[1u8, 2, 3][..], "{kind:?}");
        assert_ne!(made[0].shape, job.shape, "{kind:?}: the other shape");
    }
}

/// Past [`FAILED_MAX`] photos waiting to be asked again, the one that failed longest ago forgets
/// its tries, not every one: the others keep their longer waits.
#[test]
fn past_the_most_tries_kept_only_the_oldest_is_forgotten() {
    let (mut images, mut requests, now) = (on(), Requests::default(), Instant::now());
    let fail = |images: &mut Images, requests: &mut Requests, n: usize, at: Instant| {
        images.look(&ws(), &photo(n));
        images.ask(requests, at);
        let r = requests.take().pop().expect("asked");
        assert!(images.failed(r.id, &FailKind::CapReached, at));
    };
    for n in 0..FAILED_MAX {
        fail(&mut images, &mut requests, n, now + Duration::from_millis(n as u64));
    }
    assert_eq!(images.tries.len(), FAILED_MAX);
    fail(&mut images, &mut requests, FAILED_MAX, now + Duration::from_secs(5));
    assert_eq!(images.tries.len(), FAILED_MAX, "still at most so many");
    assert!(!images.tries.contains_key(&(photo(0), PHOTO)), "the oldest forgot its tries");
    for n in 1..=FAILED_MAX {
        assert!(images.tries.contains_key(&(photo(n), PHOTO)), "photo {n} keeps its tries");
    }
}

/// Past the picture hosts' run limit a photo or an emoji is never asked again this run (its
/// initials or `:name:` stay), one failure line each, and nothing is asked ahead for an hour.
#[test]
fn past_the_run_limit_a_picture_is_never_asked_again() {
    let (mut images, mut requests, now) = (on(), Requests::default(), Instant::now());
    let emoji = Source::Emoji(format!("https://{}/T1/party/abc.png", slakio_core::images::EMOJI_HOSTS[0]));
    images.look(&ws(), &photo(0));
    images.look_emoji(&ws(), emoji.address());
    images.ask(&mut requests, now);
    let asked = requests.take();
    assert_eq!(asked.len(), 2);
    for r in &asked {
        assert!(images.failed(r.id, &FailKind::RunLimit, now));
    }
    for later in [now + Duration::from_secs(16), now + Duration::from_secs(3600 * 5)] {
        images.look(&ws(), &photo(0));
        images.look_as(&ws(), &photo(0), CHIP_PHOTO);
        images.look_emoji(&ws(), emoji.address());
        images.ask(&mut requests, later);
        assert!(requests.take().is_empty(), "never asked again");
    }
    assert_eq!(images.look(&ws(), &photo(0)), Look::Failed(Why::NotLoaded));
    assert_eq!(images.retry_at(), None, "nothing to wake for");
    assert!(
        images.ahead.paused_until.is_some_and(|t| t >= now + Duration::from_secs(3600)),
        "nothing ahead for an hour"
    );
}

/// A busy screen as the room is sized for ([`ENTRIES_MAX`]): 80 distinct emoji, 20 profile
/// photos, 4 previews and 30 of the list's DM photos, each of a size as sent: every one is held
/// and none parked, with an entry to spare for a tip's emoji. Scrolled to 80 other emoji, the
/// terminal never holds more than its room, never removes what is on screen, and only the
/// emoji scrolled away leave it.
#[test]
fn a_screen_of_eighty_emoji_with_photos_and_previews_fits_and_scrolling_evicts_only_what_left() {
    let (mut images, mut requests) = (on(), Requests::default());
    let emoji = |n: usize| Source::Emoji(format!("https://{}/T1/e{n}/0.png", slakio_core::images::EMOJI_HOSTS[0]));
    let photo = |n: usize| Source::Avatar(format!("https://{}/p{n}.png", slakio_core::images::AVATAR_HOSTS[0]));
    let size = |s: &Source, chip: bool| match s {
        Source::Emoji(_) => 1_500,
        Source::Avatar(_) if chip => 2_000,
        Source::Avatar(_) => 5_000,
        Source::Thumb(_) => 300_000,
    };
    let draw = |images: &mut Images, requests: &mut Requests, first: usize| {
        let mut made = 0;
        for round in 0..40 {
            for n in first..first + 80 {
                images.look_emoji(&ws(), emoji(n).address());
            }
            for n in 0..20 {
                images.look_as(&ws(), &photo(n), PHOTO);
            }
            for n in 0..4 {
                images.look(&ws(), &thumb(n));
            }
            for n in 100..130 {
                images.look_as(&ws(), &photo(n), CHIP_PHOTO);
            }
            images.ask(requests, Instant::now());
            let asked = requests.take();
            if asked.is_empty() {
                break;
            }
            for r in asked {
                let job = images.answered(r.id, vec![1]).expect("a job");
                let png = size(&job.source, job.shape == CHIP_PHOTO);
                images.decoded(key(&job), Ok(ready(&job, png)));
                made += 1;
            }
            assert!(images.held().0 <= ENTRIES_MAX, "round {round}: {:?}", images.held());
            let sent = images.take_graphics();
            assert!(!sent.contains("a=d") || first > 0, "round {round}: a picture on screen left the terminal");
        }
        made
    };
    let is_held =
        |images: &Images, s: Source, shape: Shape| matches!(images.entries.get(&(s, shape)), Some(Entry::Ready { .. }));
    assert_eq!(draw(&mut images, &mut requests, 0), 134, "each asked and made ready once");
    let (held, bytes) = images.held();
    assert_eq!(held, 134, "all held, none parked");
    assert!(held < ENTRIES_MAX && bytes < BYTES_CAP / 10, "{held} pictures, {bytes} bytes: room for a tip's emoji");
    assert!((0..80).all(|n| is_held(&images, emoji(n), Shape::Emoji)));
    // Scrolled: 80 other emoji with the same photos and previews.
    assert_eq!(draw(&mut images, &mut requests, 1000), 80, "only the new emoji asked");
    assert!(images.held().0 <= ENTRIES_MAX);
    assert!((1000..1080).all(|n| is_held(&images, emoji(n), Shape::Emoji)), "the new emoji all shown");
    assert!((0..20).all(|n| is_held(&images, photo(n), PHOTO)), "the photos stayed");
    assert!((100..130).all(|n| is_held(&images, photo(n), CHIP_PHOTO)), "the list's photos stayed");
    assert!((0..4).all(|n| is_held(&images, thumb(n), Shape::Preview)), "the previews stayed");
    let gone = (0..80).filter(|n| !is_held(&images, emoji(*n), Shape::Emoji)).count();
    assert_eq!(gone, 134 + 80 - ENTRIES_MAX, "only emoji scrolled away left, as few as the room needs");
}

/// An emoji refused for a while (the picture hosts' budget, a busy or offline backend, the
/// network, a host asking to slow down) keeps the box standing in for it until it is asked
/// again, so its row does not change width when the picture comes: only one that cannot be
/// shown (too large, not a picture, past the run limit) is drawn as its `:name:` text.
#[test]
fn an_emoji_refused_for_a_while_keeps_its_box_and_only_a_final_failure_is_text() {
    let (mut images, mut requests, now) = (on(), Requests::default(), Instant::now());
    let kinds = [
        (FailKind::CapReached, Look::Pending),
        (FailKind::Busy, Look::Pending),
        (FailKind::Offline, Look::Pending),
        (FailKind::Network, Look::Pending),
        (FailKind::Stalled, Look::Pending),
        (FailKind::RateLimited { retry_after: None }, Look::Pending),
        (FailKind::RunLimit, Look::Failed(Why::NotLoaded)),
        (FailKind::TooLarge, Look::Failed(Why::TooLarge)),
        (FailKind::Api { code: "not_an_image".into() }, Look::Failed(Why::Unreadable)),
    ];
    for n in 0..kinds.len() {
        assert_eq!(images.look_emoji_in_share(&ws(), emoji(n).address()), Some(Look::Pending));
    }
    images.ask(&mut requests, now);
    let asked = requests.take();
    assert_eq!(asked.len(), kinds.len());
    for r in &asked {
        let Command::Image { source, .. } = &r.command else { panic!("a picture: {r:?}") };
        let n = (0..kinds.len()).find(|n| emoji(*n) == *source).expect("one of these");
        assert!(images.failed(r.id, &kinds[n].0, now));
    }
    for (n, (kind, look)) in kinds.iter().enumerate() {
        assert_eq!(images.look_emoji_in_share(&ws(), emoji(n).address()), Some(*look), "{kind:?}");
    }
}

/// An emoji whose fetch keeps failing does not stay an empty box: from its third failure in a
/// row it is its `:name:` text, and stays text while it is asked again; one a host told to wait
/// over a minute is text at once. When its picture comes, it is drawn.
#[test]
fn an_emoji_that_keeps_failing_is_text_until_its_picture_comes() {
    let (mut images, mut requests, now) = (on(), Requests::default(), Instant::now());
    let text = Some(Look::Failed(Why::NotLoaded));
    let look = |images: &Images, n: usize| images.look_emoji_in_share(&ws(), emoji(n).address());
    let asked = |images: &mut Images, requests: &mut Requests, n: usize, at: Instant| {
        look(images, n);
        images.ask(requests, at);
        let r = requests.take().pop().expect("asked again");
        let Command::Image { source, .. } = &r.command else { panic!("a picture: {r:?}") };
        assert_eq!(*source, emoji(n));
        r
    };
    // The network fails three times in a row, each retry asked.
    let mut at = now;
    for (n, wait) in backoff::CDN_BACKOFF.iter().enumerate() {
        let r = asked(&mut images, &mut requests, 0, at);
        assert!(images.failed(r.id, &FailKind::Network, at));
        let want = if n + 1 < backoff::CDN_BACKOFF.len() { Some(Look::Pending) } else { text };
        assert_eq!(look(&images, 0), want, "failure {}", n + 1);
        at += *wait;
    }
    // Its fourth ask in flight, then decoding: still text.
    let r = asked(&mut images, &mut requests, 0, at);
    assert_eq!(look(&images, 0), text, "asked again");
    let job = images.answered(r.id, vec![1, 2, 3]).expect("a job");
    assert_eq!(look(&images, 0), text, "decoding");
    images.decoded(key(&job), Ok(ready(&job, 10)));
    assert!(matches!(look(&images, 0), Some(Look::Ready { .. })), "the picture came");
    // A host says to wait ten minutes: text at once, the picture when it comes.
    let said = FailKind::RateLimited { retry_after: Some(Duration::from_secs(600)) };
    let r = asked(&mut images, &mut requests, 1, now);
    assert!(images.failed(r.id, &said, now));
    assert_eq!(look(&images, 1), text, "told to wait long");
    let r = asked(&mut images, &mut requests, 1, now + Duration::from_secs(600));
    assert_eq!(look(&images, 1), text, "asked again after the long wait");
    let job = images.answered(r.id, vec![1, 2, 3]).expect("a job");
    images.decoded(key(&job), Ok(ready(&job, 10)));
    assert!(matches!(look(&images, 1), Some(Look::Ready { .. })), "the picture came");
}
