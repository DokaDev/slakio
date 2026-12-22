//! What typing does where no binding claims the key (text into the composer, the command line,
//! the help's filter; the settings screen's keys), and the composer's and the command line's own
//! actions.

use super::App;
use super::composer::Composer;
use super::drafts::AlsoTo;
use crate::action::{CommandLineAction, ComposerAction};
use crate::keymap::{Ctx, KeyChord};
use ratatui::crossterm::event::{KeyCode, KeyModifiers};
use slakio_core::i18n::{Label, Msg};
use slakio_core::model::Target;
use std::time::Instant;

impl App {
    /// A key no binding claims, for what has the focus.
    pub(super) fn type_key(&mut self, ctx: Ctx, key: KeyChord, now: Instant) {
        let typed = match key.code {
            KeyCode::Char(c) if !key.mods.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => Some(c),
            _ => None,
        };
        match ctx {
            Ctx::ComposerInsert => {
                let Some(c) = self.work.draft_mut() else { return };
                let at = c.cursor();
                match (typed, key.code) {
                    (Some(ch), _) => {
                        c.insert(ch.encode_utf8(&mut [0; 4]));
                        if ch == '@' {
                            self.mention_open(at);
                        } else if ch == ':' {
                            self.emoji_colon(at, now);
                        }
                    }
                    (_, KeyCode::Backspace) => {
                        c.backspace();
                    }
                    (_, KeyCode::Delete) => {
                        c.delete();
                    }
                    (_, KeyCode::Left) => c.left(),
                    (_, KeyCode::Right) => c.right(),
                    (_, KeyCode::Up) => c.vertical(-1),
                    (_, KeyCode::Down) => c.vertical(1),
                    (_, KeyCode::Home) => c.home(),
                    (_, KeyCode::End) => c.end(),
                    _ => {}
                }
            }
            Ctx::CommandLine => match (typed, key.code) {
                (Some(c), _) => self.cmdline.insert(c.encode_utf8(&mut [0; 4])),
                (_, KeyCode::Backspace) => self.cmdline.backspace(),
                _ => {}
            },
            Ctx::Settings => self.settings_key(key, now),
            Ctx::EmojiPick => self.emoji_pick_key(key),
            Ctx::HelpFilter => {
                let Some(h) = self.help.as_mut() else { return };
                match (typed, key.code) {
                    (Some(c), _) => h.filter.push(c),
                    (_, KeyCode::Backspace) if h.filter.is_empty() => h.typing = false,
                    (_, KeyCode::Backspace) => {
                        h.filter.pop();
                    }
                    _ => {}
                }
                h.cursor = 0;
            }
            _ => {}
        }
    }

    pub(super) fn composer(&mut self, a: ComposerAction, now: Instant) {
        match a {
            // Pasted text is never sent: its Enter is a new line (as is that of keys typed in
            // another pane than the one that has the keyboard now, and one after keys that
            // closed a send question in its burst).
            ComposerAction::Send if self.enter_is_pasted() => self.pasted_newline(now),
            ComposerAction::Send if self.enter_after_typed_on() => self.work.with_draft(Composer::newline),
            ComposerAction::Send => self.send_composer(now),
            ComposerAction::Newline => self.work.with_draft(Composer::newline),
            ComposerAction::Leave => self.work.set_insert(false),
            ComposerAction::DeleteWord => self.work.with_draft(|c| {
                c.delete_word_back();
            }),
            ComposerAction::DeleteLine => self.work.with_draft(|c| {
                c.delete_line_back();
            }),
            ComposerAction::DeleteToEnd => self.work.with_draft(|c| {
                c.delete_to_end();
            }),
            // A Ctrl+T byte in pasted text changes where nothing goes, as an Enter there sends
            // nothing; nor does one read with other keys: a person presses a chord alone. It is
            // held to what a click on the row is ([`App::pasted_post`]).
            ComposerAction::AlsoChannel if self.enter_is_pasted() || self.pasted_post() || self.burst.keys > 1 => {}
            // Only a thread's reply has a conversation to go to as well; elsewhere nothing.
            ComposerAction::AlsoChannel => {
                if let Some(target) = self.work.focused().map(|p| p.target.clone()) {
                    self.toggle_also_channel(&target, now);
                }
            }
        }
    }

    /// Turn on or off whether the reply written in thread `target` goes to its conversation too,
    /// and say in the status line where it goes now, in the words of the row under its composer
    /// (a DM's or a group DM's thread: the DM). `false` for a conversation, and while no
    /// reply may be sent there ([`App::may_send`]: the row is not shown then): nothing changes,
    /// nothing is said.
    pub(super) fn toggle_also_channel(&mut self, target: &Target, now: Instant) -> bool {
        if self.may_send(target).is_err() || !self.work.drafts.toggle_also_channel(target) {
            return false;
        }
        let said = if !self.work.drafts.also_channel(target) {
            Msg::Label(Label::ComposerAlsoOff)
        } else {
            match self.also_to(target) {
                AlsoTo::Channel(name) => Msg::ComposerAlsoOn { name },
                AlsoTo::Dm => Msg::Label(Label::ComposerAlsoOnDm),
                AlsoTo::Conversation => Msg::Label(Label::ComposerAlsoOnConversation),
            }
        };
        self.info(said, now);
        true
    }

    /// Where thread `target`'s reply may go as well: its channel, named as its composer's divider
    /// names it, its DM or group DM, or a conversation not known.
    pub(crate) fn also_to(&self, target: &Target) -> AlsoTo {
        match self.model.target(target) {
            Some(c) if c.is_dm() => AlsoTo::Dm,
            Some(_) => AlsoTo::Channel(self.model.destination(&self.i18n, target).name),
            None => AlsoTo::Conversation,
        }
    }

    pub(super) fn command_line(&mut self, a: CommandLineAction, now: Instant) {
        match a {
            CommandLineAction::Open if !self.checking_sign_in() => {
                self.help = None;
                self.cmdline.open();
            }
            CommandLineAction::Cancel | CommandLineAction::Open => self.cmdline.close(),
            CommandLineAction::Run => self.palette_run(now),
            CommandLineAction::Next => self.palette_step(1),
            CommandLineAction::Prev => self.palette_step(-1),
        }
    }
}
