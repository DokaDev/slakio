//! The people a conversation's loaded messages mention, and those who reacted to them: they are
//! offered too. Slack sends their ids only, so the first `@` that may open the list where some are
//! not known in this run, also when there is nobody to list yet, asks Slack who they are
//! ([`Command::Names`], by id: nobody is searched for, and no list of members is read). It is
//! asked **once per conversation and run**, its threads counted with it, [`NAMES_MAX`] people at
//! most, the ones no name is known of first, then those only an earlier run named, the newest
//! first. The conversation is marked when it is asked, whatever comes of it. Nothing waits for the
//! answer, and the list open meanwhile stays as it is: whom it names join at the next `@`, or at
//! once where it found no one ([`App::mention_fill`]).

use super::rank::offered;
use crate::app::App;
use crate::app::pane::Shown;
use crate::mrkdwn::{Block, Piece};
use slakio_core::backend::{Command, Generation, NAMES_MAX};
use slakio_core::model::{ConversationId, Target, Ts, User, UserId, WorkspaceId};
use slakio_core::outgoing::Mentionable;
use std::collections::HashMap;

/// The conversations whose people Slack was asked for, each with its request.
pub(super) type Asked = HashMap<(WorkspaceId, ConversationId), Generation>;

/// The ids of whom `m` mentions, and of who reacted to it.
pub(super) fn named_by(m: &Shown) -> impl Iterator<Item = &str> {
    let pieces = m.body.iter().flat_map(|b| match b {
        Block::Line { pieces, .. } => pieces.as_slice(),
        Block::Code(_) => &[],
    });
    let mentioned = pieces.filter_map(|p| match p {
        Piece::User { id, .. } => Some(id.as_str()),
        _ => None,
    });
    mentioned.chain(m.reactions.iter().flat_map(|r| &r.users).map(UserId::as_str))
}

impl App {
    /// An `@` that may open the list was typed in the composer of `target`: Slack is asked who the
    /// people its conversation's loaded messages name by id are, unless it was already in this run.
    pub(super) fn mention_ask_names(&mut self, target: &Target) {
        let (ws, conversation) = (target.workspace(), target.conversation());
        let place = (ws.clone(), conversation.clone());
        if self.mentions.asked.contains_key(&place) || self.model.net.off || !self.model.is_fresh(ws) {
            return;
        }
        let loaded = (self.work.timelines.iter())
            .filter(|(t, _)| t.workspace() == ws && t.conversation() == conversation)
            .flat_map(|(_, tl)| &tl.items);
        // Each once, by the newest message that names them.
        let mut newest: HashMap<&str, Ts> = HashMap::new();
        for m in loaded {
            for id in named_by(m).chain([m.user.as_str()]) {
                let at = newest.entry(id).or_insert(m.ts);
                *at = m.ts.max(*at);
            }
        }
        let me = self.model.me(ws);
        let mut who: Vec<(bool, Ts, Mentionable)> = (newest.into_iter())
            .filter_map(|(id, at)| Some((at, Mentionable::new(&UserId::new(id))?)))
            .filter(|(_, who)| offered(who.id(), me) && !self.model.knows(ws, who.id()))
            .map(|(at, who)| (self.model.kept(ws, who.id()).is_none(), at, who))
            .collect();
        if who.is_empty() {
            return;
        }
        who.sort_by(|a, b| (b.0, b.1).cmp(&(a.0, a.1)).then_with(|| a.2.id().as_str().cmp(b.2.id().as_str())));
        who.truncate(NAMES_MAX);
        let who = who.into_iter().map(|(.., who)| who).collect();
        let id = self.work.requests.ask(Some(place.0.clone()), Command::Names { who });
        self.mentions.asked.insert(place, id);
    }

    /// Request `id` was answered with `users`: known from now on, like the people of a page.
    /// `true` when the screen may show one.
    pub(in crate::app) fn mention_names_answered(&mut self, id: Generation, users: &[User]) -> bool {
        let asked = self.mentions.asked.iter().find(|(_, asked)| **asked == id);
        let Some(ws) = asked.map(|((ws, _), _)| ws.clone()) else { return false };
        self.model.add_users(&ws, users);
        self.mention_fill();
        !users.is_empty()
    }
}
