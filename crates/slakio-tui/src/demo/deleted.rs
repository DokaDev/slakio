//! The demo's deletions: the user's own messages only, checked as the Slack backend checks them,
//! in memory (nothing is sent anywhere). Every page read after one shows the message gone, or its
//! placeholder over the replies left.

use super::DemoBackend;
use slakio_core::backend::{
    Basis, Changed, Current, Envelope, Event, FailKind, Generation, Is, Kind, Live, MessageAt, MessageChange,
    NotChanged, Original, WriteOutcome,
};
use slakio_core::model::{ConversationId, Message, System, Target, ThreadSummary, Ts};
use slakio_core::sanitize::Remote;
use std::hash::{DefaultHasher, Hash, Hasher};

/// The messages deleted in this run: where, when written, and the thread each replied in.
#[derive(Default)]
pub(super) struct Deleted(Vec<(ConversationId, Ts, Option<Ts>)>);

impl Deleted {
    /// `messages` of `conversation` as they are by now.
    pub(super) fn show(&self, conversation: &ConversationId, messages: &mut Vec<Message>) {
        if self.0.iter().any(|(c, ..)| c == conversation) {
            *messages = std::mem::take(messages).into_iter().filter_map(|m| self.shown(conversation, m)).collect();
        }
    }

    /// Message `m` as it is by now: its deleted replies not counted; a placeholder when it was
    /// deleted and has replies left, nothing when it has none.
    fn shown(&self, conversation: &ConversationId, mut m: Message) -> Option<Message> {
        let here = || self.0.iter().filter(|(c, ..)| c == conversation);
        let gone = u32::try_from(here().filter(|(_, _, root)| *root == Some(m.ts)).count()).unwrap_or(u32::MAX);
        m.thread = m.thread.and_then(|t| {
            let replies = t.replies.saturating_sub(gone);
            (replies > 0).then_some(ThreadSummary { replies, ..t })
        });
        if !here().any(|(_, ts, _)| *ts == m.ts) {
            return Some(m);
        }
        m.thread?;
        (m.text, m.system) = (Remote::new(""), Some(Box::new(System::Deleted)));
        (m.files, m.reactions, m.edited) = (Vec::new(), Vec::new(), false);
        Some(m)
    }
}

impl DemoBackend {
    /// What a post is settled by ([`super::posted::Kept::recheck`]), as it is by now.
    pub(super) fn recheck(&self, target: Target, oldest: Option<Ts>) -> Event {
        let mut read = self.kept.recheck(&self.world, target, oldest);
        self.deleted.show(read.target.conversation(), &mut read.messages);
        Event::Rechecked(Box::new(read))
    }

    /// The message `at`, told gone first when it is.
    pub(super) fn read_one(&mut self, at: MessageAt) -> Event {
        let read = self.original(at);
        self.tell(read.told());
        Event::Original(Box::new(read))
    }

    /// Carry out `change` (request `request`) when the message is as it was and the user's own.
    pub(super) fn change(&mut self, request: Generation, change: MessageChange) -> Event {
        let MessageChange { at, basis, what } = change;
        let read = self.original(at.clone());
        let allowed = match &read.is {
            Is::Found(current) => current.allows(what, basis).map(|()| current.message.parent),
            Is::Placeholder(_) | Is::Gone => Err(NotChanged::Gone),
        };
        let (outcome, why) = match allowed {
            Ok(thread) => {
                let (seen, ts) = (at.seen(), at.ts());
                let (workspace, conversation) = (seen.workspace().clone(), seen.conversation().clone());
                self.deleted.0.push((conversation.clone(), ts, thread));
                self.tell(Some(Live::Deleted { workspace, conversation, thread, ts }));
                (WriteOutcome::Applied, None)
            }
            Err(why) => {
                self.tell(read.told());
                let detail = "demo deletion".to_string();
                (WriteOutcome::Refused { kind: FailKind::ReadOnly, detail }, Some(why))
            }
        };
        Event::Changed(Box::new(Changed { request, at, what, outcome, why }))
    }

    /// Give `live`, if any, before the answer that follows, as the Slack backend does.
    fn tell(&mut self, live: Option<Live>) {
        let live = live.map(|l| Envelope { generation: Generation::PUSHED, event: Event::Live(Box::new(l)) });
        self.ready.extend(live);
    }

    /// The message `at` as it is by now.
    fn original(&self, at: MessageAt) -> Original {
        let (workspace, conversation) = (at.seen().workspace().clone(), at.seen().conversation().clone());
        let target = match at.thread() {
            Some(thread) => Target::Thread { workspace, conversation, thread },
            None => Target::Conversation { workspace, conversation },
        };
        let is = match self.stored(&target, at.ts()).and_then(|m| self.deleted.shown(target.conversation(), m)) {
            None => Is::Gone,
            Some(m) if m.system.as_deref() == Some(&System::Deleted) => Is::Placeholder(Box::new(m)),
            Some(message) => {
                let own = self.world.me(target.workspace()) == Some(&message.user);
                let kind = if message.system.is_some() { Kind::Other } else { Kind::Plain };
                let mut h = DefaultHasher::new();
                (message.user.as_str(), message.text.unsanitized(), message.edited).hash(&mut h);
                Is::Found(Box::new(Current { message, own, kind, basis: Basis::new(h.finish()) }))
            }
        };
        Original { at, is }
    }

    /// The message at `ts` of `target` as first written, counting the replies the user posted
    /// under it: the world's, or one the user posted.
    fn stored(&self, target: &Target, ts: Ts) -> Option<Message> {
        let conversation = target.conversation();
        let known = self.world.snapshot().conversations.iter();
        known.into_iter().find(|c| c.id == *conversation && c.workspace == *target.workspace())?;
        // A thread's own message was posted to the conversation.
        let kept_in = match target {
            Target::Thread { workspace, thread, .. } if *thread == ts => {
                Target::Conversation { workspace: workspace.clone(), conversation: conversation.clone() }
            }
            _ => target.clone(),
        };
        let of_world = match target {
            Target::Thread { thread, .. } => {
                let (all, _) = self.world.thread(conversation, *thread, None, usize::MAX).unwrap_or_default();
                all.into_iter()
                    .find(|m| m.ts == ts)
                    .map(|m| Message { parent: Some(*thread).filter(|t| *t != ts), ..m })
            }
            Target::Conversation { .. } => {
                self.world.index_of(conversation, ts).and_then(|i| self.world.message(conversation, i))
            }
        };
        let mut m = of_world.or_else(|| self.kept.find(&kept_in, ts))?;
        self.kept.count_replies(conversation, &mut m);
        Some(m)
    }
}
