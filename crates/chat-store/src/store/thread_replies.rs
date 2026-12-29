//! Replies under a community announcement.
//!
//! WhatsApp calls them comments. They are messages of their own on the wire,
//! but no part of the conversation: a phone shows them from the announcement
//! they answer. They live in a table of their own for that reason, where no
//! page, preview, search or unread count can pick them up by accident.
//!
//! One arrives sealed with the announcement's own secret, already opened by
//! the library, or in the clear from the phone's history.

use diesel::prelude::*;
use wacore::comment::decrypt_comment_with_secret;
use waproto::whatsapp as wa;

use super::message_identity::{authors_match, matching_rows, own_participant_jids, stored_sender};
use super::poll_vote::{indexed_secret, secret_of};
use super::writer::ChangeSet;
use crate::materialize::{extract_text, message_kind, normalized_message};
use crate::schema::{self, thread_replies as replies};

/// Only a group can be a community's announcement group.
fn has_threads(chat: &str) -> bool {
    chat.ends_with("@g.us")
}

/// One reply, whoever it came from.
pub(super) struct Reply<'a> {
    pub(super) id: &'a str,
    pub(super) parent_id: &'a str,
    pub(super) sender: &'a str,
    pub(super) from_me: bool,
    pub(super) timestamp_ms: i64,
    pub(super) body: &'a wa::Message,
}

/// A reply as the envelope carries it.
pub(super) struct Sealed<'a> {
    pub(super) payload: &'a [u8],
    pub(super) iv: &'a [u8],
}

/// Whether this id is a reply that is already kept.
///
/// A redelivered one can arrive without the link to what it answers, and
/// would then read as a message in the conversation.
pub(super) fn is_reply(
    conn: &mut SqliteConnection,
    device: i32,
    chat: &str,
    id: &str,
) -> QueryResult<bool> {
    if !has_threads(chat) {
        return Ok(false);
    }
    diesel::select(diesel::dsl::exists(replies::table.find((device, chat, id)))).get_result(conn)
}

/// Keep a reply. `false` when nothing changed: it is held already, was
/// deleted, or this is no chat that has threads.
pub(super) fn apply(
    conn: &mut SqliteConnection,
    device: i32,
    chat: &str,
    reply: &Reply<'_>,
    changes: &mut ChangeSet,
) -> QueryResult<bool> {
    if !has_threads(chat) || reply.id.is_empty() || reply.parent_id.is_empty() {
        return Ok(false);
    }
    let base = normalized_message(reply.body);
    let sender = stored_sender(reply.sender, reply.from_me);
    let kept = diesel::insert_into(replies::table)
        .values((
            replies::device_id.eq(device),
            replies::chat_jid.eq(chat),
            replies::msg_id.eq(reply.id),
            replies::parent_id.eq(reply.parent_id),
            replies::sender_jid.eq(&sender),
            replies::from_me.eq(reply.from_me),
            replies::timestamp_ms.eq(reply.timestamp_ms),
            replies::kind.eq(message_kind(base)),
            replies::text_content.eq(extract_text(base)),
            replies::proto.eq(waproto::codec::message_to_vec(reply.body)),
        ))
        .on_conflict_do_nothing()
        .execute(conn)?
        > 0;
    if !kept {
        return Ok(false);
    }
    // An earlier version put replies into the conversation as messages. The
    // phone's history says which ones they were.
    let loose: Vec<i64> = matching_rows(conn, device, chat, reply.id, reply.from_me, &sender)?
        .into_iter()
        .map(|row| row.id)
        .collect();
    if !loose.is_empty() {
        diesel::delete(schema::messages::table.filter(schema::messages::id.eq_any(loose)))
            .execute(conn)?;
        super::chat_rows::recompute_chat_preview(conn, device, chat)?;
        changes.chats = true;
    }
    changes.message_chats.insert(chat.to_owned());
    Ok(true)
}

/// Open a sealed reply and keep it. `false` as for [`apply`], and also when
/// the announcement's secret is not known here.
pub(super) fn apply_sealed(
    conn: &mut SqliteConnection,
    device: i32,
    chat: &str,
    sealed: &Sealed<'_>,
    reply: &Reply<'_>,
    changes: &mut ChangeSet,
) -> QueryResult<bool> {
    use schema::messages::dsl;
    if !has_threads(chat) {
        return Ok(false);
    }
    let parents: Vec<(bool, String, Option<Vec<u8>>, i32)> = dsl::messages
        .filter(
            dsl::device_id
                .eq(device)
                .and(dsl::chat_jid.eq(chat))
                .and(dsl::msg_id.eq(reply.parent_id)),
        )
        .select((dsl::from_me, dsl::sender_jid, dsl::proto, dsl::proto_codec))
        .load(conn)?;
    let own = own_participant_jids(conn, device)?;
    let writers = if reply.from_me {
        own.clone()
    } else {
        crate::lid::chat_key_candidates(conn, device, &stored_sender(reply.sender, false))?
    };
    for (own_parent, author, proto, codec) in parents {
        let authors = if own_parent {
            own.clone()
        } else {
            crate::lid::chat_key_candidates(conn, device, &author)?
        };
        let stored = proto
            .and_then(|bytes| crate::storage_proto::decode_storage_proto(&bytes, codec).ok())
            .and_then(|message| secret_of(&message));
        let secret = match stored {
            Some(secret) => Some(secret),
            None => indexed_secret(conn, device, chat, &authors, reply.parent_id)?,
        };
        let Some(secret) = secret else {
            continue;
        };
        // Which of a person's two addresses it was sealed under is not said.
        // The cipher authenticates, so a wrong pair fails.
        let opened = authors.iter().find_map(|author| {
            writers.iter().find_map(|writer| {
                decrypt_comment_with_secret(
                    sealed.payload,
                    sealed.iv,
                    &secret,
                    reply.parent_id,
                    author,
                    writer,
                )
                .ok()
            })
        });
        if let Some(body) = opened {
            let reply = Reply {
                body: &body,
                ..*reply
            };
            return apply(conn, device, chat, &reply, changes);
        }
    }
    log::debug!("a reply could not be opened with what is stored for its announcement");
    Ok(false)
}

