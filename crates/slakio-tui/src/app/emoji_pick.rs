//! The emoji picker (`e`, `:react` alone, the palette's "React to message…"): a popup over the
//! selected message that lists what it may be reacted with ([`items`]) and sends the one picked
//! through [`App::react_to`], as a chip clicked does: the user's own reaction is taken back,
//! another one added. It opens with the message's own reactions first, so `e` then `Enter` joins
//! or leaves the first one.
//!
//! What is typed searches (text: Hangul typed is text, a paste is inserted with its line breaks
//! and other control and format characters left out, so it never acts as `Enter`). The arrows, `Tab` and
//! `Ctrl+N` move the highlight, which stays on its emoji when the list moves under it (someone
//! reacts meanwhile); `Enter` picks it and closes the picker (a held `Enter` sends once, and goes no further: [`HELD_ENTER`]), and
//! picks nothing once that emoji is no longer listed, until the highlight moves; `Esc` or `Ctrl+C` closes it. A click picks the emoji it is pressed and let go on (the
//! same one still under the pointer), only once the list has stayed put a moment ([`click`]); the wheel moves the highlight a row; a press outside closes it. It goes by itself once its
//! message or pane is gone. While no reaction may be sent it does not open (it says why).

mod click;
mod items;
mod view;

pub use items::{Block, CUSTOM_MAX, FREQUENT, Item, RESULTS_MAX, Section, flat, search};
pub use view::{Built, Cell, Face, LIST_MAX, Line, PickView};

use super::App;
use crate::action::EmojiPickAction;
use crate::keymap::KeyChord;
use ratatui::crossterm::event::{KeyCode, KeyModifiers};
use slakio_core::emoji_name::EmojiName;
use slakio_core::i18n::{Label, Msg};
use slakio_core::images::emoji::format as emoji_format;
use slakio_core::layout::PaneId;
use slakio_core::model::{Target, Ts};
use slakio_core::sanitize::Remote;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// How soon after the `Enter` that picked (or the last one dropped since) another `Enter` is the
/// same key held: terminals repeat a held key as presses, first after a delay (about half a
/// second by default, on every system), then many times a second. Each is dropped, so the
/// timeline under the picker never takes it (a thread would open); an `Enter` after a pause
/// this long, or any other key, is the user's again.
pub const HELD_ENTER: Duration = Duration::from_millis(700);

/// The most characters typed.
pub const TYPED_MAX: usize = 100;

/// The open picker: the message it reacts to, what is typed, and where the highlight is.
#[derive(Clone, Debug)]
pub(crate) struct EmojiPick {
    pane: PaneId,
    target: Target,
    ts: Ts,
    query: String,
    /// Where the highlight was last drawn (its index in the list, [`flat`]).
    at: usize,
    /// The emoji last chosen (by a move, a press, or first in the list when it opened or the
    /// words changed): its section and name. The highlight follows it when the list moves, and
    /// `Enter` sends only it, never another emoji that took its place.
    chosen: Option<(Section, String)>,
    /// The first line of the list shown.
    top: usize,
    /// The left press on an emoji that a release on it picks ([`click`]).
    pressed: Option<click::Press>,
    /// The list as last drawn, and when it last showed other emoji or the same ones elsewhere
    /// ([`click`]).
    drawn: RefCell<Option<click::Shown>>,
    moved: std::cell::Cell<Option<Instant>>,
    /// The list as last built ([`view::Built`]).
    built: RefCell<Option<Rc<view::Built>>>,
    /// How many times the list was built.
    builds: std::cell::Cell<u64>,
}

impl App {
    /// What is typed in the picker, while it is open.
    pub fn emoji_pick_query(&self) -> Option<&str> {
        self.reacting.pick.as_ref().map(|p| p.query.as_str())
    }

    /// Test driver: how many times the open picker's list was built (searched and laid out).
    #[doc(hidden)]
    pub fn emoji_pick_builds(&self) -> u64 {
        self.reacting.pick.as_ref().map_or(0, |p| p.builds.get())
    }

    /// Open the picker over the selected message of the active pane. While no reaction may be
    /// sent, or with no message selected, the status line says so instead; one of Slack's
    /// notices opens none.
    pub(in crate::app) fn open_emoji_pick(&mut self, now: Instant) {
        if !self.reactions_allowed() {
            self.warn(self.writes_off_why(), now);
            return;
        }
        let selected = self.work.active().and_then(|id| {
            let p = self.work.pane(id)?;
            let tl = self.work.timeline(p);
            Some((id, p.target.clone(), tl.items.get(p.selected_index(tl)?)?.ts))
        });
        let Some((pane, target, ts)) = selected else {
            self.info(Msg::Label(Label::StatusNoMessage), now);
            return;
        };
        // One of Slack's notices takes no reaction ([`super::actions::ActionCtx::notice`]).
        if self.action_ctx().is_some_and(|c| c.notice) {
            return;
        }
        (self.help, self.switcher) = (None, None);
        self.cmdline.close();
        self.tips.hush();
        self.emoji_use.want(target.workspace());
        self.reacting.pick = Some(EmojiPick {
            pane,
            target,
            ts,
            query: String::new(),
            at: 0,
            top: 0,
            chosen: None,
            pressed: None,
            drawn: RefCell::default(),
            moved: std::cell::Cell::default(),
            built: RefCell::default(),
            builds: std::cell::Cell::default(),
        });
        self.pick_first();
    }

