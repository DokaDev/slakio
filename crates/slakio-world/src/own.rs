//! What the demo says of the user's own self and the people's statuses: each workspace's own DM
//! (the user's notes, last of its direct messages) and the status of the user and of the first
//! two people (a standard emoji and one of the workspace's own).

use crate::{Plan, World};
use slakio_core::model::{ConversationId, ConversationKind, Message, Reaction, SectionKind, Status, UserId};

/// Workspace A's own DM, whose newest message is the user's [`NOTE`].
const NOTE_DM: &str = "DDEMOA0000";
/// The user's note: two of the workspace's own emoji, in words no other message of the demo has.
const NOTE: &str = ":party-blob: Celebrated the launch :ship-it:";
const DAY: u64 = 86_400;

/// The status of person `i` of a workspace (the user's own: `None`).
pub(crate) fn status_of(i: Option<usize>) -> Option<Status> {
    let (emoji, text) = match i {
        None => ("tada", "Shipping"),
        Some(0) => ("palm_tree", "On holiday"),
        Some(1) => ("party-blob", "Celebrating"),
        Some(_) => return None,
    };
    Some(Status { emoji: emoji.into(), text: text.into(), expires: None })
}

/// Each workspace's own DM, with nothing unread in it. Added once every workspace is built, so
/// no other conversation's id (and so none of its messages) moves.
pub(crate) fn add_dms(w: &mut World) {
    for ws in w.snapshot.workspaces.clone() {
        let dms = w.snapshot.sections.iter().find(|s| s.workspace == ws.id && s.kind == SectionKind::DirectMessages);
        let Some(section) = dms.map(|s| s.id.clone()) else { continue };
        let Some(me) = w.snapshot.users.iter().find(|u| u.workspace == ws.id && u.id == ws.me) else { continue };
        let name = me.display_name.clone();
        let id = ConversationId::new(format!("DDEMO{}0000", &ws.id.as_str()[5..]));
        let kind = ConversationKind::Dm { user: ws.me.clone() };
        w.add_conversation(&ws.id, id, kind, name, &section, vec![ws.me.clone()]);
        if let Some(own) = w.snapshot.conversations.last_mut() {
            (own.unread, own.mentions) = (0, 0);
        }
    }
}

/// Person 0 of each workspace's status ends at 23:30 UTC a week after the day of the snapshot
/// (so it holds on the world's own clock, and a tip says until when).
pub(crate) fn expire(w: &mut World) {
    end_after(w, w.snapshot.taken.0 / 1_000_000);
}

impl World {
    /// The world of a run whose clock reads `now` (seconds since the epoch): person 0's status
    /// ends a week after the day of `now` instead, so it holds on any date the demo runs, with
    /// an end. The world's own clock and everything else stay as [`World::new`] made them.
    pub fn end_statuses_after(&mut self, now: u64) {
        end_after(self, now);
    }
}

/// Person 0 of each workspace's status ends at 23:30 UTC a week after the day of `now`.
fn end_after(w: &mut World, now: u64) {
    let end = (now / DAY + 7) * DAY + 23 * 3_600 + 30 * 60;
    let first: Vec<UserId> =
        w.snapshot.workspaces.iter().map(|ws| UserId::new(format!("UDEMO{}001", &ws.id.as_str()[5..]))).collect();
    for u in w.snapshot.users.iter_mut().filter(|u| first.contains(&u.id)) {
        if let Some(s) = u.status.as_mut() {
            s.expires = Some(end);
        }
    }
}

/// The newest message of workspace A's own DM becomes the user's [`NOTE`], with reactions of
/// the user and four people, and one of a person alone (only its words and reactions change).
pub(crate) fn note(plan: &Plan, conversation: &ConversationId, index: usize, m: &mut Message) {
    if conversation.as_str() != NOTE_DM || index + 1 != plan.count {
        return;
    }
    let person = |i: usize| UserId::new(format!("UDEMOA{i:03}"));
    let mut all = vec![m.user.clone()];
    all.extend((1..=4).map(person));
    m.text = NOTE.into();
    m.reactions = vec![
        Reaction { name: "tada".into(), count: 5, mine: true, users: all },
        Reaction { name: "party-blob".into(), count: 1, mine: false, users: vec![person(1)] },
    ];
}
