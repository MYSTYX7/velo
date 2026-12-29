use std::collections::{BTreeMap, HashSet};

use chrono::{DateTime, Datelike, Local, NaiveDate, Timelike};
use diesel::prelude::*;
use diesel::sql_types::{BigInt, Bool, Integer, Nullable, Text};
use unicode_properties::UnicodeEmoji;
use unicode_segmentation::UnicodeSegmentation;
use velo_core::{GroupHierarchy, SubgroupKind, Wrapped};

use super::ChatStore;
use crate::error::{Result, db_err};

#[derive(QueryableByName)]
struct Row {
    #[diesel(sql_type = Text)]
    chat_jid: String,
    #[diesel(sql_type = BigInt)]
    timestamp_ms: i64,
    #[diesel(sql_type = Bool)]
    from_me: bool,
    #[diesel(sql_type = Nullable<Text>)]
    text_content: Option<String>,
}

#[derive(Default)]
struct Activity {
    messages: u64,
    days: [u64; 6],
}

impl Activity {
    fn streak(&self) -> usize {
        let mut longest = 0;
        let mut current = 0;
        for day in 0..366 {
            if self.days[day / 64] & (1 << (day % 64)) != 0 {
                current += 1;
                longest = longest.max(current);
            } else {
                current = 0;
            }
        }
        longest
    }
}

fn count_emoji(text: &str, counts: &mut BTreeMap<String, u64>) {
    if text.is_ascii() {
        return;
    }
    for glyph in text.graphemes(true) {
        let Some(first) = glyph.chars().next() else {
            continue;
        };
        if glyph.len() > 96 || glyph.contains('\u{fe0e}') {
            continue;
        }
        if first.is_emoji_char() && (!first.is_ascii() || glyph.ends_with('\u{20e3}')) {
            if let Some(count) = counts.get_mut(glyph) {
                *count += 1;
            } else {
                counts.insert(glyph.to_owned(), 1);
            }
        }
    }
}

impl ChatStore {
    pub async fn wrapped(&self, year: i32, hidden: Vec<String>) -> Result<Wrapped> {
        let device = self.device_id();
        let hidden = hidden.into_iter().collect();
        self.flush().await?;
        Ok(self
            .db()
            .read(move |conn| {
                let now = velo_core::clock::now_utc().with_timezone(&Local);
                summarize(conn, device, year, hidden, now).map_err(db_err)
            })
            .await?)
    }
}

