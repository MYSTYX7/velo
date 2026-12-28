use std::collections::BTreeMap;

use chrono::{DateTime, Datelike, Local, NaiveDate, Timelike};
use diesel::prelude::*;
use diesel::sql_types::{BigInt, Bool, Integer, Nullable, Text};
use unicode_properties::UnicodeEmoji;
use unicode_segmentation::UnicodeSegmentation;
use velo_core::Wrapped;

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
        let hidden: std::collections::HashSet<_> = hidden.into_iter().collect();
        self.flush().await?;
        Ok(self
            .db()
            .read(move |conn| {
                let now = Local::now();
                if Wrapped::season(now.date_naive()) != Some(year) {
                    return Ok(Wrapped::default());
                }
                let start = NaiveDate::from_ymd_opt(year, 1, 1).unwrap();
                let end = NaiveDate::from_ymd_opt(year + 1, 1, 1).unwrap();
                let days = (end - start).num_days() as usize;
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
                .bind::<BigInt, _>(millis(start) - 86_400_000)
                .bind::<BigInt, _>((millis(end) + 86_400_000).min(now.timestamp_millis()))
                .load_iter::<Row, diesel::connection::DefaultLoadingMode>(conn)
                .map_err(db_err)?;
                for row in rows {
                    let row = row.map_err(db_err)?;
                    if hidden.contains(&row.chat_jid) {
                        continue;
                    }
                    let Some(time) = DateTime::from_timestamp_millis(row.timestamp_ms) else {
                        continue;
                    };
                    let local = time.with_timezone(&Local);
                    if local.year() != year {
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
            })
            .await?)
    }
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
}
