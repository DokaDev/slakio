//! The application state. `App` is a thin router: each part of the state lives in a sub-state
//! that owns its data and its update ([`cmdline::CommandLine`] with its [`palette`],
//! [`status::Status`],
//! [`shell::Shell`], [`work::Work`] with its [`pane::Pane`] views, [`timelines`] and [`drafts`],
//! [`model::Model`], the keyboard [`help::Help`] and a [`dialog::Dialog`]); `App` turns input
//! into [`Action`]s through the key map and routes each action to its owner.
//!
//! State does no I/O. Requests to the backend are queued ([`App::take_commands`]) and its
//! answers handed in ([`App::on_backend`]); what only the binary can do (put text on the
//! clipboard, save a setting) is queued as an [`Effect`] ([`App::take_effects`]). The binary's
//! loop delivers both and also reads [`App::quit`] and [`App::deadline`]. Without a backend
//! (`slakio` not signed in yet) the work area says how to sign in ([`signin`]).
//!
//! Where the focus lands, and what `Esc` does, one step at a time:
//!
//! | from | `Esc` | `Ctrl+W` |
//! |---|---|---|
//! | VISUAL | Normal, the selection stays | |
//! | a selected message | no selection (back to the newest) | |
//! | the thread panel | the main pane | closes it; the main pane selects its message |
//! | the main pane | the list, on its conversation | closes it, and its tab with its last pane: the tab shown next, else the list, on its conversation |
//! | the view switcher | the list | |
//! | the list | nothing | |
//!
//! The view switcher (the list panel's first rows) is reached from anywhere outside text with
//! `Ctrl+R` or `Space r` ([`nav`]), is a stop of the `Tab` round, and runs on into the list. Tabs ([`tabs`]) keep their own panes; the mouse is
//! [`mouse`]'s.

pub mod activity;
mod answers;
pub mod cmdline;
pub mod composer;
pub mod dialog;
pub(crate) mod drafts;
mod effects;
pub mod emoji_pick;
pub mod files;
mod focus;
pub mod help;
mod hover;
pub mod jump;
mod layout;
pub mod links;
pub mod model;
mod mouse;
mod nav;
mod overlay;
pub mod palette;
pub mod pane;
pub mod picker;
pub mod query;
mod reacting;
pub(crate) mod requests;
mod restore;
pub mod search;
pub mod settings;
pub mod shell;
pub mod signin;
mod sorting;
mod splits;
pub mod status;
mod tabs;
mod themes;
mod tick;
pub(crate) mod timelines;
pub mod tips;
pub mod todos;
mod typing;
pub(crate) mod work;

use crate::action::{Action, AppAction, PaneAction};
use crate::input::hangul;
use crate::keymap::{Ctx, KeyChord, KeyState, Keymap, Resolved};
use crate::screen;
use crate::theme::{Look, Theme};
pub(crate) use answers::failure as failure_label;
use dialog::{Dialog, Question};
pub use effects::Effect;
use help::Help;
use model::Model;
pub(crate) use overlay::Layer;
pub use query::{Focus, Overlay, PaneHandle, PaneKind, PaneRef};
use ratatui::crossterm::event::{Event, KeyCode, KeyEventKind};
use ratatui::layout::Rect;
use shell::Shell;
use slakio_core::backend::Capabilities;
use slakio_core::i18n::{I18n, Label, Lang, Msg};
use slakio_core::layout::{Dir, Toward};
use status::{Level, Status};
use std::time::{Duration, Instant};
pub use tabs::Unread;
use work::Work;

/// How long an unfinished key sequence waits before the which-key popup lists what may follow
/// (typed quickly, the popup never shows).
pub const WHICH_KEY_DELAY: Duration = Duration::from_millis(300);
/// Two clicks on the same row within this time are a double click.
pub const DOUBLE_CLICK: Duration = Duration::from_millis(400);
/// Rows the mouse wheel scrolls the list by.
const WHEEL_ROWS: isize = 3;

/// The input mode, shown by the badge at the left of the status line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Normal,
    /// Writing in a composer.
    Insert,
    /// Selecting a range of messages.
    Visual,
    Command,
}

/// Display settings from the config file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    /// Nerd Font icons instead of letters.
    pub icons: bool,
    /// People are pictured by an initials chip (`avatars = "initials"`, the default).
    pub avatars: bool,
    /// People are pictured by their profile photo where pictures are drawn (`avatars =
    /// "image"`; initials elsewhere and until it comes).
    pub photos: bool,
    /// Messages in compact columns instead of the comfortable layout (`density`).
    pub compact: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { icons: false, avatars: true, photos: false, compact: false }
    }
}

