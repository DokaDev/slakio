//! How a reaction sent ends ([`Event::Reacted`], never a failure: nothing asks it again), and
//! what settles one whose end is unknown.
//!
//! | Outcome | Confirmed | Mark | Says |
//! |---|---|---|---|
//! | applied, a standard emoji | changed | gone | sent or removed, `u` undoes |
//! | applied, the workspace's own | as it was | unknown, the message read again | sent (`u` not offered) |
//! | refused | as it was | gone (in the same frame) | why |
//! | unknown | as it was | unknown, the message read again | not sure |
//!
//! The workspace's own emoji list does not say which names are another's alias, and Slack keeps
//! a reaction under the name it stands for: one applied under the workspace's own name is read
//! again to see what Slack keeps.
//!
//! [`Event::Reacted`]: slakio_core::backend::Event::Reacted

use super::{Key, Mark, words};
use crate::app::App;
use crate::app::pane::ShownReaction;
use crate::app::status::Level;
use slakio_core::backend::{Command, Generation, Page, Reacted, WriteOutcome};
use slakio_core::emoji_name::{EmojiName, standard};
use slakio_core::i18n::{Label, Msg};
use slakio_core::model::{ConversationId, Target, Ts, WorkspaceId};
use std::time::Instant;

impl App {
    /// Reaction request `r.request` ended at `now`. `true` when the screen changed.
    pub(in crate::app) fn on_reacted(&mut self, r: &Reacted, now: Instant) -> bool {
        let Some(sent) = self.reacting.sent.remove(&r.request) else { return false };
        let key = sent.key;
        let since = self.work.requests.last();
        if r.add && r.outcome == WriteOutcome::Applied {
            // Each reaction Slack added counts once for "Frequently used", whatever gesture sent
            // it; one refused (a name it does not know) is not learnt.
            self.emoji_use.sent(&key.0, &key.3, self.now_ts().secs());
        }
        match &r.outcome {
            WriteOutcome::Applied if standard(key.3.base()).is_some() => {
                self.reacting.marks.remove(&key);
                let (ws, conversation, ts, name) = &key;
                if let Some(me) = self.model.me(ws).cloned() {
                    for (_, tl) in (self.work.timelines.iter_mut())
                        .filter(|(t, _)| t.workspace() == ws && t.conversation() == conversation)
                    {
                        tl.wrote(*ts, name, &me, r.add, (since, now));
                    }
                }
                self.applied(key, r.add, (sent.pane, sent.target), now);
            }
            WriteOutcome::Applied => {
                self.reacting.marks.insert(key.clone(), Mark::Unknown { add: r.add, since, checking: true });
                self.reread(&key, &sent.target);
                self.applied(key, r.add, (sent.pane, sent.target), now);
            }
            WriteOutcome::Refused { kind, detail } => {
                self.reacting.marks.remove(&key);
                let msg = words::refused(kind, detail, &key.3, self.prefs.writes_env.is_some());
                self.warn(msg, now);
                let ws = key.0;
                if *kind == slakio_core::backend::FailKind::Auth && self.model.is_fresh(&ws) {
                    self.signed_out(ws, now);
                }
            }
            WriteOutcome::Unknown { .. } => {
                self.reacting.marks.insert(key.clone(), Mark::Unknown { add: r.add, since, checking: true });
                self.reread(&key, &sent.target);
                self.warn(Msg::Label(Label::ReactUnsure), now);
            }
        }
        true
    }

    /// Slack applied reaction `key` (added when `add`), asked from `pane` (showing `target`):
    /// said, and kept to undo while the words show. The words offer `u` only where it can undo:
    /// while reactions may be sent, the pane still holds the message, and the reaction is settled
    /// (one under the workspace's own name is not until its message is read again).
    fn applied(&mut self, key: Key, add: bool, (pane, target): (slakio_core::layout::PaneId, Target), now: Instant) {
        let emoji = words::emoji(&key.3);
        let settled = !matches!(self.reacting.marks.get(&key), Some(Mark::Unknown { .. }));
        let mut undo =
            super::undo::Undo { key, add, pane, target, msg: Msg::Label(Label::ReactNothingToUndo), at: now };
        undo.msg = match (add, settled && self.reactions_allowed() && self.undo_held(&undo)) {
            (true, true) => Msg::ReactSent { emoji },
            (false, true) => Msg::ReactRemoved { emoji },
            (true, false) => Msg::ReactSentOnly { emoji },
            (false, false) => Msg::ReactRemovedOnly { emoji },
        };
        self.status.show_for(undo.msg.clone(), Level::Info, super::undo::UNDO_SHOWN, now);
        self.reacting.undo = Some(undo);
    }

