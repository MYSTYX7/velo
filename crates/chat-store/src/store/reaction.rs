//! Reactions: one row per (message, sender), the latest wins, and a removal is
//! a tombstone rather than a deletion.

use diesel::prelude::*;

use crate::materialize::STICKER_REACTION;
use crate::schema;
use crate::store::message_identity::authors_match;

/// A sticker reaction, from the message it came in.
pub(super) struct Sticker<'a> {
    pub id: &'a str,
    pub proto: &'a [u8],
}

/// Keep a sticker and make it `sender`'s reaction. One already kept says
/// nothing new, even if it was taken back since.
pub(super) fn apply_sticker_reaction(
    conn: &mut SqliteConnection,
    device_id: i32,
    chat: &str,
    target_id: &str,
    sender: &str,
    sticker: Sticker<'_>,
    ts_ms: i64,
) -> QueryResult<bool> {
    use schema::reaction_stickers::dsl;
    let kept = diesel::insert_into(dsl::reaction_stickers)
        .values((
            dsl::device_id.eq(device_id),
            dsl::chat_jid.eq(chat),
            dsl::sticker_id.eq(sticker.id),
            dsl::target_id.eq(target_id),
            dsl::proto.eq(sticker.proto),
        ))
        .on_conflict_do_nothing()
        .execute(conn)?;
    if kept == 0 {
        return Ok(false);
    }
    let reaction = format!("{STICKER_REACTION}{}", sticker.id);
    apply_reaction(conn, device_id, chat, target_id, sender, &reaction, ts_ms)
}

/// Take back the reaction made with the sticker message `sticker_id`, which
/// the revoke says is by `author`. `None` when that message was no reaction,
/// and otherwise whether anything shown changed: a sticker already replaced
/// takes nothing with it, and neither does a revoke naming another author.
pub(super) fn take_back_sticker(
    conn: &mut SqliteConnection,
    device_id: i32,
    chat: &str,
    sticker_id: &str,
    (from_me, author): (bool, &str),
    ts_ms: i64,
) -> QueryResult<Option<bool>> {
    use schema::reaction_stickers::dsl;
    use schema::reactions::dsl as given;
    let known: Option<String> = dsl::reaction_stickers
        .find((device_id, chat, sticker_id))
        .select(dsl::target_id)
        .first(conn)
        .optional()?;
    let Some(target_id) = known else {
        return Ok(None);
    };
    let reaction = format!("{STICKER_REACTION}{sticker_id}");
    let reactors: Vec<String> = given::reactions
        .filter(
            given::device_id
                .eq(device_id)
                .and(given::chat_jid.eq(chat))
                .and(given::msg_id.eq(&target_id))
                .and(given::emoji.eq(&reaction)),
        )
        .select(given::sender_jid)
        .load(conn)?;
    let mut changed = false;
    for reactor in reactors {
        if !authors_match(
            conn,
            device_id,
            reactor.is_empty(),
            &reactor,
            from_me,
            author,
        )? {
            continue;
        }
        // A tombstone like an emoji's, and never older than what it takes
        // back.
        diesel::sql_query(
            "UPDATE reactions SET emoji = '', ts_ms = MAX(ts_ms, ?) \
             WHERE device_id = ? AND chat_jid = ? AND msg_id = ? AND sender_jid = ?",
        )
        .bind::<diesel::sql_types::BigInt, _>(ts_ms)
        .bind::<diesel::sql_types::Integer, _>(device_id)
        .bind::<diesel::sql_types::Text, _>(chat)
        .bind::<diesel::sql_types::Text, _>(&target_id)
        .bind::<diesel::sql_types::Text, _>(&reactor)
        .execute(conn)?;
        changed = true;
    }
    Ok(Some(changed))
}

pub(super) fn apply_reaction(
    conn: &mut SqliteConnection,
    device_id: i32,
    chat: &str,
    target_id: &str,
    sender: &str,
    emoji: &str,
    ts_ms: i64,
) -> QueryResult<bool> {
    use schema::reactions::dsl;
    // What this sender already holds, so a redelivery says so rather than
    // buying a reload: an invalidation is a claim that something changed, and
    // the server repeats app-state mutations on every resync.
    let held: Option<(String, i64)> = dsl::reactions
        .filter(
            dsl::device_id
                .eq(device_id)
                .and(dsl::chat_jid.eq(chat))
                .and(dsl::msg_id.eq(target_id))
                .and(dsl::sender_jid.eq(sender)),
        )
        .select((dsl::emoji, dsl::ts_ms))
        .first(conn)
        .optional()?;
    if held
        .as_ref()
        .is_some_and(|(held, held_ts)| held == emoji && *held_ts == ts_ms)
    {
        return Ok(false);
    }
    // Taking an emoji back says nothing about a sticker: that one goes by
    // revoking its own message, and a client changing from one to the other
    // can send both in either order.
    if emoji.is_empty()
        && held
            .as_ref()
            .is_some_and(|(held, _)| held.starts_with(STICKER_REACTION))
    {
        return Ok(false);
    }
    // Empty emoji is a removal tombstone, not a deletion: retaining its
    // timestamp prevents an older history chunk from resurrecting the prior
    // reaction. The read API hides these rows.
    let inserted = diesel::insert_into(dsl::reactions)
        .values((
            dsl::device_id.eq(device_id),
            dsl::chat_jid.eq(chat),
            dsl::msg_id.eq(target_id),
            dsl::sender_jid.eq(sender),
            dsl::emoji.eq(emoji),
            dsl::ts_ms.eq(ts_ms),
        ))
        .on_conflict_do_nothing()
        .execute(conn)?;
    // Latest reaction per sender wins; a stale copy (e.g. from a history
    // chunk) must not replace either a newer live reaction or its tombstone.
    let updated = diesel::update(
        dsl::reactions.filter(
            dsl::device_id
                .eq(device_id)
                .and(dsl::chat_jid.eq(chat))
                .and(dsl::msg_id.eq(target_id))
                .and(dsl::sender_jid.eq(sender))
                .and(dsl::ts_ms.le(ts_ms)),
        ),
    )
    .set((dsl::emoji.eq(emoji), dsl::ts_ms.eq(ts_ms)))
    .execute(conn)?;
    Ok(inserted > 0 || updated > 0)
}