/// The unfinished key sequence's popup: when it shows, and whether it does yet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Guide {
    at: Option<Instant>,
    shown: bool,
}

pub struct App {
    pub keymap: Keymap,
    /// Keys of an unfinished sequence (`Space w …`).
    pub keys: KeyState,
    guide: Guide,
    pub i18n: I18n,
    pub theme: Theme,
    /// The `theme` setting as written (`auto`, a family or a theme), and what decides how it is
    /// drawn here; `:theme` changes the one and keeps the other.
    pub theme_setting: String,
    pub look: Look,
    /// The config file's settings, where theme files are read from, and the settings screen.
    pub prefs: settings::Prefs,
    pub settings: Settings,
    pub cmdline: cmdline::CommandLine,
    pub status: Status,
    pub(crate) shell: Shell,
    /// The region with the keyboard ([`focus`]); in the work area, its active pane has it.
    region: shell::Region,
    pub(crate) work: Work,
    pub model: Model,
    /// The keyboard help, while open.
    pub(crate) help: Option<Help>,
    /// A question, while asked; the link it asks about, if it does.
    pub(crate) dialog: Option<Dialog>,
    opening: Option<links::Opening>,
    /// Slack links opened here, or offered for the browser.
    jumps: jump::Jumps,
    /// The links of a message being picked (`o`), while they are.
    picker: Option<picker::Picker>,
    /// The files of a message being picked (`f`), while they are.
    file_picker: Option<files::FilePicker>,
    /// Where files are downloaded to, and the downloads on their way.
    pub downloads: files::Downloads,
    /// The pictures shown, asked for and held by the terminal.
    pub images: crate::images::Images,
    /// The search popup: open or not, its words and results.
    pub(crate) search: search::Search,
    /// What was asked of each workspace's Activity.
    pub(crate) activity: activity::Activity,
    /// What the backend can do; `None` without one.
    pub backend: Option<Capabilities>,
    sign_in: signin::Offer,
    /// The last boot request of each workspace (older answers are dropped), and why it failed.
    boots: Vec<answers::Boot>,
    effects: Vec<Effect>,
    /// Where the mouse is, and the last click ([`hover`]).
    pointer: hover::Pointer,
    /// The user's reactions not settled yet, and the last one to undo ([`reacting`]).
    reacting: reacting::Reacting,
    /// The emoji the user reacts with most, per workspace (the binary keeps their files).
    pub emoji_use: crate::emoji_use::EmojiUse,
    /// What the pointer rests on, for its tip ([`tips`]).
    pub(crate) tips: tips::Tips,
    /// The tab being dragged along the tab bar (its index now).
    tab_drag: Option<usize>,
    /// The seam between panes being dragged ([`splits`]).
    seam_drag: Option<splits::SeamDrag>,
    /// The tabs of the last run, until the workspaces they show have answered ([`restore`]).
    restoring: Option<slakio_core::layout::saved::Saved>,
    /// The workspace switcher's cursor, while it is open.
    pub(crate) switcher: Option<usize>,
    /// The time zone times and days are shown in.
    pub zone: crate::time::Zone,
    /// The clock "today" is read from when it is asked (`:jump today`); without one, the time
    /// the backend took its snapshot (the demo's invented day, the tests').
    pub clock: Option<fn() -> slakio_core::model::Ts>,
    /// The terminal's size, for the mouse and scrolling.
    pub size: Rect,
    /// Set once the user asked to quit; the binary's loop ends.
    pub quit: bool,
}

impl App {
    pub fn new(lang: Lang, theme: Theme) -> Self {
        Self {
            keymap: Keymap::default(),
            keys: KeyState::default(),
            guide: Guide::default(),
            i18n: I18n::new(lang),
            theme,
            theme_setting: "auto".to_string(),
            look: Look::default(),
            prefs: settings::Prefs::default(),
            settings: Settings::default(),
            cmdline: cmdline::CommandLine::default(),
            status: Status::default(),
            shell: Shell::default(),
            region: shell::Region::List,
            work: Work::default(),
            model: Model::default(),
            help: None,
            dialog: None,
            opening: None,
            jumps: jump::Jumps::default(),
            picker: None,
            file_picker: None,
            downloads: files::Downloads::default(),
            images: crate::images::Images::default(),
            search: search::Search::default(),
            activity: activity::Activity::default(),
            backend: None,
            sign_in: signin::Offer::default(),
            boots: Vec::new(),
            effects: Vec::new(),
            pointer: hover::Pointer::default(),
            reacting: reacting::Reacting::default(),
            emoji_use: crate::emoji_use::EmojiUse::default(),
            tips: tips::Tips::default(),
            tab_drag: None,
            seam_drag: None,
            restoring: None,
            switcher: None,
            zone: crate::time::Zone::utc(),
            clock: None,
            size: Rect::default(),
            quit: false,
        }
    }

