//! The actions on a message, in one table ([`MESSAGE_ACTIONS`], in the order the menu and the
//! strip show them). Each names an [`Action`] of the registry (its id and label are the
//! registry's) and adds when it is offered: an action is offered for a message when its
//! `enabled` holds there and, for one that writes, while writes are allowed
//! ([`App::reactions_allowed`]). What is not offered is hidden, never greyed: the which-key popup of
//! `m`, the menu (`m m`, a right-click, [`menu`]), the palette and the help read the same rule.
//!
//! Quick reactions (`m 1` to `m 3`, never bare digits) are the three emoji the user reacts with
//! most in the message's workspace; they react as a chip click does ([`App::react_to`]). Copy
//! link (`c`) builds the message's link from its workspace's address
//! ([`crate::permalink::build`]), with no request, and copies it as `y` copies text. Reply in
//! thread (`m r`) sends nothing either, but is offered only where a reply could be sent
//! ([`App::may_send`]), as send again is.
//!
//! The row of a message sent from here and not settled yet offers its own table instead
//! ([`super::sending::actions::ECHO_ACTIONS`]), by the same rules (its sending one only while
//! messages may be sent).

use super::deleting::State;
use super::sending::actions::{ECHO_ACTIONS, EchoKind};
use super::{App, Effect};
use crate::action::{Action, PaneAction};
use crate::keymap::KeyChord;
use crate::keymap::guide::{Next, What};
use slakio_core::emoji_name::EmojiName;
use slakio_core::i18n::{Label, Msg};
use slakio_core::layout::PaneId;
use slakio_core::model::{Target, Ts, WorkspaceId};
use std::time::Instant;

pub mod menu;
#[cfg(test)]
mod tests;

/// How many quick reactions a message offers.
pub const QUICK: usize = 3;

/// What decides which actions a message offers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ActionCtx {
    /// A reaction may be sent now ([`App::reactions_allowed`]).
    pub writes: bool,
    /// The message is in a thread's pane.
    pub thread_pane: bool,
    /// The message has reactions (as drawn).
    pub reactions: bool,
    /// The message has links.
    pub links: bool,
    /// The message shares files.
    pub files: bool,
    /// The message has replies.
    pub thread: bool,
    /// Its workspace's address is known (a link can be built).
    pub host: bool,
    /// The last reaction may be undone.
    pub undo: bool,
    /// It is one of Slack's notices (someone joined, the topic was set): nobody wrote it, so it
    /// takes no reaction.
    pub notice: bool,
    /// It is the row of a message sent from here, not settled yet: what is known of it (its
    /// `writes`: a message may be sent now).
    pub echo: Option<EchoKind>,
    /// A message may be sent to its conversation now ([`App::may_send`]): a reply could be.
    pub post: bool,
    /// The user wrote it.
    pub own: bool,
    /// It was asked to be deleted: what is known of that.
    pub deletion: Option<State>,
}

/// One action on a message.
#[derive(Clone, Copy, Debug)]
pub struct MessageAction {
    pub action: Action,
    /// Its key after `m`, in key map notation.
    pub key: &'static str,
    /// Its key alone on the selected message, if it has one.
    pub direct: Option<&'static str>,
    /// What the strip draws for it, icons on and off (empty: drawn otherwise, or not at all).
    pub glyph: &'static str,
    pub ascii: &'static str,
    /// It sends something to Slack.
    pub write: bool,
    /// The strip shows it.
    pub strip: bool,
    /// The message offers it (writes aside).
    pub enabled: fn(&ActionCtx) -> bool,
}

impl MessageAction {
    pub(crate) const fn read(action: PaneAction, key: &'static str, direct: Option<&'static str>) -> Self {
        let enabled: fn(&ActionCtx) -> bool = always;
        Self { action: Action::Pane(action), key, direct, glyph: "", ascii: "", write: false, strip: false, enabled }
    }

    pub(crate) const fn writes(mut self) -> Self {
        self.write = true;
        self
    }

    const fn strip(mut self, glyph: &'static str, ascii: &'static str) -> Self {
        (self.glyph, self.ascii, self.strip) = (glyph, ascii, true);
        self
    }

    pub(crate) const fn when(mut self, enabled: fn(&ActionCtx) -> bool) -> Self {
        self.enabled = enabled;
        self
    }
}

fn always(_: &ActionCtx) -> bool {
    true
}

fn main_pane(c: &ActionCtx) -> bool {
    !c.thread_pane
}

fn has_host(c: &ActionCtx) -> bool {
    c.host
}

fn has_reactions(c: &ActionCtx) -> bool {
    c.reactions
}

fn has_links(c: &ActionCtx) -> bool {
    c.links
}

