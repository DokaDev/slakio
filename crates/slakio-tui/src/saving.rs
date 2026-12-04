//! Where the binary's loop saves what the app asks it to: the config file, the tabs and panes
//! for the next run, the emoji used most, the first send accepted by each account, and the
//! error log for a save that fails.

use slakio_core::config;
use slakio_core::fault::ErrorLog;
use slakio_core::i18n::{Label, Msg};
use slakio_tui::app::App;
use slakio_tui::layout_file::LayoutFile;
use std::time::Instant;

pub(crate) struct Saved {
    pub config: Option<std::path::PathBuf>,
    pub errors: Option<std::path::PathBuf>,
    /// The tabs and panes, kept for the next run.
    pub layout: LayoutFile,
    /// The "Frequently used" emoji of each workspace.
    pub emoji: crate::emoji_files::Files,
    /// Whether the first send of each account in each workspace was accepted.
    pub first_send: crate::first_send_files::Files,
}

impl Saved {
    /// Keep the layout as it is now (`end`: the run ends, so whatever waits is written).
    pub fn keep_layout(&mut self, app: &App, end: bool) {
        // Looked at only when the layout may have changed (not on every wake of the loop).
        let result = self.layout.keep(app.layout_stamp(), || app.layout_to_save(), Instant::now(), end);
        if let Err(fault) = result {
            ErrorLog::new(self.errors.clone()).record("layout", &fault);
        }
    }
}

impl Saved {
    /// Read the emoji-use files the app now needs and write the lists that changed.
    pub fn keep_emoji_use(&mut self, app: &mut App) {
        let now = app.now_ts().secs();
        if let Err(e) = self.emoji.keep(&mut app.emoji_use, now) {
            ErrorLog::new(self.errors.clone()).record("emoji-use", &slakio_core::fault::Fault::io(&e));
        }
    }

    /// Read the first-send flags the app now wants and write those accepted since.
    pub fn keep_first_send(&mut self, app: &mut App) {
        if let Err(e) = self.first_send.keep(&mut app.first_send) {
            ErrorLog::new(self.errors.clone()).record("first-send", &slakio_core::fault::Fault::io(&e));
        }
    }

    /// Open `url` in the browser; a failure is said and goes to the error log.
    pub fn open(&self, url: &str, app: &mut App) {
        if let Err(e) = slakio_tui::opener::open(url) {
            ErrorLog::new(self.errors.clone()).record("open", &slakio_core::fault::Fault::io(&e));
            app.warn(Msg::Label(Label::OpenFailed), Instant::now());
        }
    }
}

impl Saved {
    /// What goes outside slakio: a link opened, a file marked as downloaded or opened.
    pub fn outside(&self, effect: slakio_tui::app::Effect, app: &mut App) {
        use slakio_tui::app::Effect;
        match effect {
            Effect::OpenLink(url) => self.open(&url, app),
            Effect::OpenFile(path) => self.open_file(&path, app),
            _ => {}
        }
    }

    /// Open the downloaded file `path` (the user said yes); a failure is said and logged.
    pub fn open_file(&self, path: &std::path::Path, app: &mut App) {
        if let Err(e) = slakio_tui::opener::open_file(path) {
            ErrorLog::new(self.errors.clone()).record("open file", &slakio_core::fault::Fault::io(&e));
            app.warn(Msg::Label(Label::FileOpenFailed), Instant::now());
        }
    }
}

impl Saved {
    /// Save setting `key` as `value` in the config file; `true` when that failed (the app says so).
    pub fn save(&self, key: &str, value: &str, app: &mut App) -> bool {
        let result = match &self.config {
            Some(path) => config::set(path, key, value),
            None => Err(slakio_core::fault::Fault::other("no config directory")),
        };
        let Err(fault) = result else { return false };
        ErrorLog::new(self.errors.clone()).record("config", &fault);
        app.warn(Msg::Label(Label::ConfigSaveFailed), Instant::now());
        true
    }
}
