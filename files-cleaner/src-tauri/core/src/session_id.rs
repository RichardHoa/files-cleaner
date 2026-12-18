//! UTC start times that are valid file names on every OS and sort by start time
//! as text. The suffix tells apart Sessions started in the same millisecond.

use std::time::{SystemTime, UNIX_EPOCH};

pub fn candidates(time: SystemTime) -> impl Iterator<Item = String> {
    let base = base(time);
    (1..).map(move |n: u32| {
        if n == 1 {
            base.clone()
        } else {
            format!("{base}-{n:03}")
        }
    })
}

/// IDs come from the UI and reach file names, so they're checked first.
pub fn is_valid(id: &str) -> bool {
    !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn base(time: SystemTime) -> String {
    let ms = time
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    let (secs, ms) = (ms / 1000, ms % 1000);
    let (days, secs) = (secs / 86_400, secs % 86_400);
    let (year, month, day) = civil_from_days(days as i64);
    let (hour, minute, second) = (secs / 3600, secs / 60 % 60, secs % 60);
    format!("{year:04}-{month:02}-{day:02}_{hour:02}-{minute:02}-{second:02}-{ms:03}Z")
}

/// Howard Hinnant's `civil_from_days`.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn id_at(millis: u64) -> String {
        candidates(UNIX_EPOCH + Duration::from_millis(millis))
            .next()
            .unwrap()
    }

    fn is_leap(year: i64) -> bool {
        (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
    }

    fn days_in(year: i64, month: u32) -> u32 {
        match month {
            2 if is_leap(year) => 29,
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            _ => 31,
        }
    }

    /// Checked day by day against the calendar rules, not against a copy of the
    /// formula.
    #[test]
    fn every_day_from_1970_to_2400_follows_the_day_before_it() {
        let mut expected = (1970, 1, 1);
        for days in 0..158_000 {
            assert_eq!(civil_from_days(days), expected, "day {days}");
            let (year, month, day) = expected;
            expected = if day < days_in(year, month) {
                (year, month, day + 1)
            } else if month < 12 {
                (year, month + 1, 1)
            } else {
                (year + 1, 1, 1)
            };
        }
    }

    #[test]
    fn ids_across_a_day_month_or_year_edge_name_both_sides_and_sort_by_time() {
        let cases = [
            (0, "1970-01-01_00-00-00-000Z", "1970-01-01_00-00-00-001Z"),
            (
                1_709_164_799_999,
                "2024-02-28_23-59-59-999Z",
                "2024-02-29_00-00-00-000Z",
            ),
            (
                1_735_689_599_999,
                "2024-12-31_23-59-59-999Z",
                "2025-01-01_00-00-00-000Z",
            ),
            (
                4_107_542_399_999,
                "2100-02-28_23-59-59-999Z",
                "2100-03-01_00-00-00-000Z",
            ),
        ];
        for (millis, before, after) in cases {
            let (earlier, later) = (id_at(millis), id_at(millis + 1));
            assert_eq!((earlier.as_str(), later.as_str()), (before, after));
            assert!(earlier < later, "{earlier} sorts before {later}");
        }
    }

    mod properties {
        use super::*;
        use proptest::prelude::*;

        /// Before 1970 too, which a wrong clock gives, and far past 9999,
        /// when the year outgrows its four digits.
        fn any_time() -> impl Strategy<Value = SystemTime> {
            let secs = prop_oneof![0..4_200_000_000u64, any::<u64>()];
            (any::<bool>(), secs, 0..1_000_000_000u32).prop_filter_map(
                "a time the OS can hold",
                |(before, secs, nanos)| {
                    let offset = Duration::new(secs, nanos);
                    if before {
                        UNIX_EPOCH.checked_sub(offset)
                    } else {
                        UNIX_EPOCH.checked_add(offset)
                    }
                },
            )
        }

        proptest! {
            #[test]
            fn every_session_id_given_for_any_time_is_valid(
                time in any_time(),
                n in prop_oneof![0..3usize, 0..2000usize],
            ) {
                for id in candidates(time).take(3).chain(candidates(time).nth(n)) {
                    prop_assert!(is_valid(&id), "{id}");
                }
            }
        }
    }
}
