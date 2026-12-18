//! The day arithmetic widgets that hold dated data share: which day of the data is today, and
//! when the data goes stale.

use protocol::{Date, TimeZone, UtcSeconds};

/// Today's place among the days of data that starts on `date`: 0 when `date` is today,
/// negative when the data is dated ahead. Today is the local date at `now`.
pub fn today_index(date: Date, zone: &TimeZone, now: UtcSeconds) -> i64 {
    zone.date_at(now).days_since(date)
}

/// When data dated `date` goes stale: the first instant of the second local day after it, so
/// it is shown on its day and the day after, and stays stale once that has come. Going by the
/// date means no past instant needs an offset the zone may no longer know.
pub fn stale_at(date: Date, zone: &TimeZone) -> UtcSeconds {
    zone.day_start(date.saturating_add(2))
}

#[cfg(test)]
mod tests {
    use super::*;

    const UTC: TimeZone = TimeZone {
        offset_s: 0,
        next: None,
    };

    #[test]
    fn today_is_counted_from_the_date() {
        let at = |day: i32, hour: i64| UtcSeconds(i64::from(day) * 86_400 + hour * 3600);
        assert_eq!(today_index(Date(10), &UTC, at(10, 0)), 0);
        assert_eq!(today_index(Date(10), &UTC, at(11, 23)), 1);
        assert_eq!(today_index(Date(10), &UTC, at(9, 23)), -1);
        let behind = TimeZone {
            offset_s: -5 * 3600,
            next: None,
        };
        assert_eq!(today_index(Date(10), &behind, at(11, 4)), 0);
        assert_eq!(today_index(Date(10), &behind, at(11, 5)), 1);
    }

    #[test]
    fn data_goes_stale_at_the_start_of_the_second_day_after_its_date() {
        assert_eq!(stale_at(Date(10), &UTC), UtcSeconds(12 * 86_400));
        let ahead = TimeZone {
            offset_s: 3600,
            next: None,
        };
        assert_eq!(stale_at(Date(10), &ahead), UtcSeconds(12 * 86_400 - 3600));
    }
}
