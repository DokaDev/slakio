//! Reactions the user adds or removes: each one sent once, drawn at once, and settled by what
//! Slack answers.
//!
//! What a message's reactions show ([`App::drawn_reactions`]) is what is confirmed (the
//! timeline's: reads, live updates, answers to the user's own), with what is not settled yet on
//! top, by the same rule ([`slakio_core::model::react`], the user's own by `mine`): at most one
//! mark per message and emoji ([`Key`]), never kept anywhere else.
//!
//! * [`Mark::Pending`]: sent (or about to be), drawn as done, until its answer.
//! * [`Mark::Unknown`]: the answer could not say whether Slack applied it. Drawn as done (the
//!   user's last word), until something definite says how the message is: the one read of it
//!   asked then ([`Command::Reread`]), Slack's live word of the user's own reaction on it, or any
//!   read of it asked after. When that read fails, it stays so (no longer said to be checking);
//!   nothing is asked again by itself.
//!
//! A gesture on a key with a mark sends nothing (it says why). Different emoji of one message may
//! be on their way at once. Nothing here is ever sent again without a new gesture: a write's
//! answer is never a failure that `r` or a pause would ask again ([`answered`]).
//!
//! Undo ([`undo`]) sends the opposite of the last reaction Slack applied in this run, to the
//! message and emoji it was, whatever is selected now.

mod answered;
mod undo;
mod words;

use super::App;
use super::pane::{Shown, ShownReaction};
use slakio_core::backend::{Command, Generation};
use slakio_core::emoji_name::{EmojiName, sendable};
use slakio_core::i18n::{Label, Msg};
use slakio_core::layout::PaneId;
use slakio_core::model::{ConversationId, Target, Ts, UserId, WorkspaceId};
use slakio_core::sanitize::Remote;
use std::borrow::Cow;
use std::collections::HashMap;
use std::time::Instant;

/// A reaction of the user's on one message: its workspace, conversation, time and emoji.
pub(crate) type Key = (WorkspaceId, ConversationId, Ts, EmojiName);

/// What is not settled of the user's reaction on a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mark {
    /// Sent as request `request`, its answer not come: drawn as added (`add`) or removed.
    Pending { add: bool, request: Generation },
    /// Its answer could not say: drawn as `add` says, until a read asked after `since` (the
    /// newest request then) or Slack's live word settles it; `checking` while the read asked to
    /// settle it has not failed.
    Unknown { add: bool, since: Generation, checking: bool },
}

impl Mark {
    fn add(self) -> bool {
        match self {
            Mark::Pending { add, .. } | Mark::Unknown { add, .. } => add,
        }
    }

    /// When it was marked: the request ids say the order.
    fn order(self) -> Generation {
        match self {
            Mark::Pending { request: at, .. } | Mark::Unknown { since: at, .. } => at,
        }
    }
}

/// A reaction sent: its key, and the pane and target it was made from.
#[derive(Clone, Debug)]
struct Sent {
    key: Key,
    pane: PaneId,
    target: Target,
}

/// The reactions of the user's not settled yet, and the requests about them.
#[derive(Clone, Debug, Default)]
pub(crate) struct Reacting {
    marks: HashMap<Key, Mark>,
    /// The reactions on their way, by request.
    sent: HashMap<Generation, Sent>,
    /// The reads asked to settle a mark, by request: the message each one reads.
    rereads: HashMap<Generation, (WorkspaceId, ConversationId, Ts)>,
    /// The last reaction Slack applied in this run, to undo.
    undo: Option<undo::Undo>,
    /// The emoji picker, while it is open ([`super::emoji_pick`]).
    pub(crate) pick: Option<super::emoji_pick::EmojiPick>,
    /// When the `Enter` that picked in the picker came, or the last one dropped since
    /// ([`super::emoji_pick::HELD_ENTER`]).
    pub(crate) picked_enter: Option<std::time::Instant>,
}

/// `me` added (`add`) or removed reaction `name` on a message whose reactions are `list`.
fn react(list: &mut Vec<ShownReaction>, name: &EmojiName, me: &UserId, add: bool) {
    let new = |count, mine, users| ShownReaction { name: Remote::new(name.as_str()).line(), count, mine, users };
    slakio_core::model::react(list, name, (me, true), add, new);
}

