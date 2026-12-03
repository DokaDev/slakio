//! The binary's event loop: draw when something changed, then sleep until the next input event,
//! signal, backend event or deadline of the app.

use crate::saving::Saved;
use crate::{Wiring, effects, inapp, pictures, stats, term};
use futures::StreamExt;
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use ratatui::crossterm::event::{Event, EventStream};
use slakio_core::backend::BackendHandle;
use slakio_core::i18n::Label;
use slakio_tui::app::App;
use slakio_tui::exchange;
use slakio_tui::terminal::{Cursor, cursor_shape};
use slakio_tui::ui;
use std::io::{self, Stdout};
use std::task::Poll;
use std::time::Instant;

/// Draw a frame: the cursor's shape and what the terminal is sent first (pictures). `true` when
/// it asked for pictures it would have shown.
fn frame(
    terminal: &mut Terminal<CrosstermBackend<Stdout>>,
    app: &mut App,
    cursor: &mut Cursor,
    stats: &mut Option<stats::Stats>,
    panic_after_frame: bool,
) -> io::Result<bool> {
    cursor.apply(&mut io::stdout(), cursor_shape(app))?;
    pictures::write(app)?;
    terminal.draw(|f| ui::draw(f, app, Instant::now()))?;
    if let Some(s) = stats.as_mut() {
        s.drawn();
    }
    if panic_after_frame {
        panic!("SLAKIO_DEBUG_PANIC: a panic after the first frame");
    }
    Ok(app.ask_images(Instant::now()))
}

/// The burst `first` begins: every event already waiting when it arrived, and the error that
/// ended the burst, if any. The stream is polled once per event with this task's own waker, so
/// the wake-up it arms when nothing is left is this loop's. Never `now_or_never`: the stream arms
/// its wake-up once per wait, with the waker of the poll that found nothing, and a no-op one
/// would leave the next key unread until something else woke the loop. Never `event::poll`,
/// which cannot be mixed with the stream.
async fn drain(first: Event, events: &mut EventStream) -> (Vec<Event>, Option<io::Error>) {
    let mut burst = vec![first];
    loop {
        match std::future::poll_fn(|cx| Poll::Ready(events.poll_next_unpin(cx))).await {
            Poll::Ready(Some(Ok(ev))) => burst.push(ev),
            Poll::Ready(Some(Err(e))) => return (burst, Some(e)),
            Poll::Ready(None) | Poll::Pending => return (burst, None),
        }
    }
}

/// The burst `first` begins, taken by `app` and its first event run (the rest run in the turns
/// after it); `true` when the screen may have changed. The error that ended the burst comes
/// once all of it ran.
async fn take_burst(first: Event, events: &mut EventStream, app: &mut App) -> io::Result<bool> {
    let (burst, err) = drain(first, events).await;
    app.take_events(burst, Instant::now());
    if let Some(e) = err {
        while app.next_event(Instant::now()).is_some() {}
        return Err(e);
    }
    Ok(app.next_event(Instant::now()).unwrap_or(false))
}

/// The event loop: draw when something changed, then sleep until the next input event, signal,
/// backend event or deadline of the app. With nothing to do it never wakes up.
pub(crate) async fn run(
    terminal: &mut Terminal<CrosstermBackend<Stdout>>,
    mut app: App,
    mut backend: Option<BackendHandle>,
    stats: &mut Option<stats::Stats>,
    mut saved: Saved,
    wiring: &mut Wiring,
) -> io::Result<()> {
    let size = terminal.size()?;
    app.resize(size.width, size.height);
    let mut events = EventStream::new();
    let mut signals = term::Signals::new()?;
    let mut cursor = Cursor::default();
    let mut redraw = true;
    let mut decodes = pictures::Pictures::new(saved.errors.clone(), &mut app.images, &wiring.local);
    // A paste being checked with Slack; the desktop app's workspaces being read for `:login`.
    let mut signing_in: inapp::Signing = None;
    let mut scanning: Option<inapp::Scan> = None;
    // Debug builds only: panic after the first frame, for the test that the panic hook
    // restores the terminal (tests/signals.rs).
    let panic_after_frame = cfg!(debug_assertions) && std::env::var_os("SLAKIO_DEBUG_PANIC").is_some_and(|v| v == "1");
    while !app.quit {
        // The backend's turn: deliver what the app asked for, take what is ready.
        if let Some(b) = backend.as_mut() {
            redraw |= exchange::pump(&mut app, b).await;
        }
        let running = effects::Running { signing_in: &mut signing_in, scanning: &mut scanning, decodes: &decodes };
        redraw |= effects::apply(&mut app, &mut saved, wiring, running)?;
        saved.keep_layout(&app, false);
        saved.keep_emoji_use(&mut app);
        saved.keep_first_send(&mut app);
        // The pictures a frame would have shown are asked for at once (the backend's turn
        // comes first again).
        if redraw && frame(terminal, &mut app, &mut cursor, stats, panic_after_frame)? {
            redraw = false;
            continue;
        }
        if let Some(s) = stats.as_mut() {
            s.woke();
        }
        // What is left of a burst runs first, an event a turn, as keys read one by one: the
        // backend has its turn and a frame is drawn between them.
        if let Some(changed) = app.next_event(Instant::now()) {
            redraw = changed;
            continue;
        }
        let deadline = [app.deadline(), saved.layout.deadline()].into_iter().flatten().min();
        let timer = async {
            match deadline {
                Some(at) => tokio::time::sleep_until(tokio::time::Instant::from_std(at)).await,
                None => std::future::pending().await,
            }
        };
        redraw = tokio::select! {
            ev = events.next() => match ev {
                // Every event already waiting is read with it: an Enter inside pasted text is
                // told from one typed alone.
                Some(Ok(first)) => take_burst(first, &mut events, &mut app).await?,
                Some(Err(e)) => return Err(e),
                // The input stream ended: nothing can ever ask to quit, so quit now.
                None => break,
            },
            _ = timer => app.on_tick(Instant::now()),
            ended = decodes.next() => {
                app.images.decoded_all(ended);
                true
            }
            // An answer that came later than its turn: it wakes the loop like a key.
            envelope = exchange::next(backend.as_mut()) => app.on_backend(envelope, Instant::now()),
            done = async { signing_in.as_mut().expect("guarded").await }, if signing_in.is_some() => {
                signing_in = None;
                inapp::signed_in(done.unwrap_or(Err(Label::SigninFailed)), &mut app, &mut backend);
                true
            }
            done = async { (&mut scanning.as_mut().expect("guarded").0).await }, if scanning.is_some() => {
                let team = scanning.take().and_then(|s| s.1);
                inapp::scanned(&mut app, wiring, done, team.as_deref());
                true
            }
            // Asked to end from outside: the loop ends and the terminal is restored on the way
            // out, as on a normal quit.
            _ = signals.recv() => {
                app.quit = true;
                false
            }
        };
    }
    saved.keep_layout(&app, true);
    saved.keep_emoji_use(&mut app);
    saved.keep_first_send(&mut app);
    Ok(())
}
