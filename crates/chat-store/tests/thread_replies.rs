//! Replies under a community announcement stay out of the conversation and are
//! listed under the message they answer, whichever way they arrive.

// Tests exercise the raw protobuf API.
#![allow(clippy::disallowed_methods)]

mod common;

use common::*;
use velo_chat_store::MessageStatus;
use wacore::store::traits::{MsgSecretEntry, MsgSecretStore};

const SECRET: [u8; 32] = [7; 32];

fn key(id: &str) -> MessageField<wa::MessageKey> {
    let mut key = wa::MessageKey::default();
    key.id = Some(id.into());
    key.remote_jid = Some(GROUP.into());
    MessageField::some(key)
}

/// As the phone's history has a reply: in the clear, wrapped.
fn plain(parent: &str, text: &str) -> wa::Message {
    let mut reply = wa::message::CommentMessage::default();
    reply.target_message_key = key(parent);
    reply.message = MessageField::from_box(Box::new(wa::Message::text(text)));
    let mut message = wa::Message::default();
    message.comment_message = MessageField::some(reply);
    message
}

/// As it is sent: sealed with the announcement's secret.
fn sealed(parent: &str, author: &str, writer: &str, text: &str) -> wa::Message {
    let (payload, iv) = wacore::comment::encrypt_comment_with_secret(
        &wa::Message::text(text),
        &SECRET,
        parent,
        author,
        writer,
    )
    .unwrap();
    let mut reply = wa::message::EncCommentMessage::default();
    reply.target_message_key = key(parent);
    reply.enc_payload = Some(payload);
    reply.enc_iv = Some(iv.to_vec());
    let mut message = wa::Message::default();
    message.enc_comment_message = MessageField::some(reply);
    message
}

fn announcement(text: &str) -> wa::Message {
    let mut message = wa::Message::text(text);
    message
        .message_context_info
        .get_or_insert_default()
        .message_secret = Some(SECRET.to_vec());
    message
}

fn history(messages: Vec<(&str, &str, i64, wa::Message)>) -> Event {
    let mut conversation = wa::Conversation::default();
    conversation.id = GROUP.into();
    conversation.messages = messages
        .into_iter()
        .map(|(id, sender, at, content)| {
            let mut info = wa::WebMessageInfo::default();
            info.key = key(id);
            info.participant = Some(sender.into());
            info.message_timestamp = Some(at as u64);
            info.message = MessageField::some(content);
            let mut item = wa::HistorySyncMsg::default();
            item.message = MessageField::some(info);
            item
        })
        .collect();
    let mut sync = wa::HistorySync::default();
    sync.conversations = vec![conversation];
    history_sync_event(sync)
}

async fn texts(store: &ChatStore, parent: &str) -> Vec<String> {
    store
        .thread_replies(&jid(GROUP), parent, 50)
        .await
        .unwrap()
        .into_iter()
        .map(|reply| reply.text.unwrap_or_default())
        .collect()
}

async fn timeline(store: &ChatStore) -> Vec<String> {
    store
        .messages(&jid(GROUP), None, 50)
        .await
        .unwrap()
        .into_iter()
        .map(|message| message.id)
        .collect()
}

async fn count(store: &ChatStore, parent: &str) -> Option<u32> {
    store
        .thread_reply_counts(&jid(GROUP), vec![parent.into(), "NONE".into()])
        .await
        .unwrap()
        .remove(parent)
}

#[tokio::test]
async fn history_replies_are_listed_under_their_announcement() {
    let (sqlite, store) = test_store().await;
    // The library indexes a chunk's secrets before it hands the chunk over.
    sqlite
        .put_msg_secrets(vec![MsgSecretEntry::new(
            &jid(GROUP),
            &jid(PEER),
            "POST",
            SECRET,
            0,
            10,
        )])
        .await
        .unwrap();
    // Newest first, as a phone sends them, so the sealed one is ahead of the
    // secret that opens it.
    feed(
        &store,
        [history(vec![
            ("R2", PEER, 30, sealed("POST", PEER, PEER, "second")),
            ("R1", PEER, 20, plain("POST", "first")),
            ("POST", PEER, 10, announcement("news")),
        ])],
    )
    .await;

    assert_eq!(texts(&store, "POST").await, ["first", "second"]);
    assert_eq!(count(&store, "POST").await, Some(2));
    assert_eq!(timeline(&store).await, ["POST"]);
    let chat = store.chat(&jid(GROUP)).await.unwrap().unwrap();
    assert_eq!(chat.last_message_preview.as_deref(), Some("news"));
}