fn has_files(c: &ActionCtx) -> bool {
    c.files
}

fn can_undo(c: &ActionCtx) -> bool {
    c.undo
}

fn reactable(c: &ActionCtx) -> bool {
    !c.notice
}

/// A reply could be sent to its thread: a message of the main pane (a thread has no threads of
/// its own), not one of Slack's notices, where a message may be sent now.
fn replyable(c: &ActionCtx) -> bool {
    c.post && !c.notice && !c.thread_pane
}

/// It may be deleted: the user's own, no notice, where a message may be sent now, and no deletion
/// of it is on its way.
fn deletable(c: &ActionCtx) -> bool {
    c.own && c.post && !c.notice && c.deletion != Some(State::UnderWay)
}

/// Whether it was deleted is not known, or it was still there, and no read of it is on its way.
fn deletion_checkable(c: &ActionCtx) -> bool {
    c.deletion.is_some_and(State::idle)
}

/// The menu itself (`m m`).
pub const MENU: Action = Action::Pane(PaneAction::MessageMenu);

/// Every action on a message, in the order the menu and the strip show them.
pub const MESSAGE_ACTIONS: &[MessageAction] = &[
    MessageAction::read(PaneAction::QuickReact(1), "1", None).writes().strip("", "").when(reactable),
    MessageAction::read(PaneAction::QuickReact(2), "2", None).writes().strip("", "").when(reactable),
    MessageAction::read(PaneAction::QuickReact(3), "3", None).writes().strip("", "").when(reactable),
    MessageAction::read(PaneAction::EmojiPick, "e", Some("e")).writes().strip("[+]", "[+]").when(reactable),
    MessageAction::read(PaneAction::OpenThread, "enter", Some("enter")).strip("\u{21B3}", ">").when(main_pane),
    MessageAction::read(PaneAction::ReplyInThread, "r", None).when(replyable),
    MessageAction::read(PaneAction::CopyLink, "c", Some("c")).when(has_host),
    MessageAction::read(PaneAction::Copy, "y", Some("y")),
    MessageAction::read(PaneAction::Reactions, "w", Some("w")).when(has_reactions),
    MessageAction::read(PaneAction::OpenLink, "o", Some("o")).when(has_links),
    MessageAction::read(PaneAction::Files, "f", Some("f")).when(has_files),
    MessageAction::read(PaneAction::UndoReaction, "u", Some("u")).writes().when(can_undo),
    // It only asks, so it is no write of its own; never on the strip, where one click runs.
    MessageAction::read(PaneAction::Delete, "d", None).when(deletable),
    MessageAction::read(PaneAction::CheckAgain, "l", None).when(deletion_checkable),
    MessageAction::read(PaneAction::MessageMenu, "m", None).strip("\u{22EF}", "..."),
];

/// The tables' entry of `action`, if it is an action on a message (or on the row of one sent
/// from here).
pub fn message_action(action: Action) -> Option<&'static MessageAction> {
    MESSAGE_ACTIONS.iter().chain(ECHO_ACTIONS).find(|m| m.action == action)
}

/// What `action` is called on a message, or on the row of one sent from here (`echo`), where
/// deleting only drops the row.
pub(crate) fn label_on(action: Action, echo: bool) -> Label {
    match action {
        Action::Pane(PaneAction::Delete) if echo => Label::ActionPaneDiscardUnsent,
        a => crate::action::spec(a).label,
    }
}

/// The actions a message with `ctx` offers (the row of one sent from here: its own), in the
/// table's order.
pub fn offered(ctx: ActionCtx) -> impl Iterator<Item = &'static MessageAction> {
    let table = if ctx.echo.is_some() { ECHO_ACTIONS } else { MESSAGE_ACTIONS };
    table.iter().filter(move |a| (a.enabled)(&ctx) && (!a.write || ctx.writes))
}

impl App {
    /// The selected message of the active pane: its pane, and its index in the pane's timeline.
    fn selected_message(&self) -> Option<(PaneId, usize)> {
        let id = self.work.active()?;
        let p = self.work.pane(id)?;
        Some((id, p.selected_index(self.work.timeline(p))?))
    }

    /// What decides the actions the message at `ts` of pane `pane` offers; `None` when it is
    /// not there.
    pub(crate) fn action_ctx_of(&self, pane: PaneId, ts: Ts) -> Option<ActionCtx> {
        self.action_ctx_in(self.work.pane(pane)?, ts)
    }