impl App {
    /// The reactions of message `m` of `target` as drawn: the confirmed ones with the user's own
    /// not settled yet on top. Chips, their tips and the reactions popup all read this, so a
    /// reaction's number is the same everywhere.
    pub fn drawn_reactions<'a>(&self, target: &Target, m: &'a Shown) -> Cow<'a, [ShownReaction]> {
        let (ws, conversation) = (target.workspace(), target.conversation());
        let mut marks: Vec<(&EmojiName, Mark)> = (self.reacting.marks.iter())
            .filter(|((w, c, ts, _), _)| w == ws && c == conversation && *ts == m.ts)
            .map(|((.., name), mark)| (name, *mark))
            .collect();
        let Some(me) = self.model.me(ws).filter(|_| !marks.is_empty()) else { return Cow::Borrowed(&m.reactions) };
        marks.sort_by_key(|(_, mark)| mark.order());
        let mut list = m.reactions.clone();
        for (name, mark) in marks {
            react(&mut list, name, me, mark.add());
        }
        Cow::Owned(list)
    }

    /// The message at `ts` in pane `pane`, and its reaction drawn `chip`-th, which must still be
    /// `name` (else nothing is sent): the user's own reaction on that emoji added (not theirs) or
    /// removed ([`App::react_to`]). `true` when the screen changed.
    pub fn toggle_reaction(&mut self, pane: PaneId, ts: Ts, (chip, name): (usize, &str), now: Instant) -> bool {
        let Some(p) = self.work.pane(pane) else { return false };
        let Some(m) = self.work.timeline(p).items.iter().find(|m| m.ts == ts) else { return false };
        let Some((name, mine)) = (self.drawn_reactions(&p.target, m).get(chip))
            .filter(|r| r.name.as_str() == name)
            .and_then(|r| Some((EmojiName::parse(r.name.as_str())?, r.mine)))
        else {
            return false;
        };
        self.react_to(pane, ts, name, !mine, now)
    }

    /// Add (`add`) or remove the user's reaction `name` on the message at `ts` of pane `pane`:
    /// sent once, drawn at once. Nothing is sent, and the status line says why, while reactions
    /// may not be sent ([`App::reactions_allowed`]), for a name Slack would not take as the
    /// workspace's ([`sendable`]), or while one on the same message and emoji is on its way or
    /// not settled. `true` when the screen changed.
    pub(crate) fn react_to(&mut self, pane: PaneId, ts: Ts, name: EmojiName, add: bool, now: Instant) -> bool {
        let Some(target) = self.work.pane(pane).map(|p| p.target.clone()) else { return false };
        let key = (target.workspace().clone(), target.conversation().clone(), ts, name);
        self.send_reaction(key, pane, target, add, now)
    }

    /// [`App::react_to`] for `key`, from pane `pane` (showing `target`). Every reaction and undo
    /// goes out here: none from pasted input ([`App::write_is_pasted`]).
    fn send_reaction(&mut self, key: Key, pane: PaneId, target: Target, add: bool, now: Instant) -> bool {
        if !self.reactions_allowed() {
            self.warn(self.writes_off_why(), now);
            return true;
        }
        let ws = key.0.clone();
        // A list cut at its cap may lack the name: Slack decides (an unknown one is refused).
        let customs = &self.images.customs;
        if !sendable(&key.3, |base| customs.has(&ws, base) || customs.truncated(&ws)) {
            self.warn(Msg::ReactUnsendable { emoji: words::emoji(&key.3) }, now);
            return true;
        }
        if let Some(busy) = self.busy(&key) {
            return self.say(busy, now);
        }
        if self.write_is_pasted() {
            return false;
        }
        let (conversation, ts, name) = (key.1.clone(), key.2, key.3.clone());
        let request = self.work.requests.ask(Some(ws), Command::React { conversation, ts, name, add });
        self.reacting.marks.insert(key.clone(), Mark::Pending { add, request });
        self.reacting.sent.insert(request, Sent { key, pane, target });
        true
    }

    /// The user's own reactions on the messages of `page`, read: each counts once for
    /// "Frequently used". Its workspace's list is read from its file (the strip of actions on
    /// its messages shows the quick reactions).
    pub(in crate::app) fn learn_own_reactions(&mut self, page: &slakio_core::backend::Page) {
        let (ws, now) = (page.target.workspace(), self.now_ts().secs());
        self.emoji_use.want(ws);
        for m in &page.messages {
            for r in m.reactions.iter().filter(|r| r.mine) {
                if let Some(name) = EmojiName::parse(r.name.unsanitized()) {
                    self.emoji_use.seen_mine(ws, m.ts, &name, now);
                }
            }
        }
    }

    /// The user's reaction `name` on the message at `ts` of `target` was sent, and Slack's answer
    /// could not say whether it was applied (not settled yet): `Some(checking)`, `checking` while
    /// the read asked to settle it has not failed.
    pub fn reaction_unsure(&self, target: &Target, ts: Ts, name: &str) -> Option<bool> {
        let name = EmojiName::parse(name)?;
        let key = (target.workspace().clone(), target.conversation().clone(), ts, name);
        match self.reacting.marks.get(&key)? {
            Mark::Unknown { checking, .. } => Some(*checking),
            Mark::Pending { .. } => None,
        }
    }

    /// The user's reaction `name` on the message at `ts` of `target` is on its way: sent, its
    /// answer not come.
    pub fn reaction_sending(&self, target: &Target, ts: Ts, name: &str) -> bool {
        let Some(name) = EmojiName::parse(name) else { return false };
        let key = (target.workspace().clone(), target.conversation().clone(), ts, name);
        matches!(self.reacting.marks.get(&key), Some(Mark::Pending { .. }))
    }

    /// Why nothing is sent for `key` now, when its last reaction is on its way or not settled.
    fn busy(&self, key: &Key) -> Option<Label> {
        match self.reacting.marks.get(key)? {
            Mark::Pending { .. } => Some(Label::ReactInFlight),
            Mark::Unknown { .. } => Some(Label::ReactChecking),
        }
    }

    /// Why no reaction may be sent now, in words.
    pub(in crate::app) fn writes_off_why(&self) -> Msg {
        Msg::Label(if !self.backend.is_some_and(|c| c.reactions) {
            Label::FailReadOnly
        } else if self.prefs.writes_env.is_some() {
            Label::ReactOffEnv
        } else if self.prefs.config.reactions != "on" {
            Label::ReactOffSetting
        } else {
            Label::ReactNetOff
        })
    }

    /// Say `label` quietly. `true`: the screen changed.
    fn say(&mut self, label: Label, now: Instant) -> bool {
        self.info(Msg::Label(label), now);
        true
    }

    /// `:react <name>` (`add`) or `:unreact <name>` (`typed`, with or without its colons) on the
    /// selected message of the active pane. One the user has (or has not) reacted with already
    /// is said, and nothing is sent. `:react` alone opens the emoji picker.
    pub(crate) fn react_typed(&mut self, typed: &str, add: bool, now: Instant) {
        let typed = typed.trim().trim_matches(':');
        if typed.is_empty() && add {
            self.open_emoji_pick(now);
            return;
        }
        if typed.is_empty() {
            self.say(Label::ReactUsage, now);
            return;
        }
        let Some(name) = EmojiName::parse(typed) else {
            let emoji = crate::text::clip(&format!(":{}:", Remote::new(typed).line().as_str()), 24);
            self.warn(Msg::ReactUnsendable { emoji }, now);
            return;
        };
        let selected = self.work.active().and_then(|id| {
            let p = self.work.pane(id)?;
            let tl = self.work.timeline(p);
            Some((id, tl.items.get(p.selected_index(tl)?)?))
        });
        let Some((pane, m)) = selected else {
            self.say(Label::StatusNoMessage, now);
            return;
        };
        let ts = m.ts;
        let target = self.work.pane(pane).map(|p| p.target.clone()).expect("the pane is there");
        let mine = (self.drawn_reactions(&target, m).iter())
            .any(|r| r.mine && EmojiName::parse(r.name.as_str()).as_ref() == Some(&name));
        let key = (target.workspace().clone(), target.conversation().clone(), ts, name.clone());
        if let Some(busy) = self.busy(&key) {
            self.say(busy, now);
            return;
        }
        if mine == add {
            let emoji = words::emoji(&name);
            let msg = if add { Msg::ReactAlready { emoji } } else { Msg::ReactNotYours { emoji } };
            self.info(msg, now);
            return;
        }
        self.react_to(pane, ts, name, add, now);
    }
}