#[tokio::test]
async fn a_live_reply_adds_no_message_and_no_unread() {
    let (_store, store) = test_store().await;
    feed(
        &store,
        [message_event(
            announcement("news"),
            incoming_info(GROUP, PEER, "POST", 10),
        )],
    )
    .await;
    let unread = store.chat(&jid(GROUP)).await.unwrap().unwrap().unread_count;

    // Opened by the library, with the link beside it.
    let live = Event::Messages(
        MessageBatch::builder()
            .messages(Arc::from([InboundMessage::builder()
                .message(Arc::new(wa::Message::text("hello")))
                .info(Arc::new(incoming_info(GROUP, PEER, "R1", 20)))
                .comment_target(Box::new(key("POST").into_option().unwrap()))
                .build()]))
            .origin(BatchOrigin::Live)
            .build(),
    );
    // And once more without the link, as a redelivery can be.
    let again = message_event(
        wa::Message::text("hello"),
        incoming_info(GROUP, PEER, "R1", 20),
    );
    feed(&store, [live, again]).await;

    assert_eq!(texts(&store, "POST").await, ["hello"]);
    assert_eq!(timeline(&store).await, ["POST"]);
    let chat = store.chat(&jid(GROUP)).await.unwrap().unwrap();
    assert_eq!(chat.unread_count, unread);
    assert_eq!(chat.last_message_preview.as_deref(), Some("news"));
}

#[tokio::test]
async fn only_its_author_edits_or_deletes_a_reply_and_it_stays_deleted() {
    let (_store, store) = test_store().await;
    let stranger = "559900000042@s.whatsapp.net";
    let reply = || message_event(plain("POST", "hello"), incoming_info(GROUP, PEER, "R1", 20));
    feed(
        &store,
        [
            message_event(announcement("news"), incoming_info(GROUP, PEER, "POST", 10)),
            reply(),
            message_event(revoke("R1"), incoming_info(GROUP, stranger, "X1", 30)),
        ],
    )
    .await;
    assert_eq!(texts(&store, "POST").await, ["hello"]);

    feed(
        &store,
        [
            message_event(revoke("R1"), incoming_info(GROUP, PEER, "X2", 40)),
            reply(),
        ],
    )
    .await;
    assert!(texts(&store, "POST").await.is_empty());
    assert_eq!(count(&store, "POST").await, None);
    assert_eq!(timeline(&store).await, ["POST"]);
}

#[tokio::test]
async fn a_reply_sent_from_here_is_kept() {
    let (_store, store) = test_store().await;
    store
        .record_thread_reply(
            jid(GROUP),
            "POST".into(),
            "MINE".into(),
            wa::Message::text("thanks"),
            ts(50),
        )
        .unwrap();
    store.flush().await.unwrap();
    let replies = store.thread_replies(&jid(GROUP), "POST", 50).await.unwrap();
    assert!(replies[0].from_me);
    assert_eq!(replies[0].status, MessageStatus::ServerAck);
}

/// Before replies had a place of their own, a phone's history filed each one
/// in the conversation as a message Velo does not support.
#[tokio::test]
async fn replies_an_earlier_version_filed_as_messages_are_moved() {
    use diesel::prelude::*;
    let (sqlite, store) = test_store().await;
    feed(
        &store,
        [message_event(
            announcement("news"),
            incoming_info(GROUP, PEER, "POST", 10),
        )],
    )
    .await;
    let proto = waproto::codec::message_to_vec(&plain("POST", "old reply"));
    let device = sqlite.device_id();
    sqlite
        .shared()
        .run(move |conn| {
            diesel::sql_query(
                "INSERT INTO messages (device_id, chat_jid, msg_id, sender_jid, from_me, timestamp_ms, kind, proto) \
                 VALUES (?, ?, 'R1', ?, 0, 20000, 'unknown', ?)",
            )
            .bind::<diesel::sql_types::Integer, _>(device)
            .bind::<diesel::sql_types::Text, _>(GROUP)
            .bind::<diesel::sql_types::Text, _>(PEER)
            .bind::<diesel::sql_types::Binary, _>(proto)
            .execute(conn)
            .map_err(velo_chat_store::db_err)?;
            diesel::sql_query(
                "UPDATE chat_store_meta SET value = 'older' WHERE key = 'message_kind_classifier'",
            )
            .execute(conn)
            .map_err(velo_chat_store::db_err)?;
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(timeline(&store).await, ["R1", "POST"]);

    let reopened = ChatStore::new(&sqlite).await.unwrap();
    assert_eq!(timeline(&reopened).await, ["POST"]);
    assert_eq!(texts(&reopened, "POST").await, ["old reply"]);
}
