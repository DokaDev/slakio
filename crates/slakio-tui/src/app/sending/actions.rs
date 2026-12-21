//! What can be done with the row of a message sent from here ([`ECHO_ACTIONS`]), under `m` only
//! (its which-key popup and the menu, `m m`): no key of its own, no strip, so a stray key never
//! sends it again.
//!
//! | Action | Key | Offered on |
//! |---|---|---|
//! | send again | `m s` | refused (at once), not there (asked first: Slack may have it after all); only while messages may be sent; a word that notifies everyone asks first again |
//! | edit | `m i` | refused, not there (the row goes), not known (the row stays); sending that text, or the draft as it was right after, asks first while Slack may have it, also once changed back |
//! | discard | `m d` | refused, not there |
//! | check again | `m l` | not known or not placed, while no read is on its way |
//! | copy | `m y` | any but one on its way |
//!
//! Each acts on the selected row only, never on one the keys did not select first: a key of the
//! input that selected the row, of pasted text, of the same Hangul syllable as the `m` before
//! it, one after an `m` that came after another key of a jamo or syllable, or one within
//! [`SEND_GUARD`] of the row's last change, does nothing ([`App::echo_guard`]). A message is
//! sent again under the id it was sent with.
//!
//! [`SEND_GUARD`]: crate::app::dialog::SEND_GUARD

use super::answered::RECHECK_AFTER;
use super::echo::{Check, Echo, EchoState};
use super::{Ask, Pending};
use crate::action::{Action, PaneAction};
use crate::app::actions::{ActionCtx, MENU, MessageAction, offered};
use crate::app::dialog::Question;
use crate::app::drafts::Taken;
use crate::app::{App, Effect};
use slakio_core::i18n::{Label, Msg};
use slakio_core::model::ClientMsgId;
use slakio_core::outgoing::{Broadcast, widest};
use slakio_core::sanitize::BLOCK_MAX_CHARS;
use std::time::Instant;

/// What is known of a message sent from here, as its actions see it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EchoKind {
    Sending,
    Sent,
    /// Sent, its place not known; `idle`: no read of it on its way or due.
    Unplaced {
        idle: bool,
    },
    /// Not known whether it was sent; `idle` as for [`EchoKind::Unplaced`].
    Unknown {
        idle: bool,
    },
    Absent,
    Failed,
}

impl EchoKind {
    pub fn of(state: &EchoState) -> Self {
        let idle = state.check() == Some(Check::Idle);
        match state {
            EchoState::Sending => Self::Sending,
            EchoState::Sent { .. } => Self::Sent,
            EchoState::SentUnplaced { .. } => Self::Unplaced { idle },
            EchoState::Unknown { .. } => Self::Unknown { idle },
            EchoState::Absent => Self::Absent,
            EchoState::Failed { .. } => Self::Failed,
        }
    }
}

/// Known not to be in Slack: refused, or not there.
fn not_in_slack(c: &ActionCtx) -> bool {
    matches!(c.echo, Some(EchoKind::Absent | EchoKind::Failed))
}

/// Not in Slack, or not known to be.
fn editable(c: &ActionCtx) -> bool {
    matches!(c.echo, Some(EchoKind::Absent | EchoKind::Failed | EchoKind::Unknown { .. }))
}

/// Not known, or not placed, and no read of it on its way.
fn checkable(c: &ActionCtx) -> bool {
    matches!(c.echo, Some(EchoKind::Unknown { idle: true } | EchoKind::Unplaced { idle: true }))
}

/// Anything but one on its way.
fn settled(c: &ActionCtx) -> bool {
    c.echo.is_some_and(|k| k != EchoKind::Sending)
}

/// Every action on the row of a message sent from here, in the order the menu shows them.
pub const ECHO_ACTIONS: &[MessageAction] = &[
    MessageAction::read(PaneAction::SendAgain, "s", None).writes().when(not_in_slack),
    MessageAction::read(PaneAction::EditUnsent, "i", None).when(editable),
    MessageAction::read(PaneAction::DiscardUnsent, "d", None).when(not_in_slack),
    MessageAction::read(PaneAction::CheckAgain, "l", None).when(checkable),
    MessageAction::read(PaneAction::Copy, "y", Some("y")).when(settled),
    MessageAction::read(PaneAction::MessageMenu, "m", None).when(settled),
];

impl App {
    /// What decides the actions row `e` offers (its sending one while a message may be sent).
    pub(crate) fn echo_ctx(&self, e: &Echo) -> ActionCtx {
        ActionCtx { writes: self.messages_allowed(), echo: Some(EchoKind::of(&e.state)), ..ActionCtx::default() }
    }

