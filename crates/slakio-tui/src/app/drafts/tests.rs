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

#[test]
fn a_word_missed_is_told_once_while_the_draft_has_it_and_goes_with_the_draft() {
    let (here, there) = (thread("T1", 1), thread("T1", 2));
    let draft = |text: &str| {
        let mut d = DraftStore::default();
        d.entry(&here).insert(text);
        d.miss(&here, "@min".to_string());
        d
    };
    let mut d = draft("cc @mina hi");
    assert!(!d.missed(&there), "another draft's is its own");
    assert!(d.missed(&here) && !d.missed(&here), "once");
    for gone in ["cc min", "x@mina", "", "@ min"] {
        assert!(!draft(gone).missed(&here), "{gone:?}");
    }
    // Picked since: their words are no text.
    let mut d = draft("cc ");
    d.entry(&here).insert("@x");
    let who = slakio_core::outgoing::Mentionable::new(&slakio_core::model::UserId::new("U77")).unwrap();
    assert!(d.entry(&here).mention(3, who, "@mina") && !d.missed(&here));
    // Sent, said to be text, or its draft gone.
    let mut d = draft("@min");
    d.take(&here);
    d.entry(&here).insert("@min");
    assert!(!d.missed(&here));
    let mut d = draft("@min");
    d.forget_missed(&here);
    assert!(!d.missed(&here));
    let mut d = draft("@min");
    d.retain(|_, _| false);
    d.entry(&here).insert("@min");
    assert!(!d.missed(&here));
}

#[test]
fn a_word_said_to_mention_no_one_is_told_again_only_once_the_draft_is_written_on() {
    let here = thread("T1", 1);
    let said = |after: &str| {
        let mut d = DraftStore::default();
        d.entry(&here).insert("cc @min");
        d.miss_said(&here, "@min".to_string());
        d.entry(&here).insert(after);
        d
    };
    assert!(!said("").missed(&here), "as it was when it was said");
    let mut d = said(" hi");
    assert!(d.missed(&here) && !d.missed(&here), "written on: once");
    let mut d = said(" hi");
    d.entry(&here).delete_line_back();
    assert!(!d.missed(&here), "the word is gone");
}
