//! Undo the last reaction Slack applied in this run: its opposite sent to the message and emoji
//! it was (never what is selected now), as any reaction is ([`App::react_to`]'s rules). A vim
//! user presses `u` by habit, so `u` undoes only while the words that it was sent show, and only
//! in the pane it was made in while that pane still shows its conversation and message; the
//! palette's entry, for [`UNDO_FOR`] from any pane.
//!
//! [`App::react_to`]: crate::app::App::react_to

use super::Key;
use crate::app::App;
use slakio_core::i18n::{Label, Msg};
use slakio_core::layout::PaneId;
use slakio_core::model::Target;
use std::time::{Duration, Instant};

/// How long the words that a reaction was applied show (`u` undoes it meanwhile).
pub const UNDO_SHOWN: Duration = Duration::from_secs(5);
/// How long the palette offers to undo the last reaction applied.
pub const UNDO_FOR: Duration = Duration::from_secs(30);

/// The last reaction Slack applied: its key, added or removed, the pane and target it was made
/// from, the words that said so, and when.
#[derive(Clone, Debug)]
pub(crate) struct Undo {
    pub key: Key,
    pub add: bool,
    pub pane: PaneId,
    pub target: Target,
    pub msg: Msg,
    pub at: Instant,
}

impl App {
    /// Undo the last reaction applied: `u` (`anywhere` false) while its words show and the
    /// active pane is the one it was made in, still holding its message ([`App::undo_held`]);
    /// the palette's entry (`anywhere`) for [`UNDO_FOR`]. Else the status line says there is
    /// nothing to undo, and nothing is sent.
    pub(crate) fn undo_reaction(&mut self, anywhere: bool, now: Instant) {
        // The words last for [`UNDO_SHOWN`]; so do those that a write was dropped, meanwhile or once
        // they went.
        let shown =
            |a: &Self, u: &Undo| now < u.at + 2 * UNDO_SHOWN && a.status.notice(now).is_some_and(|n| n.msg == u.msg);
        let undo = self.reacting.undo.clone().filter(|u| {
            if anywhere {
                now < u.at + UNDO_FOR
            } else {
                shown(self, u) && self.work.active() == Some(u.pane) && self.undo_held(u)
            }
        });
        let Some(u) = undo else {
            self.info(Msg::Label(Label::ReactNothingToUndo), now);
            return;
        };
        let sent = self.reacting.sent.len();
        self.send_reaction(u.key, u.pane, u.target, !u.add, now);
        // Sent: the undo is used (undoing it again is undoing the undo).
        if self.reacting.sent.len() > sent {
            self.reacting.undo = None;
        }
    }

    /// `msg` takes the place of `shown`: when those were the words that the last reaction was
    /// applied, `u` undoes it while `msg` shows.
    pub(in crate::app) fn undo_reworded(&mut self, shown: Option<&Msg>, msg: Msg) {
        if let Some(u) = self.reacting.undo.as_mut().filter(|u| Some(&u.msg) == shown) {
            u.msg = msg;
        }
    }

    /// The pane `u` was made in still shows its conversation (the same target) and its message.
    pub(super) fn undo_held(&self, u: &Undo) -> bool {
        let Some(p) = self.work.pane(u.pane).filter(|p| p.target == u.target) else { return false };
        self.work.timeline(p).items.iter().any(|m| m.ts == u.key.2)
    }

    /// Notice `msg` as the status line shows it: the words that the last reaction was applied
    /// drop their `u` once `u` would not undo it (another pane active, or its pane no longer
    /// holding its message).
    pub(in crate::app) fn undo_words(&self, msg: Msg) -> Msg {
        let Some(u) = self.reacting.undo.as_ref().filter(|u| u.msg == msg) else { return msg };
        if self.work.active() == Some(u.pane) && self.undo_held(u) {
            return msg;
        }
        match msg {
            Msg::ReactSent { emoji } => Msg::ReactSentOnly { emoji },
            Msg::ReactRemoved { emoji } => Msg::ReactRemovedOnly { emoji },
            other => other,
        }
    }

    /// The palette offers to undo the last reaction applied.
    pub(crate) fn undo_offered(&self) -> bool {
        self.reacting.undo.is_some()
    }

    /// When the palette stops offering the undo, if it does.
    pub(in crate::app) fn undo_deadline(&self) -> Option<Instant> {
        self.reacting.undo.as_ref().map(|u| u.at + UNDO_FOR)
    }

    /// The palette's offer to undo ends at `now`. `true` when it did.
    pub(in crate::app) fn undo_tick(&mut self, now: Instant) -> bool {
        let gone = self.reacting.undo.as_ref().is_some_and(|u| now >= u.at + UNDO_FOR);
        if gone {
            self.reacting.undo = None;
        }
        gone
    }
}
