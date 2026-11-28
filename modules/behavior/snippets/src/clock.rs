//! Where "now" comes from, and how it is written. Dates are UTC: the standard library
//! knows no time zone, and the frontends show UTC times too.

use std::fmt::Debug;
use std::time::{SystemTime, UNIX_EPOCH};

/// The current time, as seconds since the Unix epoch.
pub trait Clock: Send + Sync + Debug {
    fn unix_seconds(&self) -> i64;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn unix_seconds(&self) -> i64 {
        match SystemTime::now().duration_since(UNIX_EPOCH) {
            Ok(after) => i64::try_from(after.as_secs()).unwrap_or(i64::MAX),
            Err(before) => -i64::try_from(before.duration().as_secs()).unwrap_or(i64::MAX),
        }
    }
}

const DAY: i64 = 86_400;

/// `2026-11-28`.
pub(crate) fn date(unix: i64) -> String {
    let (year, month, day) = civil(unix.div_euclid(DAY));
    format!("{year:04}-{month:02}-{day:02}")
}

/// `14:05`.
pub(crate) fn time(unix: i64) -> String {
    let seconds = unix.rem_euclid(DAY);
    format!("{:02}:{:02}", seconds / 3600, seconds % 3600 / 60)
}

/// The year, month and day of a day counted from 1970-01-01 (Howard Hinnant's
/// `civil_from_days`).
fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_epoch() {
        assert_eq!(date(0), "1970-01-01");
        assert_eq!(time(0), "00:00");
    }

    #[test]
    fn a_known_instant() {
        // 2023-11-14 22:13:20 UTC.
        assert_eq!(date(1_700_000_000), "2023-11-14");
        assert_eq!(time(1_700_000_000), "22:13");
    }

    #[test]
    fn leap_days_and_year_ends() {
        assert_eq!(date(951_782_400), "2000-02-29");
        assert_eq!(date(951_868_800), "2000-03-01");
        assert_eq!(date(1_709_164_799), "2024-02-28");
        assert_eq!(date(1_709_164_800), "2024-02-29");
        assert_eq!(date(1_767_225_599), "2025-12-31");
        assert_eq!(date(1_767_225_600), "2026-01-01");
    }

    #[test]
    fn before_the_epoch() {
        assert_eq!(date(-1), "1969-12-31");
        assert_eq!(time(-1), "23:59");
    }

    #[test]
    fn the_system_clock_is_after_2025() {
        assert!(SystemClock.unix_seconds() > 1_735_689_600);
    }
}