    /// [`App::action_ctx_of`] for pane `p`.
    pub(crate) fn action_ctx_in(&self, p: &super::pane::Pane, ts: Ts) -> Option<ActionCtx> {
        let m = self.work.timeline(p).items.iter().find(|m| m.ts == ts)?;
        Some(ActionCtx {
            writes: self.reactions_allowed(),
            thread_pane: p.is_thread(),
            reactions: !self.drawn_reactions(&p.target, m).is_empty(),
            links: !super::links::links_of(&m.body).is_empty(),
            files: !m.files.is_empty(),
            thread: m.thread.is_some(),
            host: self.host_of(p.target.workspace()).is_some(),
            undo: self.undo_offered(),
            notice: m.system.is_some(),
            echo: None,
            post: self.may_send(&p.target).is_ok(),
            own: m.own,
            deletion: self.deletion(&p.target, m.ts),
        })
    }

    /// [`App::action_ctx_of`] for the selected message of the active pane (or the row of one
    /// sent from here, when that is selected).
    pub(crate) fn action_ctx(&self) -> Option<ActionCtx> {
        if let Some((_, e)) = self.echo_selected() {
            return Some(self.echo_ctx(e));
        }
        let (pane, i) = self.selected_message()?;
        let p = self.work.pane(pane)?;
        self.action_ctx_of(pane, self.work.timeline(p).items.get(i)?.ts)
    }

    /// The address of workspace `ws` (`acme.slack.com`), when it is known.
    fn host_of(&self, ws: &WorkspaceId) -> Option<&str> {
        self.jumps.hosts.iter().find(|(w, h)| w == ws && !h.is_empty()).map(|(_, h)| h.as_str())
    }

    /// The palette and the help offer `action`: one that writes only while writes of its kind
    /// are allowed ([`App::write_open`]), the undo only while there is one, copy link only where
    /// the address of the active pane's workspace is known, reply in thread and delete only where
    /// the selected message (or row) offers it.
    pub(crate) fn action_offered(&self, action: Action) -> bool {
        // Dropping a row sends nothing: offered whatever may be sent.
        if action == Action::Pane(PaneAction::Delete) {
            return self.selected_offers(action);
        }
        if !self.write_open(action) {
            return false;
        }
        match action {
            Action::Pane(PaneAction::UndoReaction) => self.undo_offered(),
            Action::Pane(PaneAction::CopyLink) => {
                let ws = self.work.active().and_then(|id| self.work.pane(id)).map(|p| p.target.workspace());
                ws.is_some_and(|ws| self.host_of(ws).is_some())
            }
            Action::Pane(PaneAction::ReplyInThread) => self.selected_offers(action),
            _ => true,
        }
    }

    /// The selected message (or row) of the active pane offers `action` ([`offered`]).
    fn selected_offers(&self, action: Action) -> bool {
        self.action_ctx().is_some_and(|c| offered(c).any(|a| a.action == action))
    }

    /// What `action` is called on what is selected ([`label_on`]).
    pub(crate) fn action_label(&self, action: Action) -> Label {
        label_on(action, self.echo_selected().is_some())
    }

    /// `m r`: the selected message's thread opened, or the pane that shows it focused (in any
    /// tab), and its composer written in; nothing is sent. Only where it is offered, else
    /// nothing: on the row of a message not settled yet, writing would take the main pane's
    /// composer.
    pub(in crate::app) fn reply_in_thread(&mut self, now: Instant) {
        if !self.selected_offers(Action::Pane(PaneAction::ReplyInThread)) {
            return;
        }
        if let Some(id) = self.work.open_thread() {
            self.set_focus(super::Focus::on(id));
            self.write(now);
        }
    }

    /// The quick reactions of workspace `ws`: the emoji names its user reacts with most, from
    /// what is held (the strip, the guide and the menu never ask for the workspace's own emoji
    /// list nor for a picture).
    pub fn quick_reactions(&self, ws: &WorkspaceId) -> Vec<String> {
        self.frequent_emoji_held(ws, QUICK)
    }

    /// The quick reactions of message `ts` of pane `p` in the order the user sees them: as kept
    /// since the strip, the guide or the menu first showed them on it, else the workspace's now
    /// (kept from then on, until they show on another message). The strip, the guide, the menu
    /// and `m 1` to `m 3` all read this, so a key sends what was shown.
    pub(crate) fn quick_for(&self, p: &super::pane::Pane, ts: Ts) -> Vec<String> {
        let mut kept = p.strip.borrow_mut();
        match kept.as_ref() {
            Some((on, names)) if *on == ts => names.clone(),
            _ => {
                let names = self.quick_reactions(p.target.workspace());
                *kept = Some((ts, names.clone()));
                names
            }
        }
    }

    /// The quick reactions of the selected message of the active pane as drawn
    /// ([`App::quick_for`]): each emoji, or `:name:` for one with no glyph (a workspace's own).
    pub fn quick_reactions_drawn(&self) -> Vec<String> {
        let Some((pane, i)) = self.selected_message() else { return Vec::new() };
        let Some(p) = self.work.pane(pane) else { return Vec::new() };
        self.quick_for(p, self.work.timeline(p).items[i].ts).iter().map(|n| drawn_emoji(n)).collect()
    }

