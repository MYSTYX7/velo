//! Whether a chat is in the archive, and since when.
//!
//! Two things decide it. Somebody archives a chat or takes it out, on any of
//! the account's devices, and that arrives as app state. Or a message does it:
//! with the phone's "Keep chats archived" switched off, an incoming message
//! takes its chat out of the archive, and the phone sends nothing about the
//! chat because every device is expected to come to the same answer.
//!
//! Both carry a time, and the newest one holds. The rule for messages is that
//! one which is newer than the archiving *and* newer than the setting brings
//! the chat back, whichever of the three this device hears of first. Our own
//! messages, notices and reactions never do.

use diesel::prelude::*;

use crate::schema;
use crate::store::chat_rows::chat_row;
use crate::store::writer::ChangeSet;

/// Rows that are notices about a chat rather than messages in it.
const NOTICE_KINDS: [&str; 2] = ["history_notice", "group_membership"];

/// Somebody archived `chat` or took it out at `at_ms`.
///
/// A decision older than the one the row holds is a late copy and changes
/// nothing. The row must already exist.
pub(super) fn decide(
    conn: &mut SqliteConnection,
    device_id: i32,
    chat: &str,
    archived: bool,
    at_ms: i64,
    cs: &mut ChangeSet,
) -> QueryResult<()> {
    use schema::chats::dsl;
    let held: Option<(bool, bool, i64)> = chat_row(device_id, chat)
        .select((
            dsl::archived,
            dsl::archive_appstate_seen,
            dsl::archive_decided_ms,
        ))
        .first(conn)
        .optional()?;
    let Some((was_archived, seen, decided_ms)) = held else {
        return Ok(());
    };
    if at_ms < decided_ms {
        return Ok(());
    }
    if was_archived != archived || !seen || decided_ms != at_ms {
        diesel::update(chat_row(device_id, chat))
            .set((
                dsl::archived.eq(archived),
                dsl::archive_appstate_seen.eq(true),
                dsl::archive_decided_ms.eq(at_ms),
            ))
            .execute(conn)?;
    }
    if was_archived != archived || !seen {
        moved(chat, cs);
    }
    if archived {
        // The message that brings it back may have been stored already.
        bring_back_answered(conn, device_id, Some(chat), cs)?;
    }
    Ok(())
}

/// The phone's "Keep chats archived" setting, as decided at `at_ms`.
pub(super) fn set_unarchive_on_message(
    conn: &mut SqliteConnection,
    device_id: i32,
    unarchive_chats: bool,
    at_ms: i64,
    cs: &mut ChangeSet,
) -> QueryResult<()> {
    use schema::archive_settings::dsl;
    let held: Option<i64> = dsl::archive_settings
        .filter(dsl::device_id.eq(device_id))
        .select(dsl::decided_at_ms)
        .first(conn)
        .optional()?;
    if held.is_some_and(|decided_ms| at_ms < decided_ms) {
        return Ok(());
    }
    diesel::replace_into(dsl::archive_settings)
        .values((
            dsl::device_id.eq(device_id),
            dsl::unarchive_chats.eq(unarchive_chats),
            dsl::decided_at_ms.eq(at_ms),
        ))
        .execute(conn)?;
    bring_back_answered(conn, device_id, None, cs)
}

/// A new incoming message was stored in `chat`.
///
/// Unlike [`bring_back_answered`], this also covers a chat whose archiving has
/// no known time: the message is only now arriving, so it is the newer one.
/// Should a decision with a later time turn up afterwards, that one holds.
pub(super) fn message_arrived(
    conn: &mut SqliteConnection,
    device_id: i32,
    chat: &str,
    timestamp_ms: i64,
    cs: &mut ChangeSet,
) -> QueryResult<()> {
    let Some(since_ms) = unarchiving_since(conn, device_id)? else {
        return Ok(());
    };
    if timestamp_ms > since_ms {
        bring_back(conn, device_id, chat, timestamp_ms, cs)?;
    }
    Ok(())
}

