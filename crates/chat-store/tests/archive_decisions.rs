//! Which chats are in the archive: the newest of what somebody decided and,
//! with the phone's "Keep chats archived" switched off, what a message did.

// Tests exercise the raw protobuf API.
#![allow(clippy::disallowed_methods)]

mod common;

use common::*;

/// The setting was switched off here, long before anything below.
const SETTING: i64 = 1_600_000_000;
/// The chat was archived here.
const ARCHIVED: i64 = 1_700_000_000;

fn text(id: &str, at: i64) -> Event {
    message_event(wa::Message::text("oi"), incoming_info(PEER, PEER, id, at))
}

async fn archived(store: &ChatStore, chat: &str) -> bool {
    store
        .notification_metadata(&jid(chat))
        .await
        .unwrap()
        .expect("the chat has a row")
        .archived
}

fn history(chat: &str, archived: Option<bool>, messages: &[(&str, i64)]) -> Event {
    let mut conversation: wa::Conversation = Default::default();
    conversation.id = chat.into();
    conversation.conversation_timestamp = Some(ARCHIVED as u64);
    conversation.archived = archived;
    conversation.messages = messages
        .iter()
        .map(|(id, at)| {
            let mut info: wa::WebMessageInfo = Default::default();
            info.key = MessageField::some({
                let mut key: wa::MessageKey = Default::default();
                key.remote_jid = Some(chat.into());
                key.from_me = Some(false);
                key.id = Some((*id).into());
                key
            });
            info.message = MessageField::from_box(Box::new(wa::Message::text("oi")));
            info.message_timestamp = Some(*at as u64);
            let mut entry: wa::HistorySyncMsg = Default::default();
            entry.message = MessageField::some(info);
            entry
        })
        .collect();
    let mut sync: wa::HistorySync = Default::default();
    sync.sync_type = wa::history_sync::HistorySyncType::RECENT;
    sync.conversations = vec![conversation];
    history_sync_event(sync)
}

/// The phone takes the chat out by itself and sends nothing about it, so the
/// answer may not depend on which of the three this device hears of first.
#[tokio::test]
async fn a_newer_message_brings_the_chat_back_in_any_order() {
    let events = || {
        [
            unarchive_setting_event(true, SETTING),
            archive_event(PEER, true, ARCHIVED),
            text("NEWER", ARCHIVED + 10),
        ]
    };
    for order in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        let (_db, store) = test_store().await;
        for index in order {
            let event = events().into_iter().nth(index).unwrap();
            feed(&store, [event]).await;
        }
        assert!(!archived(&store, PEER).await, "order {order:?}");
        let listed = store.chats(false, 10).await.unwrap();
        assert_eq!(listed.len(), 1, "back in the open list, order {order:?}");
        assert_eq!(store.archived_unread_total().await.unwrap(), 0);
    }
}

#[tokio::test]
async fn a_message_from_before_the_archiving_or_the_setting_changes_nothing() {
    for (setting, message) in [
        (SETTING, ARCHIVED - 10),
        (SETTING, ARCHIVED),
        // Archived, then the message, and only then was the setting changed.
        (ARCHIVED + 20, ARCHIVED + 10),
    ] {
        for message_first in [true, false] {
            let (_db, store) = test_store().await;
            let mut events = vec![
                unarchive_setting_event(true, setting),
                archive_event(PEER, true, ARCHIVED),
            ];
            let at = if message_first { 0 } else { events.len() };
            events.insert(at, text("OLDER", message));
            feed(&store, events).await;
            assert!(
                archived(&store, PEER).await,
                "setting {setting}, message {message}, first {message_first}"
            );
        }
    }
}