    /// The keys that may follow `pending` (the which-key popup's), with the actions on the
    /// selected message the message does not offer left out ([`offered`]).
    pub fn guide_offered(&self, next: Vec<Next>) -> Vec<Next> {
        let offers: Vec<Action> = self.action_ctx().map(|c| offered(c).map(|a| a.action).collect()).unwrap_or_default();
        next.into_iter()
            .filter(|n| match n.what {
                What::Action(a) => message_action(a).is_none() || offers.contains(&a),
                What::QuickReactions => offers.contains(&Action::Pane(PaneAction::QuickReact(1))),
                _ => true,
            })
            .collect()
    }

    /// Workspace `ws`'s quick reactions will be needed (`m` typed): its emoji file is read.
    pub(in crate::app) fn want_quick_reactions(&mut self) {
        if let Some(ws) = self.work.active().and_then(|id| self.work.pane(id)).map(|p| p.target.workspace().clone()) {
            self.emoji_use.want(&ws);
        }
    }

    /// `m 1` to `m 3`: the selected message gets the user's `n`-th quick reaction, or loses it
    /// when it is theirs already, as a click on its chip does; one of Slack's notices gets none.
    pub(in crate::app) fn quick_react(&mut self, n: u8, now: Instant) {
        let Some((pane, i)) = self.selected_message() else {
            return self.info(Msg::Label(Label::StatusNoMessage), now);
        };
        if self.action_ctx().is_some_and(|c| c.notice) {
            return;
        }
        let Some(p) = self.work.pane(pane) else { return };
        let (ws, ts) = (p.target.workspace().clone(), self.work.timeline(p).items[i].ts);
        self.emoji_use.want(&ws);
        let Some(p) = self.work.pane(pane) else { return };
        let names = self.quick_for(p, ts);
        if let Some(name) = names.get(usize::from(n).wrapping_sub(1)) {
            self.react_named(pane, ts, name, now);
        }
    }

    /// React to the message at `ts` of pane `pane` with emoji `name`, or take the user's own
    /// reaction on it back ([`App::react_to`]: the same guards and budget as a chip).
    pub(in crate::app) fn react_named(&mut self, pane: PaneId, ts: Ts, name: &str, now: Instant) {
        let Some(name) = EmojiName::parse(name) else { return };
        let Some(p) = self.work.pane(pane) else { return };
        let Some(m) = self.work.timeline(p).items.iter().find(|m| m.ts == ts) else { return };
        let mine = (self.drawn_reactions(&p.target, m).iter())
            .any(|r| r.mine && EmojiName::parse(r.name.as_str()).is_some_and(|r| r == name));
        self.react_to(pane, ts, name, !mine, now);
    }

    /// `c`: a link to the selected message on the clipboard, built from its workspace's address;
    /// with none known, the status line says so.
    pub(in crate::app) fn copy_link(&mut self, now: Instant) {
        let Some((pane, i)) = self.selected_message() else {
            return self.info(Msg::Label(Label::StatusNoMessage), now);
        };
        let Some(p) = self.work.pane(pane) else { return };
        let ts = self.work.timeline(p).items[i].ts;
        let Some(host) = self.host_of(p.target.workspace()) else {
            return self.info(Msg::Label(Label::StatusNoLinkHost), now);
        };
        let thread = match &p.target {
            Target::Thread { thread, .. } => Some(*thread),
            Target::Conversation { .. } => None,
        };
        let url = crate::permalink::build(host, p.target.conversation().as_str(), ts, thread);
        self.effects.push(Effect::Copy(url));
        self.info(Msg::Label(Label::StatusLinkCopied), now);
    }
}

/// `keys` is `m` and one more key: an action on a message under the `m` prefix.
pub(crate) fn m_alias(keys: &[KeyChord]) -> bool {
    matches!(keys, [m, _] if *m == KeyChord::char('m'))
}

/// Leave out of `keys` (the sequences that run one action) its `m` ones when it has a key of
/// its own: the help and the palette show that one (the `m` popup lists the others).
pub(crate) fn drop_m_aliases(keys: &mut Vec<Vec<KeyChord>>) {
    if keys.iter().any(|k| k.len() == 1) {
        keys.retain(|k| !m_alias(k));
    }
}

/// Emoji `name` as drawn: its glyph, else `:name:`.
pub fn drawn_emoji(name: &str) -> String {
    crate::emoji::get(name).map_or_else(|| format!(":{name}:"), str::to_string)
}
