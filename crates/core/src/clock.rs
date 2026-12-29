//! The library's clock, in the calendar type Velo keeps its times in.
//!
//! `wacore::time` is still the only clock read here, so a clock the host
//! installed (a page's, a test's) is the one every message is stamped with.
//! It answers in its own `Timestamp`, which knows no months or time zones.

use chrono::{DateTime, Utc};
use wacore::Timestamp;

pub fn now_utc() -> DateTime<Utc> {
    utc(wacore::time::now_utc())
}

/// A time of the library's.
pub fn utc(at: Timestamp) -> DateTime<Utc> {
    // chrono reaches as far as a `Timestamp` does.
    DateTime::from_timestamp_millis(at.as_millis()).unwrap_or(DateTime::UNIX_EPOCH)
}

/// A time of Velo's, for the library.
pub fn library(at: DateTime<Utc>) -> Timestamp {
    wacore::time::from_millis_or_now(at.timestamp_millis())
}

/// `None` outside the years a time can have.
pub fn from_secs(seconds: i64) -> Option<DateTime<Utc>> {
    DateTime::from_timestamp(seconds, 0)
}

/// `None` outside the years a time can have.
pub fn from_millis(millis: i64) -> Option<DateTime<Utc>> {
    DateTime::from_timestamp_millis(millis)
}

pub fn from_millis_or_now(millis: i64) -> DateTime<Utc> {
    from_millis(millis).unwrap_or_else(now_utc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_of_the_library_is_the_same_moment() {
        for millis in [
            0,
            -1,
            1_766_966_400_123,
            Timestamp::MIN_MILLIS,
            Timestamp::MAX_MILLIS,
        ] {
            let at = Timestamp::from_millis(millis).unwrap();
            assert_eq!(utc(at).timestamp_millis(), millis);
            assert_eq!(library(utc(at)), at);
        }
    }
}
