//! A device-local year in review. No message bodies cross the socket.

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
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
    pub fn season(date: chrono::NaiveDate) -> Option<i32> {
        use chrono::Datelike;

        match (date.month(), date.day()) {
            (12, 24..=31) => Some(date.year()),
            (1, 1..=7) => Some(date.year() - 1),
            _ => None,
        }
    }
}