#[tokio::test]
async fn chats_stay_archived_while_the_setting_keeps_them_or_is_unknown() {
    for setting in [None, Some(false)] {
        let (_db, store) = test_store().await;
        feed(
            &store,
            setting.map(|unarchive| unarchive_setting_event(unarchive, SETTING)),
        )
        .await;
        feed(
            &store,
            [
                archive_event(PEER, true, ARCHIVED),
                text("NEWER", ARCHIVED + 10),
            ],
        )
        .await;
        assert!(archived(&store, PEER).await, "setting {setting:?}");
        assert_eq!(store.archived_unread_total().await.unwrap(), 1);
    }
}

#[tokio::test]
async fn an_older_setting_arriving_late_is_ignored() {
    let (_db, store) = test_store().await;
    feed(
        &store,
        [
            unarchive_setting_event(false, SETTING + 100),
            unarchive_setting_event(true, SETTING),
            archive_event(PEER, true, ARCHIVED),
            text("NEWER", ARCHIVED + 10),
        ],
    )
    .await;
    assert!(archived(&store, PEER).await);
}

#[tokio::test]
async fn own_messages_and_reactions_leave_the_chat_archived() {
    let (_db, store) = test_store().await;
    let mut own = incoming_info(PEER, PEER, "OWN", ARCHIVED + 10);
    own.source.is_from_me = true;
    let mut reaction: wa::Message = Default::default();
    reaction.reaction_message = MessageField::some({
        let mut constructed: wa::message::ReactionMessage = Default::default();
        constructed.key = MessageField::some({
            let mut key: wa::MessageKey = Default::default();
            key.id = Some("OWN".into());
            key.from_me = Some(true);
            key
        });
        constructed.text = Some("👍".into());
        constructed
    });
    feed(
        &store,
        [
            unarchive_setting_event(true, SETTING),
            archive_event(PEER, true, ARCHIVED),
            message_event(wa::Message::text("oi"), own),
            message_event(
                reaction,
                incoming_info(PEER, PEER, "REACTION", ARCHIVED + 20),
            ),
            // Settles every chat again, from what is stored.
            unarchive_setting_event(true, SETTING),
        ],
    )
    .await;
    assert!(archived(&store, PEER).await);
}

#[tokio::test]
async fn an_older_decision_arriving_late_is_ignored() {
    let (_db, store) = test_store().await;
    feed(
        &store,
        [
            archive_event(PEER, false, ARCHIVED + 10),
            archive_event(PEER, true, ARCHIVED),
        ],
    )
    .await;
    assert!(!archived(&store, PEER).await);

    // The same answer again, later: an old one may not slip in between.
    feed(
        &store,
        [
            archive_event(PEER, false, ARCHIVED + 30),
            archive_event(PEER, true, ARCHIVED + 20),
        ],
    )
    .await;
    assert!(!archived(&store, PEER).await);
}

/// After a message took the chat out, only an archiving from after that
/// message puts it back.
#[tokio::test]
async fn archiving_again_after_the_message_holds() {
    let (_db, store) = test_store().await;
    feed(
        &store,
        [
            unarchive_setting_event(true, SETTING),
            archive_event(PEER, true, ARCHIVED),
            text("NEWER", ARCHIVED + 10),
            // What a full re-read repeats.
            archive_event(PEER, true, ARCHIVED),
        ],
    )
    .await;
    assert!(!archived(&store, PEER).await);
    feed(&store, [archive_event(PEER, true, ARCHIVED + 20)]).await;
    assert!(archived(&store, PEER).await);
}

#[tokio::test]
async fn history_does_not_move_a_chat_with_a_known_answer() {
    let (_db, store) = test_store().await;
    feed(
        &store,
        [
            unarchive_setting_event(true, SETTING),
            archive_event(PEER, true, ARCHIVED),
            history(PEER, Some(false), &[]),
        ],
    )
    .await;
    assert!(archived(&store, PEER).await, "history may not take it out");

    feed(
        &store,
        [text("NEWER", ARCHIVED + 10), history(PEER, Some(true), &[])],
    )
    .await;
    assert!(!archived(&store, PEER).await, "nor put it back");
}

