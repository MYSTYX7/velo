//! Which unread messages of a group may be for one account.

mod common;

use common::*;

const OWN: &str = "559900000009";
const OWN_LID: &str = "123456789";

fn tagging(jid: &str) -> wa::Message {
    let mut context = wa::ContextInfo::default();
    context.mentioned_jid = vec![jid.to_string()];
    with_context(context)
}

fn with_context(context: wa::ContextInfo) -> wa::Message {
    let mut body = wa::message::ExtendedTextMessage::default();
    body.text = Some("hello".to_string());
    body.context_info = MessageField::some(context);
    let mut message = wa::Message::default();
    message.extended_text_message = MessageField::some(body);
    message
}

async fn found(store: &ChatStore, unread: i32) -> usize {
    let users = [OWN.to_string(), OWN_LID.to_string()];
    store
        .unread_naming(vec![(jid(GROUP), unread)], &users)
        .await
        .expect("read")
        .get(GROUP)
        .map_or(0, Vec::len)
}

#[tokio::test]
async fn only_unread_messages_that_name_the_account_come_back() {
    let (_db, store) = test_store().await;
    let mut everyone = wa::ContextInfo::default();
    everyone.non_jid_mentions = Some(1);
    let messages = [
        wa::Message::text("nothing for anybody"),
        tagging("559900000009@s.whatsapp.net"),
        tagging("123456789@lid"),
        tagging("559900000002@s.whatsapp.net"),
        with_context(everyone),
    ];
    for (at, message) in messages.into_iter().enumerate() {
        let info = incoming_info(GROUP, PEER, &format!("M{at}"), 1_700_000_100 + at as i64);
        feed(&store, [message_event(message, info)]).await;
    }

    assert_eq!(found(&store, 5).await, 3);
    // The count says how much of the history is unread, newest first.
    assert_eq!(found(&store, 2).await, 1);
    assert_eq!(found(&store, 0).await, 0);
    assert_eq!(found(&store, -1).await, 0);

    feed(&store, [mark_read_event(GROUP, true, 1_700_000_200)]).await;
    assert_eq!(found(&store, 5).await, 0);
}

/// An account whose LID is not known yet must not match every message.
#[tokio::test]
async fn a_missing_address_matches_nothing() {
    let (_db, store) = test_store().await;
    let info = incoming_info(GROUP, PEER, "PLAIN", 1_700_000_100);
    feed(&store, [message_event(wa::Message::text("hello"), info)]).await;
    let found = store
        .unread_naming(vec![(jid(GROUP), 1)], &[])
        .await
        .expect("read");
    assert!(found.is_empty());
}