    /// Action `a` with the row of a message sent from here selected in the active pane: done on
    /// that row when the row offers it and the key may act there ([`App::echo_guard`]), else
    /// dropped. `false` when no such row is selected (the action is the messages').
    pub(in crate::app) fn echo_action(&mut self, a: PaneAction, now: Instant) -> bool {
        let Some((pane, e)) = self.echo_selected() else { return false };
        let ctx = self.echo_ctx(e);
        let p = self.work.pane(pane);
        let takes = offered(ctx).any(|m| m.action == Action::Pane(a)) && p.is_some_and(|p| self.echo_guard(p, e, now));
        if !takes {
            return true;
        }
        let (client, typed) = (e.client, e.typed.text().to_string());
        match a {
            PaneAction::SendAgain => self.send_again(client, now),
            PaneAction::EditUnsent => self.edit_unsent(client, now),
            PaneAction::DiscardUnsent => {
                self.sending.echoes.remove(client);
            }
            PaneAction::CheckAgain => self.check_again(client, now),
            PaneAction::Copy => {
                self.effects.push(Effect::Copy(typed));
                self.info(Msg::StatusCopied { count: 1 }, now);
            }
            _ if Action::Pane(a) == MENU => {
                self.open_echo_menu(pane, client);
            }
            _ => {}
        }
        true
    }

    /// Send message `client` again, as it was sent and under its id (a reply sent to its
    /// conversation too goes there too again): at once when Slack refused it; when Slack does
    /// not show it, once asked (it may have it after all). A word in it that notifies everyone
    /// asks first again, as for any message sent: without its yes nothing goes. Nothing goes from
    /// pasted input ([`App::drops_write`]).
    fn send_again(&mut self, client: ClientMsgId, now: Instant) {
        if self.drops_write(now) || self.drops_posting_click(now) {
            return;
        }
        self.key_wrote(now);
        let Some(e) = self.sending.echoes.get(client) else { return };
        let (target, typed, absent) = (e.target.clone(), e.typed.clone(), e.state == EchoState::Absent);
        let also_channel = e.also_channel;
        if let Err(why) = self.may_send(&target) {
            return self.warn(why, now);
        }
        let widest = widest(&typed);
        let mut next = Vec::new();
        if widest.is_some() {
            next.push(Question::Broadcast);
        }
        if absent {
            next.push(Question::SendAgain);
        }
        let (confirmed, again, from_unknown) = (Broadcast::Plain, Some(client), false);
        let pending = Pending { target, typed, widest, confirmed, again, from_unknown, also_channel };
        self.ask_next(Ask { pending, next }, now);
    }

    /// The text of message `client` back in its composer, as it was typed, whoever was picked in it
    /// picked still (the text only: a reply
    /// sent to its conversation too comes back as a reply to the thread only), in place of
    /// nothing, else after what is written there and a blank line. One not in Slack leaves its
    /// row; one not known stays. Text taken from one not known, or not there (that is only what a read
    /// showed), marks the draft with that text, and with its whole text now and every such
    /// message it took before that it still holds as taken: sending it asks first when it sends
    /// as either (or as a text marked before). Where the composer may not be written in, the
    /// text goes to the clipboard and the reason is said; where the draft has no room for it
    /// whole, nothing moves and that is said.
    fn edit_unsent(&mut self, client: ClientMsgId, now: Instant) {
        let Some(e) = self.sending.echoes.get(client) else { return };
        let (target, typed) = (e.target.clone(), e.typed.clone());
        let (unknown, absent) = (matches!(e.state, EchoState::Unknown { .. }), e.state == EchoState::Absent);
        if let Err(why) = self.can_compose(&target) {
            self.effects.push(Effect::Copy(typed.text().to_string()));
            return self.info(why, now);
        }
        // What the draft took back before, for the text it holds now (as taken, or changed back).
        let mut taken = self.work.drafts.taken(&target);
        let draft = self.work.drafts.entry(&target);
        // After what is written there and a blank line, it must fit whole: else nothing moves.
        let room = BLOCK_MAX_CHARS.saturating_sub(draft.text().chars().count());
        if !draft.text().trim().is_empty() && room < typed.text().chars().count() + 2 {
            return self.warn(Msg::Label(Label::SendNoRoom), now);
        }
        if draft.text().trim().is_empty() {
            draft.take();
        } else {
            draft.append("\n\n");
        }
        draft.put_back(&typed);
        let own = Taken { unknown: unknown.then_some(client).into_iter().collect(), absent };
        if unknown && !taken.unknown.contains(&client) {
            taken.unknown.push(client);
        }
        taken.absent |= absent;
        self.work.drafts.took(&target, typed, own, taken);
        // The safe side: what goes to the conversation too is chosen again for the text now.
        if self.work.drafts.also_channel(&target) {
            self.work.drafts.toggle_also_channel(&target);
        }
        if !unknown {
            self.sending.echoes.remove(client);
        }
        self.work.set_insert(true);
    }

    /// Read again whether Slack has message `client`: at once, or once its send ended
    /// [`RECHECK_AFTER`] ago.
    fn check_again(&mut self, client: ClientMsgId, now: Instant) {
        let Some(e) = self.sending.echoes.get_mut(client) else { return };
        let at = e.ended.map_or(now, |ended| (ended + RECHECK_AFTER).max(now));
        e.state.set_check(Check::Due(at));
        e.changed = now;
        self.rechecks_due(now);
    }
}

#[cfg(test)]
mod tests;