#[tokio::test]
async fn a_message_that_comes_with_history_brings_the_chat_back() {
    let (_db, store) = test_store().await;
    feed(
        &store,
        [
            unarchive_setting_event(true, SETTING),
            archive_event(PEER, true, ARCHIVED),
            history(PEER, None, &[("OLDER", ARCHIVED - 10)]),
        ],
    )
    .await;
    assert!(archived(&store, PEER).await);
    feed(&store, [history(PEER, None, &[("NEWER", ARCHIVED + 10)])]).await;
    assert!(!archived(&store, PEER).await);
}

/// The phone may name either identity of a person, before this device knows
/// that the two are one.
#[tokio::test]
async fn the_newer_decision_wins_when_two_identities_become_one_chat() {
    for (number_side, lid_side, expected) in [
        ((true, ARCHIVED), (false, ARCHIVED + 10), false),
        ((false, ARCHIVED + 10), (true, ARCHIVED), false),
        ((true, ARCHIVED + 10), (false, ARCHIVED), true),
        ((false, ARCHIVED), (true, ARCHIVED + 10), true),
    ] {
        let (db, store) = test_store().await;
        feed(
            &store,
            [
                text("PN", ARCHIVED - 100),
                archive_event(PEER, number_side.0, number_side.1),
                archive_event(PEER_LID, lid_side.0, lid_side.1),
            ],
        )
        .await;
        add_lid_mapping(&db).await;
        store.reconcile_chat(&jid(PEER)).unwrap();
        store.flush().await.unwrap();
        assert_eq!(
            archived(&store, PEER).await,
            expected,
            "{number_side:?} against {lid_side:?}"
        );
        assert_eq!(store.chats(true, 10).await.unwrap().len(), 1);
    }
}

#[tokio::test]
async fn an_archiving_and_the_message_after_it_meet_in_the_merged_chat() {
    let (db, store) = test_store().await;
    feed(
        &store,
        [
            unarchive_setting_event(true, SETTING),
            text("PN", ARCHIVED + 10),
            archive_event(PEER_LID, true, ARCHIVED),
        ],
    )
    .await;
    add_lid_mapping(&db).await;
    store.reconcile_chat(&jid(PEER)).unwrap();
    store.flush().await.unwrap();
    assert!(!archived(&store, PEER).await);
}

/// The store as it was before: archived with no time, the setting unknown,
/// and the message that should have brought the chat back long stored.
#[tokio::test]
async fn reading_the_archive_again_repairs_an_existing_store() {
    let (db, store) = test_store().await;
    let device = db.device_id();
    feed(
        &store,
        [
            text("NEWER", ARCHIVED + 10),
            message_event(
                wa::Message::text("oi"),
                incoming_info(GROUP, PEER, "GROUP-OLDER", ARCHIVED - 10),
            ),
        ],
    )
    .await;
    db.shared()
        .run(move |conn| {
            diesel::sql_query(format!(
                "UPDATE chats SET archived = 1, archive_appstate_seen = 1, \
                 archive_decided_ms = 0 WHERE device_id = {device}"
            ))
            .execute(conn)
            .map(|_| ())
            .map_err(db_err)
        })
        .await
        .unwrap();
    assert!(!store.archive_replayed().await.unwrap());

    feed(
        &store,
        [
            archive_event(PEER, true, ARCHIVED),
            archive_event(GROUP, true, ARCHIVED),
            unarchive_setting_event(true, SETTING),
        ],
    )
    .await;
    assert!(!archived(&store, PEER).await, "wrongly archived until now");
    assert!(archived(&store, GROUP).await, "rightly archived");

    store.mark_archive_replayed().await.unwrap();
    store.mark_archive_replayed().await.unwrap();
    let reopened = ChatStore::new(&db).await.unwrap();
    assert!(reopened.archive_replayed().await.unwrap());
}

