//! The popups over the screen, in one order. The top one takes the keys
//! ([`App::key_context`]) and the mouse, and drawing paints them bottom up, so what is drawn on
//! top is always what the keys and the mouse go to.
//!
//! From the top: a question ([`super::dialog`]), the settings screen ([`super::settings`]; while
//! it is open nothing under it opens), the list of links to pick ([`super::links`],
//! which takes its keys before any context), the list of files to pick ([`super::files`], the
//! same), the menu of a message's actions ([`super::actions::menu`], the same), the reactions of a message ([`super::tips::detail`], the same), the keyboard help, the command palette, the
//! emoji picker ([`super::emoji_pick`]), the search popup ([`super::search`]), the workspace switcher ([`super::nav`]), the list of people to mention ([`super::mention`], over a composer that keeps the
//! keyboard), the which-key popup. The palette and the which-key popup are drawn only on top; the help stays
//! visible under a question.

use super::App;
use super::query::Overlay;
use crate::keymap::guide;
use crate::screen;
use std::time::Instant;

/// A popup over the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    Dialog,
    Settings,
    Links,
    Files,
    Menu,
    Reactions,
    Help,
    Palette,
    EmojiPick,
    Search,
    Switcher,
    Mention,
    WhichKey,
}

impl App {
    /// The popups up at `now`, the top one first (without `now`, the which-key popup, which
    /// takes no keys of its own, is left out; so is one with no key to list, which draws nothing).
    pub(crate) fn layers(&self, now: Option<Instant>) -> Vec<Layer> {
        let up = [
            (Layer::Dialog, self.dialog.is_some()),
            (Layer::Settings, self.prefs.screen.is_some()),
            (Layer::Links, self.picker.as_ref().is_some_and(|p| p.list.is_some())),
            (Layer::Files, self.file_picker.is_some()),
            (Layer::Menu, self.menu.is_some()),
            (Layer::Reactions, self.tips.detail.is_some()),
            (Layer::Help, self.help.is_some()),
            (Layer::Palette, self.cmdline.is_open()),
            (Layer::EmojiPick, self.reacting.pick.is_some()),
            (Layer::Search, self.search.open),
            (Layer::Switcher, self.switcher.is_some()),
            (Layer::Mention, self.mentioning()),
            (Layer::WhichKey, now.is_some_and(|t| self.which_key_visible(t) && self.guide_lists())),
        ];
        up.into_iter().filter(|(_, on)| *on).map(|(l, _)| l).collect()
    }

    /// The which-key popup has keys to list: with none (`m` with no message selected) it draws
    /// nothing, and nothing under it is covered.
    fn guide_lists(&self) -> bool {
        let Some(ctx) = self.keys.ctx() else { return false };
        !self.guide_offered(guide::next(&self.keymap, ctx, self.keys.pending())).is_empty()
    }

    /// Nothing is drawn but the words that the terminal is too small (and whether to quit): no popup, no
    /// composer. What is typed or clicked then is not seen, and does nothing (`App::unseen_key`).
    pub(crate) fn undrawn(&self) -> bool {
        self.sign_in().is_none() && self.backend.is_some() && screen::too_small(self.size)
    }

    /// The popup that takes the keys and the mouse, if one is up.
    pub fn overlay(&self) -> Option<Overlay> {
        match self.layers(None).first()? {
            Layer::Dialog => self.dialog.map(|d| Overlay::Dialog(d.question)),
            Layer::Help => Some(Overlay::Help),
            Layer::Palette => Some(Overlay::Palette),
            Layer::EmojiPick => Some(Overlay::EmojiPick),
            Layer::Search => Some(Overlay::Search),
            Layer::Switcher => Some(Overlay::Switcher),
            Layer::Settings => Some(Overlay::Settings),
            Layer::Links | Layer::Files | Layer::Menu | Layer::Reactions | Layer::Mention | Layer::WhichKey => None,
        }
    }
}
