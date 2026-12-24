//! The demo's posts: each kept in memory the moment it is asked (nothing is sent anywhere) and
//! answered as applied, with its place, at once; then its copy comes as Slack's live copy of a
//! message posted would, so it stands in place like in a real workspace. Every page read after
//! it shows it, and its thread's own message counts a reply. A reply names its thread; one sent to
//! its conversation too shows there as well (as a message of its own, never a thread's), as Slack
//! shows one.

use slakio_core::backend::{
    Envelope, Event, FailKind, Generation, Live, Page, Post, Posted, RECHECK_LIMIT, RECHECK_PAGES, Rechecked,
    WriteOutcome,
};
use slakio_core::model::{ConversationId, Message, Target, ThreadSummary, Ts};
use slakio_core::sanitize::Remote;
use slakio_world::World;

/// One second, in a [`Ts`]'s microseconds.
const SECOND: u64 = 1_000_000;

/// The messages the user posted in this run, in the order asked, each with where it went (and,
/// for a reply, whether it went to its conversation too).
#[derive(Default)]
pub(super) struct Kept {
    messages: Vec<(Target, Message, bool)>,
    /// The one kept by the post just answered, whose live copy has not come yet.
    fresh: Option<usize>,
}

impl Kept {
    /// Keep `post` (request `request`) when its conversation is one of the world's, in the
    /// workspace it names, and a reply's thread's own message is there (the world's, or one
    /// kept): applied, written by the user a second after the newest message of its conversation
    /// and thread. Anything else is refused as Slack refuses a conversation it does not know; a
    /// conversation's message asked to go to the conversation too, as the Slack backend refuses
    /// it.
    pub(super) fn post(&mut self, world: &World, request: Generation, post: Post) -> Posted {
        let Post { target, text, client, also_channel } = post;
        if also_channel && matches!(target, Target::Conversation { .. }) {
            let outcome = WriteOutcome::Refused { kind: FailKind::ReadOnly, detail: "demo post".to_string() };
            return Posted { request, target, client, outcome, ts: None };
        }
        let known = world.snapshot().conversations.iter().find(|c| c.id == *target.conversation());
        let me = known.filter(|c| c.workspace == *target.workspace()).and_then(|c| world.me(&c.workspace));
        let root = match &target {
            Target::Thread { conversation, thread, .. } => self.has_root(world, conversation, *thread),
            Target::Conversation { .. } => true,
        };
        let Some(me) = me.filter(|_| root).cloned() else {
            let kind = FailKind::Api { code: "channel_not_found".to_string() };
            let outcome = WriteOutcome::Refused { kind, detail: "demo post".to_string() };
            return Posted { request, target, client, outcome, ts: None };
        };
        let ts = Ts(self.newest(world, &target).0 + SECOND);
        let parent = match &target {
            Target::Thread { thread, .. } => Some(*thread),
            Target::Conversation { .. } => None,
        };
        let message = Message {
            ts,
            user: me,
            text: Remote::new(text.wire()),
            thread: None,
            reactions: Vec::new(),
            edited: false,
            files: Vec::new(),
            emoji_pictures: Vec::new(),
            system: None,
            client_msg_id: Some(client),
            parent,
        };
        self.fresh = Some(self.messages.len());
        self.messages.push((target.clone(), message, also_channel));
        Posted { request, target, client, outcome: WriteOutcome::Applied, ts: Some(ts) }
    }

    /// The live copy of the message the post just answered kept, as Slack pushes one (no
    /// request asked for it); once.
    pub(super) fn live_copy(&mut self) -> Option<Envelope> {
        let (target, message, broadcast) = self.messages.get(self.fresh.take()?)?.clone();
        let (workspace, conversation) = (target.workspace().clone(), target.conversation().clone());
        let thread = match target {
            Target::Thread { thread, .. } => Some(thread),
            Target::Conversation { .. } => None,
        };
        let live = Live::Message {
            workspace,
            conversation,
            thread,
            broadcast,
            changed: false,
            mention: false,
            message,
            users: Vec::new(),
        };
        Some(Envelope { generation: Generation::PUSHED, event: Event::Live(Box::new(live)) })
    }

    /// The message at `thread` of `conversation` is there to reply under: the world's, or one
    /// kept in the conversation itself.
    fn has_root(&self, world: &World, conversation: &ConversationId, thread: Ts) -> bool {
        world.index_of(conversation, thread).is_some()
            || self.messages.iter().any(|(t, m, _)| {
                matches!(t, Target::Conversation { conversation: c, .. } if c == conversation) && m.ts == thread
            })
    }