/// The author of a kept reply, when `author` may change it.
fn changeable(
    conn: &mut SqliteConnection,
    device: i32,
    chat: &str,
    id: &str,
    (from_me, author): (bool, &str),
) -> QueryResult<Option<bool>> {
    if !has_threads(chat) {
        return Ok(None);
    }
    let held: Option<(bool, String)> = replies::table
        .find((device, chat, id))
        .select((replies::from_me, replies::sender_jid))
        .first(conn)
        .optional()?;
    let Some((held_from_me, held_author)) = held else {
        return Ok(None);
    };
    authors_match(conn, device, held_from_me, &held_author, from_me, author).map(Some)
}

/// Apply an edit. `None` when the id names no reply; otherwise whether it
/// changed anything.
#[allow(clippy::too_many_arguments)]
pub(super) fn edit(
    conn: &mut SqliteConnection,
    device: i32,
    chat: &str,
    id: &str,
    author: (bool, &str),
    text: Option<&str>,
    kind: &str,
    proto: &[u8],
    ts_ms: i64,
) -> QueryResult<Option<bool>> {
    match changeable(conn, device, chat, id, author)? {
        None => return Ok(None),
        Some(false) => return Ok(Some(false)),
        Some(true) => {}
    }
    let changed = diesel::update(
        replies::table
            .find((device, chat, id))
            .filter(replies::revoked.eq(false))
            .filter(
                replies::edited_at_ms
                    .is_null()
                    .or(replies::edited_at_ms.le(ts_ms)),
            ),
    )
    .set((
        replies::text_content.eq(text),
        replies::kind.eq(kind),
        replies::proto.eq(Some(proto)),
        replies::edited_at_ms.eq(Some(ts_ms)),
    ))
    .execute(conn)?;
    Ok(Some(changed > 0))
}

/// Take a reply back. `None` when the id names no reply; otherwise whether it
/// was still standing.
pub(super) fn revoke(
    conn: &mut SqliteConnection,
    device: i32,
    chat: &str,
    id: &str,
    author: (bool, &str),
) -> QueryResult<Option<bool>> {
    match changeable(conn, device, chat, id, author)? {
        None => return Ok(None),
        Some(false) => return Ok(Some(false)),
        Some(true) => {}
    }
    wipe(conn, device, chat, id).map(Some)
}

/// Remove a reply for this account only. `false` when the id names none.
pub(super) fn forget(
    conn: &mut SqliteConnection,
    device: i32,
    chat: &str,
    id: &str,
) -> QueryResult<bool> {
    Ok(has_threads(chat) && wipe(conn, device, chat, id)?)
}

fn wipe(conn: &mut SqliteConnection, device: i32, chat: &str, id: &str) -> QueryResult<bool> {
    let changed = diesel::update(
        replies::table
            .find((device, chat, id))
            .filter(replies::revoked.eq(false)),
    )
    .set((
        replies::revoked.eq(true),
        replies::text_content.eq(None::<String>),
        replies::proto.eq(None::<Vec<u8>>),
    ))
    .execute(conn)?;
    Ok(changed > 0)
}

/// Move a reply that an earlier version stored as an unsupported message.
/// Whether that is what this row was.
pub(super) fn repair_legacy(
    conn: &mut SqliteConnection,
    device: i32,
    row: i64,
    message: &wa::Message,
) -> QueryResult<bool> {
    use schema::messages::dsl;
    let Some((parent_id, body)) = crate::materialize::plain_reply(message) else {
        return Ok(false);
    };
    let (chat, id, sender, from_me, timestamp_ms): (String, String, String, bool, i64) =
        dsl::messages
            .filter(dsl::id.eq(row))
            .select((
                dsl::chat_jid,
                dsl::msg_id,
                dsl::sender_jid,
                dsl::from_me,
                dsl::timestamp_ms,
            ))
            .first(conn)?;
    // Taking the row out of the conversation is part of keeping the reply.
    apply(
        conn,
        device,
        &chat,
        &Reply {
            id: &id,
            parent_id,
            sender: &sender,
            from_me,
            timestamp_ms,
            body,
        },
        &mut ChangeSet::default(),
    )
}
