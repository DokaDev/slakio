use super::*;
use slakio_core::model::{ConversationId, Ts, WorkspaceId};

fn thread(team: &str, root: u64) -> Target {
    Target::Thread { workspace: WorkspaceId::new(team), conversation: ConversationId::new("C1"), thread: Ts(root) }
}

#[test]
fn a_draft_that_goes_takes_its_also_send_with_it_and_one_kept_keeps_it() {
    let mut d = DraftStore::default();
    let (empty, written, elsewhere) = (thread("T1", 1), thread("T1", 2), thread("T2", 1));
    for t in [&empty, &written, &elsewhere] {
        assert!(d.toggle_also_channel(t));
    }
    d.entry(&written).insert("kept");
    // A pane closing: its empty draft goes, and where it went with it; one with text stays whole.
    d.retain(|t, c| t != &empty || !c.is_empty());
    assert!(!d.also_channel(&empty));
    assert!(d.also_channel(&written) && d.also_channel(&elsewhere));
    // Written in again, it starts off.
    d.entry(&empty).insert("new");
    assert!(!d.also_channel(&empty));
    // A sign-in as someone else in T1: every draft of T1 goes, text or not, and its choice too.
    d.retain(|t, _| t.workspace() != &WorkspaceId::new("T1"));
    assert!(!d.also_channel(&written) && !d.also_channel(&empty));
    assert!(d.also_channel(&elsewhere), "another workspace's stays");
    // A conversation's draft has none.
    let conversation =
        Target::Conversation { workspace: WorkspaceId::new("T2"), conversation: ConversationId::new("C1") };
    assert!(!d.toggle_also_channel(&conversation) && !d.also_channel(&conversation));
}

#[test]
fn a_reply_in_a_conversation_not_known_is_said_to_go_to_the_conversation() {
    let app = super::super::App::new(slakio_core::i18n::Lang::En, crate::theme::Theme::terminal());
    assert_eq!(app.also_to(&thread("T1", 1)), AlsoTo::Conversation);
}