    /// The newest message's time of `target`'s conversation (the world's and those kept in it,
    /// replies too) and, for a thread, of the thread.
    fn newest(&self, world: &World, target: &Target) -> Ts {
        let conversation = target.conversation();
        let world_newest = world.history(conversation, None, 1).0.last().map(|m| m.ts);
        let thread_newest = match target {
            Target::Thread { thread, .. } => {
                world.thread(conversation, *thread, None, 1).and_then(|(m, _)| m.last().map(|m| m.ts))
            }
            Target::Conversation { .. } => None,
        };
        let kept = self.messages.iter().filter(|(t, ..)| t.conversation() == conversation).map(|(_, m, _)| m.ts);
        kept.chain(world_newest).chain(thread_newest).max().unwrap_or_default()
    }

    /// `page` with the messages kept for its target among those it holds: from its oldest on
    /// (every one when it starts with the first), older than `upper`, none on a page whose
    /// newest are not the target's newest (those kept are newer than any of the world's); and
    /// each message under which replies were kept counts them.
    pub(super) fn show(&self, page: &mut Page, upper: Ts) {
        let lower = match page.messages.first() {
            Some(m) => m.ts,
            None if page.complete => Ts(0),
            None => upper,
        };
        let upper = if page.cut { lower } else { upper };
        let kept =
            self.messages.iter().filter(|(t, m, also)| shows(t, *also, &page.target) && (lower..upper).contains(&m.ts));
        page.messages.extend(kept.map(|(_, m, _)| m.clone()));
        page.messages.sort_by_key(|m| m.ts);
        let conversation = page.target.conversation().clone();
        for m in &mut page.messages {
            self.count_replies(&conversation, m);
        }
    }

    /// The message kept at `ts` that is read in `target`.
    pub(super) fn find(&self, target: &Target, ts: Ts) -> Option<Message> {
        self.messages.iter().find(|(t, m, also)| m.ts == ts && shows(t, *also, target)).map(|(_, m, _)| m.clone())
    }

    /// The replies kept under `m` (of `conversation`) counted on its thread.
    pub(super) fn count_replies(&self, conversation: &ConversationId, m: &mut Message) {
        let under = |t: &Target| match t {
            Target::Thread { conversation: c, thread, .. } => c == conversation && *thread == m.ts,
            Target::Conversation { .. } => false,
        };
        let replies: Vec<Ts> = self.messages.iter().filter(|(t, ..)| under(t)).map(|(_, r, _)| r.ts).collect();
        let Some(last) = replies.iter().max().copied() else { return };
        let summary = m.thread.get_or_insert(ThreadSummary { replies: 0, last_reply: last });
        summary.replies += replies.len() as u32;
        summary.last_reply = summary.last_reply.max(last);
    }

    /// What `target` holds from `oldest` on (its newest without one), the world's and those
    /// kept, a thread's own message left out, oldest first: at most what a recheck reads (the
    /// newest of them), and it covers `oldest` when nothing newer than that was left out.
    pub(super) fn recheck(&self, world: &World, target: Target, oldest: Option<Ts>) -> Rechecked {
        let most = RECHECK_LIMIT as usize * if oldest.is_some() { RECHECK_PAGES } else { 1 };
        let from = oldest.unwrap_or_default();
        let mut messages: Vec<Message> = match &target {
            Target::Conversation { conversation, .. } => {
                let count = world.message_count(conversation);
                let first = world.first_at_or_after(conversation, from).max(count.saturating_sub(most + 1));
                (first..count).filter_map(|i| world.message(conversation, i)).collect()
            }
            Target::Thread { conversation, thread, .. } => world
                .thread(conversation, *thread, None, usize::MAX)
                .map(|(all, _)| all.into_iter().filter(|m| m.ts != *thread && m.ts >= from).collect())
                .unwrap_or_default(),
        };
        let kept = self.messages.iter().filter(|(t, m, also)| shows(t, *also, &target) && m.ts >= from);
        messages.extend(kept.map(|(_, m, _)| m.clone()));
        messages.sort_by_key(|m| m.ts);
        let covers = oldest.is_some() && messages.len() <= most;
        messages.drain(..messages.len().saturating_sub(most));
        Rechecked { target, messages, covers }
    }
}

/// A message kept for `kept` (`also`: a reply sent to its conversation too) is read in `target`:
/// its own place, and the conversation of a reply that went there too.
fn shows(kept: &Target, also: bool, target: &Target) -> bool {
    kept == target
        || also
            && matches!(target, Target::Conversation { .. })
            && kept.workspace() == target.workspace()
            && kept.conversation() == target.conversation()
}