/// Take out of the archive every chat (or just `only`) that already holds an
/// incoming message newer than its archiving.
///
/// For the orders [`message_arrived`] cannot see: the setting or the archiving
/// arriving after the message did, and messages that come with history. A chat
/// archived at an unknown time stays, because nothing says which was first.
pub(crate) fn bring_back_answered(
    conn: &mut SqliteConnection,
    device_id: i32,
    only: Option<&str>,
    cs: &mut ChangeSet,
) -> QueryResult<()> {
    let Some(since_ms) = unarchiving_since(conn, device_id)? else {
        return Ok(());
    };
    let archived: Vec<(String, i64)> = {
        use schema::chats::dsl;
        let mut query = dsl::chats
            .filter(dsl::device_id.eq(device_id))
            .filter(dsl::archived.eq(true))
            .filter(dsl::archive_decided_ms.gt(0))
            .select((dsl::jid, dsl::archive_decided_ms))
            .into_boxed();
        if let Some(chat) = only {
            query = query.filter(dsl::jid.eq(chat));
        }
        query.load(conn)?
    };
    for (chat, decided_ms) in archived {
        let after_ms = decided_ms.max(since_ms);
        if let Some(timestamp_ms) = newest_incoming(conn, device_id, &chat, after_ms)? {
            bring_back(conn, device_id, &chat, timestamp_ms, cs)?;
        }
    }
    Ok(())
}

/// The time of the newest message in `chat` that could take it out of the
/// archive, among those after `after_ms`.
fn newest_incoming(
    conn: &mut SqliteConnection,
    device_id: i32,
    chat: &str,
    after_ms: i64,
) -> QueryResult<Option<i64>> {
    use schema::messages::dsl;
    dsl::messages
        .filter(dsl::device_id.eq(device_id))
        .filter(dsl::chat_jid.eq(chat))
        .filter(dsl::timestamp_ms.gt(after_ms))
        .filter(dsl::from_me.eq(false))
        .filter(dsl::local_revoke_placeholder.eq(false))
        .filter(dsl::received_as_shared_history.eq(false))
        .filter(dsl::kind.ne_all(NOTICE_KINDS))
        .select(diesel::dsl::max(dsl::timestamp_ms))
        .first(conn)
}

/// The earliest time a decision made now can carry and still hold: just after
/// the newest incoming message and the last decision, under every key in
/// `chats`. `None` when there is neither.
pub(crate) fn next_decision_ms(
    conn: &mut SqliteConnection,
    device_id: i32,
    chats: &[String],
) -> QueryResult<Option<i64>> {
    let mut newest_ms = 0;
    for chat in chats {
        let decided_ms: Option<i64> = chat_row(device_id, chat)
            .select(schema::chats::archive_decided_ms)
            .first(conn)
            .optional()?;
        let message_ms = newest_incoming(conn, device_id, chat, 0)?;
        newest_ms = newest_ms
            .max(decided_ms.unwrap_or(0))
            .max(message_ms.unwrap_or(0));
    }
    Ok((newest_ms > 0).then(|| newest_ms.saturating_add(1)))
}

/// Since when messages take chats out of this account's archive, or `None`
/// while they do not (or the setting is not known).
fn unarchiving_since(conn: &mut SqliteConnection, device_id: i32) -> QueryResult<Option<i64>> {
    use schema::archive_settings::dsl;
    dsl::archive_settings
        .filter(dsl::device_id.eq(device_id))
        .filter(dsl::unarchive_chats.eq(true))
        .select(dsl::decided_at_ms)
        .first(conn)
        .optional()
}

/// The message's own time becomes the time of the decision, so an archiving
/// from before it cannot return, and one from after it still counts. Marked as
/// known for the same reason: stale history must not archive the chat again.
fn bring_back(
    conn: &mut SqliteConnection,
    device_id: i32,
    chat: &str,
    timestamp_ms: i64,
    cs: &mut ChangeSet,
) -> QueryResult<()> {
    use schema::chats::dsl;
    let changed = diesel::update(
        chat_row(device_id, chat)
            .filter(dsl::archived.eq(true))
            .filter(dsl::archive_decided_ms.lt(timestamp_ms)),
    )
    .set((
        dsl::archived.eq(false),
        dsl::archive_appstate_seen.eq(true),
        dsl::archive_decided_ms.eq(timestamp_ms),
    ))
    .execute(conn)?;
    if changed > 0 {
        moved(chat, cs);
    }
    Ok(())
}

/// The whole list, because a chat entered or left it, and the chat by name,
/// because it may lie past the page that a whole-list load reads.
fn moved(chat: &str, cs: &mut ChangeSet) {
    cs.chats = true;
    cs.message_chats.insert(chat.to_string());
}
