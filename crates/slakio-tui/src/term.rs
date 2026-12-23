//! Terminal setup and restore for the binary: raw mode, then the modes of
//! [`slakio_tui::terminal::TermState`] (alternate screen, mouse, bracketed paste, the kitty
//! keyboard flags). One process-wide state is undone exactly once, by [`Guard`] (a normal exit,
//! an error, a failed setup) or by the panic hook, whichever comes first.

use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use ratatui::crossterm::terminal::{disable_raw_mode, enable_raw_mode, supports_keyboard_enhancement};
use slakio_tui::terminal::{self, TermState};
use slakio_tui::theme::Background;
use slakio_tui::wide::Roomy;
use std::io::{self, IsTerminal, Stdout};
use std::time::Duration;

/// The terminal frames are drawn on.
pub(crate) type Screen = Terminal<Roomy<CrosstermBackend<Stdout>>>;

static STATE: TermState = TermState::new();

fn raw_off() {
    let _ = disable_raw_mode();
}

/// The panic hook's part: the terminal restored, unless the panic is being caught on its thread
/// ([`terminal::catching`]); `true` when the panic is to be reported.
pub(crate) fn on_panic() -> bool {
    terminal::on_panic(&STATE, terminal::caught(), &mut io::stdout(), raw_off)
}

/// Pictures may be sent to the terminal from now on: the restore removes them.
pub(crate) fn pictures_on(highest: u32) {
    STATE.pictures_on();
    STATE.pictures_sent(highest);
}

/// Restores the terminal when dropped. Made before the terminal is set up, so a setup that
/// fails part way is undone as well.
pub(crate) type Guard = terminal::Guard<'static, Stdout, fn() -> Stdout>;

pub(crate) fn guard() -> Guard {
    terminal::Guard::new(&STATE, io::stdout, raw_off)
}

/// The longest the background query waits for an answer. A terminal that does not know the
/// query answers the device attributes query sent after it at once, so this only bounds one
/// that answers nothing (or a slow link); the first frame waits for it.
const BACKGROUND_WAIT: Duration = Duration::from_millis(100);

/// Whether the terminal's background is light or dark (OSC 11), asked once before the event
/// stream starts reading stdin. Not asked when stdout is not a terminal; no answer is
/// [`Background::Unknown`].
pub(crate) fn background() -> Background {
    if !io::stdout().is_terminal() {
        return Background::Unknown;
    }
    let mut options = terminal_colorsaurus::QueryOptions::default();
    options.timeout = BACKGROUND_WAIT;
    match terminal_colorsaurus::theme_mode(options) {
        Ok(terminal_colorsaurus::ThemeMode::Light) => Background::Light,
        Ok(terminal_colorsaurus::ThemeMode::Dark) => Background::Dark,
        Err(_) => Background::Unknown,
    }
}

/// Raw mode, alternate screen, mouse, bracketed paste, and — when the terminal answers the
/// kitty keyboard protocol query — `DISAMBIGUATE_ESCAPE_CODES`. The query must run before the
/// event stream starts reading stdin.
/// `true` with the kitty protocol on (`Ctrl+I` is then told apart from `Tab`).
pub(crate) fn setup_terminal() -> io::Result<(Screen, bool)> {
    enable_raw_mode()?;
    STATE.raw_on();
    let enhanced = supports_keyboard_enhancement().unwrap_or(false);
    STATE.enter(&mut io::stdout(), enhanced)?;
    Ok((Terminal::new(Roomy(CrosstermBackend::new(io::stdout())))?, enhanced))
}

/// The signals that end the process (Unix): SIGTERM, SIGHUP (the terminal went away), SIGINT
/// (sent from outside: in raw mode Ctrl+C is a key) and SIGQUIT. Once caught they no longer
/// kill the process on the spot, so the terminal is restored first.
pub(crate) struct Signals {
    #[cfg(unix)]
    all: Vec<tokio::signal::unix::Signal>,
}

impl Signals {
    pub(crate) fn new() -> io::Result<Self> {
        #[cfg(unix)]
        {
            use tokio::signal::unix::{SignalKind, signal};
            let kinds = [SignalKind::terminate(), SignalKind::hangup(), SignalKind::interrupt(), SignalKind::quit()];
            Ok(Self { all: kinds.into_iter().map(signal).collect::<io::Result<Vec<_>>>()? })
        }
        #[cfg(not(unix))]
        Ok(Self {})
    }

    /// The next of them.
    pub(crate) async fn recv(&mut self) {
        #[cfg(unix)]
        {
            let each = self.all.iter_mut().map(|s| Box::pin(s.recv()));
            futures::future::select_all(each).await;
        }
        #[cfg(not(unix))]
        std::future::pending::<()>().await
    }
}
