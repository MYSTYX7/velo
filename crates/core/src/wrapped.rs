//! A device-local year in review. No message bodies cross the socket.

use chrono::NaiveDate;

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Wrapped {
    pub year: i32,
    pub sent: u64,
    pub received: u64,
    pub top: Vec<(String, u64)>,
    pub emoji: Option<(String, u64)>,
    pub streak: Option<(String, usize)>,
    pub days: Vec<u64>,
    pub busiest: Option<(usize, u64)>,
    pub hours: [u64; 24],
}

impl Wrapped {
    /// Local calendar dates, with an exclusive end so the last second is complete.
    pub fn period(year: i32) -> std::ops::Range<NaiveDate> {
        let start = NaiveDate::from_ymd_opt(year, 1, 1).unwrap();
        let cutoff = NaiveDate::from_ymd_opt(year, 12, 24).unwrap();
        start..cutoff
    }

    pub fn season(date: NaiveDate) -> Option<i32> {
        use chrono::Datelike;

        match (date.month(), date.day()) {
            (12, 24..=31) => Some(date.year()),
            (1, 1..=7) => Some(date.year() - 1),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Datelike, Local, TimeZone};

    #[test]
    fn wrapped_visibility_follows_local_midnight_for_the_whole_season() {
        for year in [2024, 2025, 2026, 2027, 2028] {
            let start = Local.with_ymd_and_hms(year, 12, 24, 0, 0, 0).unwrap();
            let end = Local.with_ymd_and_hms(year + 1, 1, 8, 0, 0, 0).unwrap();
            let tick = chrono::Duration::milliseconds(1);
            let period = Wrapped::period(year);
            assert!(period.contains(&(start - tick).date_naive()));
            assert!(!period.contains(&start.date_naive()));
            assert_eq!(Wrapped::season((start - tick).date_naive()), None);
            for offset in 0..15 {
                let day = start.date_naive() + chrono::Duration::days(offset);
                assert_eq!(Wrapped::season(day), Some(year));
            }
            assert_eq!(Wrapped::season((end - tick).date_naive()), Some(year));
            assert_eq!(Wrapped::season(end.date_naive()), None);
            assert_eq!(period.start.year(), year);
        }
    }
}
