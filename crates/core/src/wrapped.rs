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