fn summarize(
    conn: &mut SqliteConnection,
    device: i32,
    year: i32,
    mut hidden: HashSet<String>,
    now: DateTime<Local>,
) -> QueryResult<Wrapped> {
    if Wrapped::season(now.date_naive()) != Some(year) {
        return Ok(Wrapped::default());
    }
    // Filter before aggregation so community traffic cannot affect any card.
    use crate::schema::chats::dsl;
    let roles = dsl::chats
        .filter(dsl::device_id.eq(device))
        .filter(dsl::group_hierarchy.is_not_null())
        .select((dsl::jid, dsl::group_hierarchy))
        .load::<(String, Option<String>)>(conn)?;
    for (jid, raw) in roles {
        let role = raw.and_then(|json| serde_json::from_str::<GroupHierarchy>(&json).ok());
        if matches!(
            role,
            Some(GroupHierarchy::Community)
                | Some(GroupHierarchy::Subgroup {
                    kind: SubgroupKind::Announcement,
                    ..
                })
        ) {
            hidden.insert(jid);
        }
    }
    let period = Wrapped::period(year);
    let days = (period.end - period.start).num_days() as usize;
    let mut stats = Wrapped {
        year,
        days: vec![0; days],
        ..Default::default()
    };
    let mut sent = vec![0u64; days];
    let mut chats = BTreeMap::<String, Activity>::new();
    let mut emoji = BTreeMap::new();
    // Include both edges of every local time zone, then check each local date.
    let millis = |date: NaiveDate| {
        date.and_time(chrono::NaiveTime::MIN)
            .and_utc()
            .timestamp_millis()
    };
    let rows = diesel::sql_query(
        "SELECT chat_jid, timestamp_ms, from_me,
                CASE WHEN from_me THEN text_content END AS text_content
         FROM messages WHERE device_id = ? AND timestamp_ms BETWEEN ? AND ?
           AND NOT revoked AND NOT local_revoke_placeholder
           AND kind NOT IN ('history_notice', 'group_membership')
           AND (chat_jid LIKE '%@g.us' OR chat_jid LIKE '%@s.whatsapp.net'
                OR chat_jid LIKE '%@lid')",
    )
    .bind::<Integer, _>(device)
    .bind::<BigInt, _>(millis(period.start) - 86_400_000)
    .bind::<BigInt, _>(millis(period.end) + 86_400_000)
    .load_iter::<Row, diesel::connection::DefaultLoadingMode>(conn)?;
    for row in rows {
        let row = row?;
        if hidden.contains(&row.chat_jid) {
            continue;
        }
        let Some(time) = DateTime::from_timestamp_millis(row.timestamp_ms) else {
            continue;
        };
        let local = time.with_timezone(&Local);
        if !period.contains(&local.date_naive()) {
            continue;
        }
        let day = local.ordinal0() as usize;
        stats.days[day] += 1;
        let activity = chats.entry(row.chat_jid).or_default();
        activity.messages += 1;
        activity.days[day / 64] |= 1 << (day % 64);
        if row.from_me {
            stats.sent += 1;
            sent[day] += 1;
            stats.hours[local.hour() as usize] += 1;
            if let Some(text) = row.text_content {
                count_emoji(&text, &mut emoji);
            }
        } else {
            stats.received += 1;
        }
    }
    stats.busiest = sent.into_iter().enumerate().max_by_key(|pair| pair.1);
    stats.emoji = emoji.into_iter().max_by_key(|pair| pair.1);
    for (jid, activity) in chats {
        let streak = activity.streak();
        if stats.streak.as_ref().is_none_or(|pair| streak > pair.1) {
            stats.streak = Some((jid.clone(), streak));
        }
        stats.top.push((jid, activity.messages));
    }
    stats.top.sort_by_key(|pair| std::cmp::Reverse(pair.1));
    stats.top.truncate(5);
    Ok(stats)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streak_crosses_word_boundary_and_stops_at_gap() {
        let mut activity = Activity::default();
        for day in [62, 63, 64, 64, 65, 67, 68, 365] {
            activity.days[day / 64] |= 1 << (day % 64);
        }
        assert_eq!(activity.streak(), 4);
    }

    #[test]
    fn emoji_sequences_stay_together() {
        let mut counts = BTreeMap::new();
        count_emoji("2026 👍🏽👍🏽 👨‍👩‍👧 🇮🇳", &mut counts);
        assert_eq!(counts.len(), 3);
        assert_eq!(counts["👍🏽"], 2);
    }

    fn local(time: &str) -> DateTime<Local> {
        use chrono::TimeZone;

        let date = chrono::NaiveDateTime::parse_from_str(time, "%Y-%m-%d %H:%M:%S%.f").unwrap();
        Local.from_local_datetime(&date).single().unwrap()
    }

    #[test]
    fn local_window_and_community_exclusions_apply_to_every_card() {
        use diesel::connection::SimpleConnection;

        let mut conn = SqliteConnection::establish(":memory:").unwrap();
        conn.batch_execute(
            r#"CREATE TABLE chats (device_id INTEGER, jid TEXT, group_hierarchy TEXT);
               CREATE TABLE messages (device_id INTEGER, chat_jid TEXT, timestamp_ms INTEGER,
                 from_me INTEGER, text_content TEXT, revoked INTEGER DEFAULT 0,
                 local_revoke_placeholder INTEGER DEFAULT 0, kind TEXT DEFAULT 'text');
               INSERT INTO chats VALUES
                 (1,'parent@g.us','{"role":"community"}'),
                 (1,'news@g.us','{"role":"subgroup","parent_jid":"parent@g.us","kind":"announcement"}'),
                 (1,'book@g.us','{"role":"subgroup","parent_jid":"parent@g.us","kind":"regular"}'),
                 (2,'book@g.us','{"role":"community"}');"#,
        )
        .unwrap();
        for (jid, time, text) in [
            ("parent@g.us", "2024-12-22 09:00:00", "😂😂"),
            ("news@g.us", "2024-12-22 09:00:00", "😂😂"),
            ("hidden@g.us", "2024-12-22 09:00:00", "😂😂"),
            ("book@g.us", "2024-02-29 12:00:00", "leap"),
            ("book@g.us", "2024-12-23 23:59:59.999", "👍"),
            ("book@g.us", "2024-12-24 00:00:00", "😂😂"),
            ("book@g.us", "2025-01-01 00:00:00", "😂😂"),
        ] {
            diesel::sql_query(
                "INSERT INTO messages (device_id, chat_jid, timestamp_ms, from_me, text_content)
                 VALUES (1, ?, ?, 1, ?)",
            )
            .bind::<Text, _>(jid)
            .bind::<BigInt, _>(local(time).timestamp_millis())
            .bind::<Text, _>(text)
            .execute(&mut conn)
            .unwrap();
        }
        let mut read = |time| {
            let hidden = HashSet::from(["hidden@g.us".to_owned()]);
            summarize(&mut conn, 1, 2024, hidden, local(time)).unwrap()
        };
        assert_eq!(read("2024-12-23 23:59:59.999"), Wrapped::default());
        let stats = read("2024-12-24 00:00:00");
        assert_eq!(stats.sent, 2);
        assert_eq!(stats.days[59], 1);
        assert_eq!(stats.days[357], 1);
        assert_eq!(stats.hours[23], 1);
        assert_eq!(stats.top, vec![("book@g.us".into(), 2)]);
        assert_eq!(stats.streak, Some(("book@g.us".into(), 1)));
        assert_eq!(stats.emoji, Some(("👍".into(), 1)));
        assert_eq!(read("2025-01-07 23:59:59.999"), stats);
        assert_eq!(read("2025-01-08 00:00:00"), Wrapped::default());
    }
}
