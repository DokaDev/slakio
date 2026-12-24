use super::*;

#[test]
fn only_listed_names_parse_and_every_listed_one_does() {
    for m in Method::ALL {
        assert_eq!(Method::parse(m.name()), Ok(*m));
    }
    // Writes, enumerations and everything not listed are refused, whatever the case.
    for name in [
        "chat.postMessage",
        "chat.update",
        "chat.delete",
        "conversations.mark",
        "conversations.list",
        "conversations.members",
        "users.list",
        "users.setPresence",
        "users.profile.set",
        "reactions.add",
        "reactions.remove",
        "saved.add",
        "saved.list",
        "drafts.create",
        "stars.add",
        "search.all",
        "search.files",
        "search.modules.messages",
        "activity.markRead",
        "activity.markUnread",
        "activity.views",
        "messages.post",
        "subscriptions.thread.mark",
        "Search.Messages",
        "Client.UserBoot",
        "",
    ] {
        assert!(matches!(Method::parse(name), Err(SlackError::NotAllowed { .. })), "{name}");
    }
}

#[test]
fn a_method_with_a_mode_has_a_reason() {
    for m in Method::ALL {
        assert!(!m.sends_mode() || m.reason().is_some(), "{m:?}");
    }
    assert_eq!(Method::ConversationsView.reason(), None);
    assert_eq!(Method::ClientUserBoot.reason(), Some("initial-data"));
    assert!(!Method::ClientUserBoot.sends_mode());
    assert!(Method::ClientCounts.sends_mode());
}

#[test]
fn the_writes_are_exactly_these_four_and_each_is_refused_by_name() {
    let names: Vec<&str> = WriteMethod::ALL.iter().map(|w| w.name()).collect();
    assert_eq!(names, ["reactions.add", "reactions.remove", "chat.postMessage", "chat.delete"]);
    for w in WriteMethod::ALL {
        assert!(matches!(Method::parse(w.name()), Err(SlackError::NotAllowed { .. })), "{w:?}");
        assert!(Method::ALL.iter().all(|m| m.name() != w.name()), "{w:?}");
    }
}

#[test]
fn writes_are_refused_by_name_and_reachable_only_typed() {
    use crate::governor::{FakeClock, Governor, Limits, Priority};
    use crate::request::{Endpoints, WriteCall};
    use crate::{Client, client::WriteOutcome};
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    rt.block_on(async {
        let world = slakio_world::World::new(7);
        let ws = world.snapshot().workspaces[0].id.clone();
        let c = world.snapshot().conversations.iter().find(|c| c.workspace == ws).unwrap().id.clone();
        let ts = world.message(&c, 0).unwrap().ts;
        let fake = slakio_fake::FakeSlack::start(world).await.unwrap();
        let limits = Limits { write_spacing: std::time::Duration::ZERO, ..Limits::default() };
        let governor = Governor::new(limits, Box::new(FakeClock::default()), true);
        let creds = slakio_core::secret::Credentials::new("xo-TEST", "cookie-TEST");
        let client = Client::new(creds, Endpoints::local(fake.addr()).unwrap(), governor);
        client.set_team(ws.as_str());
        for w in WriteMethod::ALL {
            let e = client.call_named(w.name(), &[("channel", c.as_str())], Priority::User).await.unwrap_err();
            assert!(matches!(e, SlackError::NotAllowed { .. }), "{w:?}");
        }
        assert!(fake.log().is_empty(), "nothing was sent by name");
        // Typed, through the write: it goes out, as the method it names.
        let name = slakio_core::emoji_name::EmojiName::parse("rocket").unwrap();
        assert_eq!(client.write(&WriteCall::react(&c, ts, &name)).await, WriteOutcome::Applied);
        assert_eq!(client.write(&WriteCall::unreact(&c, ts, &name)).await, WriteOutcome::Applied);
        assert_eq!(fake.methods(), ["reactions.add", "reactions.remove"]);
    });
}