/// The re-read repeats the rest of its collection too, and marks of chats
/// that were read since are still in it.
#[tokio::test]
async fn a_replayed_mark_does_not_make_a_read_chat_unread_again() {
    let (_db, store) = test_store().await;
    feed(
        &store,
        [
            text("READ", ARCHIVED),
            mark_read_event(PEER, true, ARCHIVED + 10),
            replayed_mark_read_event(PEER, false, ARCHIVED - 10),
        ],
    )
    .await;
    let unread = |store: Arc<ChatStore>| async move {
        store.chat(&jid(PEER)).await.unwrap().unwrap().unread_count
    };
    assert_eq!(unread(store.clone()).await, 0);

    // Nor does an old read cover what came after it.
    feed(
        &store,
        [
            text("UNREAD", ARCHIVED + 20),
            replayed_mark_read_event(PEER, true, ARCHIVED + 10),
        ],
    )
    .await;
    assert_eq!(unread(store.clone()).await, 1);

    // A chat first heard of this way still takes the mark.
    feed(&store, [replayed_mark_read_event(GROUP, false, ARCHIVED)]).await;
    let group = store.chat(&jid(GROUP)).await.unwrap().unwrap();
    assert!(group.unread_count < 0);
}

/// The setting belongs to one account.
#[tokio::test]
async fn one_accounts_setting_does_not_reach_another() {
    let (db, store) = test_store().await;
    let device = db.device_id();
    let sibling = device + 1;
    feed(
        &store,
        [
            archive_event(PEER, true, ARCHIVED),
            text("NEWER", ARCHIVED + 10),
        ],
    )
    .await;
    db.shared()
        .run(move |conn| {
            diesel::sql_query(format!(
                "INSERT INTO device (id, lid, pn, registration_id, noise_key, identity_key, \
                 signed_pre_key, signed_pre_key_id, signed_pre_key_signature, adv_secret_key) \
                 VALUES ({sibling}, '2@lid', '2@s.whatsapp.net', 2, X'', X'', X'', 0, X'', X'')"
            ))
            .execute(conn)
            .map_err(db_err)?;
            diesel::sql_query(format!(
                "INSERT INTO archive_settings (device_id, unarchive_chats, decided_at_ms) \
                 VALUES ({sibling}, 1, 1)"
            ))
            .execute(conn)
            .map(|_| ())
            .map_err(db_err)
        })
        .await
        .unwrap();
    feed(&store, [text("NEWEST", ARCHIVED + 20)]).await;
    assert!(archived(&store, PEER).await);
}

/// A joined group is in the list from that moment on, whatever an older
/// archiving says.
#[tokio::test]
async fn joining_a_group_is_a_decision_with_a_time() {
    let (_db, store) = test_store().await;
    store.group_joined(&jid(GROUP), ARCHIVED * 1_000).unwrap();
    feed(&store, [archive_event(GROUP, true, ARCHIVED - 10)]).await;
    assert!(!archived(&store, GROUP).await);
    feed(&store, [archive_event(GROUP, true, ARCHIVED + 10)]).await;
    assert!(archived(&store, GROUP).await);
}

/// A decision made here follows what the chat holds, whatever this computer's
/// clock says: the newest incoming message, or a later decision.
#[tokio::test]
async fn a_decision_made_here_comes_just_after_what_the_chat_holds() {
    let (_db, store) = test_store().await;
    let next = async || store.next_archive_time(&jid(PEER)).await.unwrap();
    let just_after = |secs| Some(ts(secs) + chrono::Duration::milliseconds(1));
    assert_eq!(next().await, None);
    feed(&store, [text("NEW", ARCHIVED), text("OLD", ARCHIVED - 10)]).await;
    assert_eq!(next().await, just_after(ARCHIVED));
    feed(&store, [archive_event(PEER, false, ARCHIVED + 10)]).await;
    assert_eq!(next().await, just_after(ARCHIVED + 10));
}