    /// Ask once whether the terminal shows Nerd Font icons; the view switcher previews the answer that
    /// has the focus, and the answer is saved ([`Effect::Save`]).
    pub fn ask_icons(&mut self) {
        self.dialog = Some(Dialog::new(Question::Icons));
        self.settings.icons = false;
    }

    /// The effects queued since the last call.
    pub fn take_effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.effects)
    }

    /// The terminal's new size. Where the pointer was says nothing of what is there now: nothing
    /// is hovered until the next motion.
    pub fn resize(&mut self, width: u16, height: u16) {
        self.size = Rect::new(0, 0, width, height);
        self.pointer.at = None;
        self.tips.hush();
        self.shell.scroll(self.list_height());
    }

    pub fn mode(&self) -> Mode {
        match self.key_context() {
            Ctx::CommandLine | Ctx::Search | Ctx::EmojiPick => Mode::Command,
            Ctx::ComposerInsert => Mode::Insert,
            Ctx::PaneVisual => Mode::Visual,
            _ => Mode::Normal,
        }
    }

    /// Rows the list panel shows (or would show, while it is hidden). Activity keeps its last
    /// row for what the end of the list says (a page on its way, one that failed).
    pub(crate) fn list_height(&self) -> usize {
        let a = self.areas();
        let panel = a.list.unwrap_or(a.work);
        let h = usize::from(screen::list_parts(panel, self.nav_rows()).rows.height);
        let foot = usize::from(self.shell.view == shell::View::Activity && h > 2);
        (h - foot).max(1)
    }

    /// Rows of messages the focused pane shows.
    fn pane_height(&self) -> usize {
        let frame = self.frame();
        self.work.active().and_then(|id| frame.pane(id)).map_or(1, |p| usize::from(p.parts.messages.height)).max(1)
    }

    /// The time it is now ([`App::clock`]).
    pub fn now_ts(&self) -> slakio_core::model::Ts {
        self.clock.map_or_else(|| self.model.taken(), |c| c())
    }

    /// The day it is now in the zone shown (days since 1970-01-01).
    pub fn today(&self) -> i64 {
        crate::time::day(self.now_ts(), &self.zone)
    }

    /// The which-key popup shows at `now`.
    pub fn which_key_visible(&self, now: Instant) -> bool {
        !self.keys.pending().is_empty() && self.guide.at.is_some_and(|at| now >= at)
    }

    /// Show a warning in the status line.
    pub fn warn(&mut self, msg: impl Into<Msg>, now: Instant) {
        self.status.show(msg, Level::Warning, now);
    }

    fn info(&mut self, msg: impl Into<Msg>, now: Instant) {
        self.status.show(msg, Level::Info, now);
    }

    /// Handle a terminal event at `now`. `true` when the screen may have changed.
    pub fn handle_event(&mut self, ev: Event, now: Instant) -> bool {
        let input = matches!(ev, Event::Key(_) | Event::Paste(_) | Event::Mouse(_));
        let mouse = matches!(ev, Event::Mouse(_));
        let changed = self.handle(ev, now);
        if input {
            self.input_seen(mouse, now);
        }
        self.forget_unseen_reactions();
        self.watch_activity(now, true);
        self.forget_zoomed(now);
        self.landed(now);
        self.forget_asked(false);
        changed
    }

    /// Whatever showed every pane again (or another tab), "Zoomed" is no longer true.
    fn forget_zoomed(&mut self, now: Instant) {
        if !self.work.zoomed() {
            self.status.forget(now, |m| matches!(m, Msg::StatusZoomed { .. }));
        }
    }

    fn handle(&mut self, ev: Event, now: Instant) -> bool {
        match ev {
            // Release and repeat events come only with kitty flags this app never asks for; a press counts.
            Event::Key(k) if k.kind == KeyEventKind::Press => {
                self.tips.hush();
                let key = KeyChord::from_event(&k);
                // Outside text input, Hangul typed with a Korean input source means the QWERTY
                // keys at the same places (`j` arrives as the jamo on that key); a syllable is
                // several keys, each resolved where the previous one left off.
                let mapped = match key.code {
                    KeyCode::Char(c) if key.mods.is_empty() && !self.typing_text() => hangul::keys(c),
                    _ => None,
                };
                match mapped {
                    Some(keys) => {
                        for k in keys {
                            self.feed(KeyChord::char(k), now);
                        }
                    }
                    None => self.feed(key, now),
                }
                true
            }
            Event::Paste(text) if self.key_context() == Ctx::Search => {
                self.search_insert(&text, now);
                true
            }
            Event::Paste(text) => {
                self.paste(text);
                true
            }
            Event::Resize(w, h) => {
                self.resize(w, h);
                true
            }
            Event::Mouse(m) => self.mouse(m, now),
            Event::FocusLost => self.focus_changed(false, now),
            Event::FocusGained => self.focus_changed(true, now),
            _ => false,
        }
    }

    /// Resolve one key in the current context.
    fn feed(&mut self, key: KeyChord, now: Instant) {
        if self.picker.is_some() {
            return self.pick_key(key, now);
        }
        if self.file_picker.is_some() {
            return self.file_key(key, now);
        }
        if self.reactions_on_top() {
            return self.detail_key(key);
        }
        let ctx = self.key_context();
        // While a sequence waits, `Backspace` takes its last key back (the popup goes up a
        // level); a `?` that ends no sequence shows every key (below).
        if !self.keys.pending().is_empty()
            && !ctx.is_text_input()
            && key.code == KeyCode::Backspace
            && key.mods.is_empty()
        {
            self.keys.back();
            if self.keys.pending().is_empty() {
                self.guide = Guide::default();
            }
            return;
        }
        let pending = self.keys.pending().len();
        match self.keymap.feed(&mut self.keys, ctx, key) {
            Resolved::Action(a) => {
                self.guide = Guide::default();
                self.dispatch(a, now);
            }
            Resolved::Pending => {
                if pending == 0 {
                    self.guide = Guide { at: Some(now + WHICH_KEY_DELAY), shown: false };
                }
            }
            Resolved::Unbound(seq) => {
                self.guide = Guide::default();
                match seq[..] {
                    [key] if ctx == Ctx::Search => self.search_key(key.code, key.mods, now),
                    [key] => self.type_key(ctx, key, now),
                    [.., last] if last == KeyChord::char('?') => self.open_help(ctx),
                    _ => {}
                }
            }
        }
    }

    /// Route `action` to the sub-state that owns it.
    pub fn dispatch(&mut self, action: Action, now: Instant) {
        match action {
            Action::App(a) => self.app(a, now),
            Action::CommandLine(a) => self.command_line(a, now),
            Action::Shell(a) => self.shell(a, now),
            Action::Pane(a) => self.pane(a, now),
            Action::Tab(a) => self.tab(a, now),
            Action::Composer(a) => self.composer(a, now),
            Action::Help(a) => self.help(a, now),
            Action::Dialog(a) => self.answer(a, now),
            Action::SignIn(a) => self.sign_in_action(a),
            Action::Links(a) => self.links_action(a, now),
            Action::Search(a) => self.search_action(a, now),
            Action::EmojiPick(a) => self.emoji_pick_action(a, now),
        }
    }

    fn app(&mut self, a: AppAction, now: Instant) {
        match a {
            AppAction::Quit => match self.dialog {
                // Asked already: the question stays until it is answered.
                Some(d) if d.question == Question::Quit => {}
                _ if self.work.unsent() => self.confirm_quit(),
                _ => self.quit = true,
            },
            AppAction::Interrupt => {
                self.keys.clear();
                self.guide = Guide::default();
                let keys = crate::keymap::hints::key_label(&self.keymap, Action::App(AppAction::Quit), Ctx::Root)
                    .unwrap_or_else(|| ":qa".to_string());
                self.info(Msg::StatusQuitHint { keys }, now);
            }
            AppAction::Palette => {
                if self.dialog.is_none() && !self.checking_sign_in() && self.prefs.screen.is_none() {
                    self.help = None;
                    if self.cmdline.is_open() {
                        self.cmdline.close();
                    } else {
                        self.cmdline.open();
                    }
                }
            }
            AppAction::ChooseWorkspace => self.open_switcher(),
            AppAction::Search => self.open_search(None, now),
            AppAction::JumpDate => {
                if self.backend.is_some() && !self.checking_sign_in() {
                    self.help = None;
                    self.cmdline.open();
                    self.cmdline.set("jump ");
                }
            }
            AppAction::Retry => self.retry(now),
            _ => self.toggle(a, now),
        }
    }

    /// Ask before quitting: about the text not sent, else only whether to quit (a click is easy).
    fn confirm_quit(&mut self) {
        self.help = None;
        let q = if self.work.unsent() { Question::Quit } else { Question::QuitConfirm };
        self.dialog = Some(Dialog::new(q));
    }

    /// Open a conversation in the main pane; `focus`: give it the keyboard, as GUI Slack does
    /// (the next `j`/`k` moves through its messages).
    fn open(&mut self, target: slakio_core::model::Target, focus: bool) {
        let Some(id) = self.work.open(target) else { return };
        self.work.activate(id);
        if focus {
            self.set_focus(Focus::on(id));
        }
    }

    /// The thread of the selected message in the thread panel, with the keyboard.
    fn open_thread(&mut self) {
        if let Some(id) = self.work.open_thread() {
            self.set_focus(Focus::on(id));
        }
    }

    fn pane(&mut self, a: PaneAction, now: Instant) {
        if self.backend.is_none() {
            return;
        }
        let page = self.pane_height() as isize;
        let main_target = self.work.home().map(|p| p.target.clone());
        match a {
            PaneAction::Back | PaneAction::Forward => {
                let moved = if a == PaneAction::Back { self.work.back() } else { self.work.forward() };
                if let Some(id) = moved {
                    self.set_focus(Focus::on(id));
                } else {
                    let l = if a == PaneAction::Back { Label::StatusNoEarlier } else { Label::StatusNoLater };
                    self.info(Msg::Label(l), now);
                }
            }
            PaneAction::Next => self.work.step(1),
            PaneAction::Prev => self.work.step(-1),
            PaneAction::HalfDown => self.work.step((page / 2).max(1)),
            PaneAction::HalfUp => self.work.step(-(page / 2).max(1)),
            PaneAction::PageDown => self.work.step(page),
            PaneAction::PageUp => self.work.step(-page),
            PaneAction::First => self.work.with_pane(|p, tl| p.select_oldest(tl)),
            PaneAction::Last => {
                self.forget_asked(true);
                self.work.newest();
            }
            PaneAction::OpenThread => match self.work.focused() {
                // Nothing selected: Enter writes, as in GUI Slack.
                Some(p) if p.selected.is_none() || p.is_thread() => self.write(now),
                Some(_) => self.open_thread(),
                None => {}
            },
            PaneAction::More => self.work.with_pane(|p, _| {
                if let Some(ts) = p.selected.filter(|ts| p.folds.borrow().contains(ts)) {
                    p.fold(ts);
                }
            }),
            PaneAction::Visual => self.work.with_pane(|p, tl| {
                if p.visual.take().is_none() {
                    if p.selected.is_none() {
                        p.select_newest(tl);
                    }
                    p.visual = p.selected;
                }
            }),
            PaneAction::Escape => self.escape(main_target),
            PaneAction::Copy => self.copy(now),
            PaneAction::OpenLink => self.open_link(now),
            PaneAction::Files => self.open_files(now),
            PaneAction::FilesCancel => self.cancel_downloads(now),
            PaneAction::Reactions => self.open_reactions(now),
            PaneAction::React | PaneAction::Unreact | PaneAction::EmojiPick => {
                self.react_typed("", a != PaneAction::Unreact, now)
            }
            PaneAction::UndoReaction => self.undo_reaction(false, now),
            PaneAction::Insert => self.write(now),
            PaneAction::Left => {
                if !self.focus_toward(Toward::Left, now) && !self.shell.list_hidden {
                    self.focus_list(main_target);
                }
            }
            PaneAction::Right => {
                self.focus_toward(Toward::Right, now);
            }
            PaneAction::SplitRight | PaneAction::OpenBeside => self.split(Dir::Row, now),
            PaneAction::SplitBelow => self.split(Dir::Column, now),
            PaneAction::Zoom => self.zoom(now),
            PaneAction::Equalize => self.equalize(now),
            PaneAction::Wider | PaneAction::Narrower | PaneAction::Taller | PaneAction::Shorter => {
                self.resize_pane(a, now)
            }
            PaneAction::Close => self.close_pane(now),
        }
    }
}