    /// Read the message of `key` again (from `target`), once, to settle it: a reply with its
    /// thread, any other message alone.
    fn reread(&mut self, key: &Key, target: &Target) {
        let (ws, conversation, ts, _) = key;
        let target = match target {
            Target::Thread { thread, .. } if thread != ts => target.clone(),
            _ => Target::Conversation { workspace: ws.clone(), conversation: conversation.clone() },
        };
        let id = self.work.requests.ask(Some(ws.clone()), Command::Reread { target, at: *ts });
        self.reacting.rereads.insert(id, (ws.clone(), conversation.clone(), *ts));
    }

    /// Page `id` is the answer of a read asked to settle a reaction: its message's reactions are
    /// put in place (wherever it is loaded) and what was not settled on it is. `None` when it is
    /// no such read.
    pub(in crate::app) fn reread_answered(&mut self, id: Generation, page: &Page) -> Option<bool> {
        let (ws, conversation, ts) = self.reacting.rereads.remove(&id)?;
        let Some(m) = page.messages.iter().find(|m| m.ts == ts && page.read_now(m.ts)) else { return Some(false) };
        let reactions: Vec<ShownReaction> = (m.reactions.iter())
            .map(|r| ShownReaction { name: r.name.line(), count: r.count, mine: r.mine, users: r.users.clone() })
            .collect();
        let mut changed = false;
        for (_, tl) in
            (self.work.timelines.iter_mut()).filter(|(t, _)| t.workspace() == &ws && t.conversation() == &conversation)
        {
            changed |= tl.reread(id, ts, reactions.clone());
        }
        Some(self.settle(&ws, &conversation, ts, id) | changed)
    }

    /// A read asked to settle a reaction failed: what it was to settle stays as it is (no longer
    /// checking), and it is not asked again by itself. Its workspace, and `true` when a mark
    /// changed; `None` when `id` is no such read.
    pub(in crate::app) fn reread_failed(&mut self, id: Generation) -> Option<(WorkspaceId, bool)> {
        let (ws, conversation, ts) = self.reacting.rereads.remove(&id)?;
        let mut changed = false;
        for ((w, c, t, _), mark) in &mut self.reacting.marks {
            if let Mark::Unknown { checking, .. } = mark
                && (w, c, *t) == (&ws, &conversation, ts)
            {
                changed |= std::mem::replace(checking, false);
            }
        }
        Some((ws, changed))
    }

    /// Page `id` arrived and a timeline took it (`took`): an unknown reaction on a message it
    /// brings read for it (not served from a kept copy), marked before it was asked, is settled.
    /// `true` when one was.
    pub(in crate::app) fn settled_by_read(&mut self, id: Generation, page: &Page, took: bool) -> bool {
        let (ws, conversation) = (page.target.workspace(), page.target.conversation());
        let mut changed = false;
        for m in page.messages.iter().filter(|m| took && page.read_now(m.ts)) {
            changed |= self.settle(ws, conversation, m.ts, id);
        }
        changed
    }

    /// Slack said live that the user added or removed reaction `name` on the message at `ts`:
    /// one not settled there is (the confirmed copy has it now). `true` when one was.
    pub(in crate::app) fn reaction_echo(
        &mut self,
        ws: &WorkspaceId,
        c: &ConversationId,
        ts: Ts,
        name: &EmojiName,
    ) -> bool {
        let key = (ws.clone(), c.clone(), ts, name.clone());
        let unknown = matches!(self.reacting.marks.get(&key), Some(Mark::Unknown { .. }));
        if unknown {
            self.reacting.marks.remove(&key);
        }
        unknown
    }

    /// Read `id` brought the message at `ts`: every unknown reaction on it marked before the read
    /// was asked is settled. `true` when one was.
    fn settle(&mut self, ws: &WorkspaceId, conversation: &ConversationId, ts: Ts, id: Generation) -> bool {
        let before = self.reacting.marks.len();
        self.reacting.marks.retain(|(w, c, t, _), mark| {
            !(w == ws && c == conversation && *t == ts && matches!(mark, Mark::Unknown { since, .. } if *since < id))
        });
        self.reacting.marks.len() != before
    }
}