    /// A key typed in the picker's search line.
    pub(in crate::app) fn emoji_pick_key(&mut self, key: KeyChord) {
        match key.code {
            KeyCode::Char(c) if !key.mods.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => {
                self.emoji_pick_insert(c.encode_utf8(&mut [0; 4]));
            }
            KeyCode::Backspace => {
                if let Some(p) = self.reacting.pick.as_mut() {
                    p.query.pop();
                }
                self.pick_first();
            }
            _ => {}
        }
    }

    /// Type `text` in the picker's search line (a paste too): control characters, line breaks
    /// among them, and format characters (bidi controls among them) are left out.
    pub(in crate::app) fn emoji_pick_insert(&mut self, text: &str) {
        let Some(p) = self.reacting.pick.as_mut() else { return };
        let room = TYPED_MAX.saturating_sub(p.query.chars().count());
        p.query.extend(text.chars().filter(|c| !c.is_control() && !emoji_format(*c)).take(room));
        self.pick_first();
    }

    /// The highlight on the first emoji listed (the words changed).
    fn pick_first(&mut self) {
        let first = self.emoji_pick_built().and_then(|b| Some((*b.sections.first()?, b.items.first()?.name.clone())));
        if let Some(p) = self.reacting.pick.as_mut() {
            (p.at, p.top, p.chosen) = (0, 0, first);
        }
    }

    pub(in crate::app) fn emoji_pick_action(&mut self, a: EmojiPickAction, now: Instant) {
        if self.reacting.pick.is_none() {
            return;
        }
        match a {
            EmojiPickAction::Pick => return self.pick_highlighted(now),
            EmojiPickAction::Close => return self.reacting.pick = None,
            EmojiPickAction::Clear => {
                if let Some(p) = self.reacting.pick.as_mut() {
                    p.query.clear();
                }
                return self.pick_first();
            }
            EmojiPickAction::Next | EmojiPickAction::Prev | EmojiPickAction::Down | EmojiPickAction::Up => {
                self.move_highlight(a);
            }
        }
        self.keep_pick_top();
    }

    /// The highlight moved by `a`, from where it is drawn. From an emoji no longer listed, a
    /// move first shows the highlight where it is drawn (`Enter` then sends that one).
    fn move_highlight(&mut self, a: EmojiPickAction) {
        let Some(v) = self.emoji_pick_view() else { return };
        let last = v.built.items.len().saturating_sub(1);
        let to = match a {
            _ if v.lost => Some(v.at),
            EmojiPickAction::Next => Some((v.at + 1).min(last)),
            EmojiPickAction::Prev => Some(v.at.saturating_sub(1)),
            EmojiPickAction::Down => v.row(true),
            EmojiPickAction::Up => v.row(false),
            _ => None,
        };
        let id = to.and_then(|i| Some((i, v.id(i)?)));
        if let (Some((i, id)), Some(p)) = (id, self.reacting.pick.as_mut()) {
            (p.at, p.chosen) = (i, Some(id));
        }
    }

    /// Keep the list scrolled where it is drawn (the highlight in view).
    fn keep_pick_top(&mut self) {
        let view = self.emoji_pick_view();
        if let (Some(v), Some(p)) = (view, self.reacting.pick.as_mut()) {
            (p.at, p.top) = (v.at, v.top);
        }
    }

    /// The highlighted emoji, as drawn, sent and the picker closed. While the picker is not
    /// drawn (the screen too small), or the emoji chosen is no longer listed, nothing is picked.
    fn pick_highlighted(&mut self, now: Instant) {
        // Nothing found, or the one chosen gone: nothing to pick, the picker stays.
        let view = self.emoji_pick_view();
        let Some(item) = view.and_then(|v| v.built.items.get(v.highlighted()?).cloned()) else { return };
        self.pick_item(item, now);
        if self.reacting.pick.is_none() {
            self.reacting.picked_enter = Some(now);
        }
    }

    /// `key`, at `now`, is the `Enter` that picked still held: dropped. Any other key, or an
    /// `Enter` after [`HELD_ENTER`], ends that.
    pub(in crate::app) fn enter_held(&mut self, key: KeyChord, now: Instant) -> bool {
        let Some(last) = self.reacting.picked_enter.take() else { return false };
        let held =
            key.code == KeyCode::Enter && key.mods.is_empty() && now.saturating_duration_since(last) < HELD_ENTER;
        if held {
            self.reacting.picked_enter = Some(now);
        }
        held
    }

    /// `item` sent (the user's own taken back, another one added), and the picker closed. From
    /// pasted input nothing is sent and the picker stays ([`App::write_is_pasted`]).
    fn pick_item(&mut self, item: Item, now: Instant) {
        if self.write_is_pasted() {
            return;
        }
        let Some(pick) = self.reacting.pick.take() else { return };
        match EmojiName::parse(&item.name) {
            Some(name) => {
                self.react_to(pick.pane, pick.ts, name, !item.mine, now);
            }
            None => {
                let emoji = crate::text::clip(&format!(":{}:", Remote::new(&item.name).line().as_str()), 24);
                self.warn(Msg::ReactUnsendable { emoji }, now);
            }
        }
    }

    /// The picker goes once its message is gone (its pane closed, or showing another
    /// conversation), so it never takes a key unseen.
    pub(in crate::app) fn forget_unseen_pick(&mut self) {
        if self.reacting.pick.is_some() && self.emoji_pick_inputs().is_none() {
            self.reacting.pick = None;
        }
    }
}

#[cfg(test)]
mod tests;
