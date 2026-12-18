//! Instants, dates and the house's time zone.

use protocol::{Date, TimeZone, TimeZoneChange, UtcMillis, UtcSeconds};

/// 1970-01-01 was a Thursday; 0 is Monday, as in `Locale::weekdays`.
#[test]
fn the_weekday_follows_the_date() {
    assert_eq!(Date(0).weekday(), 3);
    assert_eq!(Date(1).weekday(), 4);
    // 1969-12-29 was a Monday, 1969-12-31 a Wednesday.
    assert_eq!(Date(-3).weekday(), 0);
    assert_eq!(Date(-1).weekday(), 2);
    // 2026-12-14 is a Monday; the week wraps through all seven.
    for n in 0..14 {
        assert_eq!(Date(20_801 + n).weekday(), (n % 7) as usize);
    }
    // The extremes do not overflow, and stay an index into seven names.
    assert!(Date(i32::MAX).weekday() < 7);
    assert!(Date(i32::MIN).weekday() < 7);
    assert_eq!(Date(i32::MAX).weekday(), 4);
    assert_eq!(Date(i32::MIN).weekday(), 1);
}

#[test]
fn dates_and_instants_move_by_whole_units_and_stop_at_the_ends() {
    assert_eq!(Date(10).saturating_add(-12), Date(-2));
    assert_eq!(Date(i32::MAX).saturating_add(1), Date(i32::MAX));
    assert_eq!(Date(i32::MIN).saturating_add(i64::MIN), Date(i32::MIN));
    assert_eq!(Date(5).days_since(Date(-3)), 8);
    assert_eq!(
        Date(i32::MIN).days_since(Date(i32::MAX)),
        -(u32::MAX as i64)
    );
    assert_eq!(UtcSeconds(10) + 5, UtcSeconds(15));
    assert_eq!(UtcSeconds(10) - 20, UtcSeconds(-10));
    assert_eq!(UtcSeconds(i64::MAX) + 1, UtcSeconds(i64::MAX));
    assert_eq!(UtcSeconds::MIN - 1, UtcSeconds::MIN);
}

#[test]
fn the_date_is_a_plain_number_on_the_wire() {
    for d in [Date(0), Date(-1), Date(i32::MIN), Date(i32::MAX)] {
        let bytes = minicbor::to_vec(d).unwrap();
        assert_eq!(bytes, minicbor::to_vec(d.0).unwrap());
        assert_eq!(minicbor::decode::<Date>(&bytes).unwrap(), d);
    }
}

#[test]
fn seconds_print_as_utc() {
    assert_eq!(UtcSeconds(0).to_string(), "1970-01-01T00:00:00Z");
    assert_eq!(
        UtcSeconds(1_781_253_777).to_string(),
        "2026-06-12T08:42:57Z"
    );
    assert_eq!(UtcSeconds(-1).to_string(), "1969-12-31T23:59:59Z");
}

#[test]
fn an_instant_in_milliseconds_prints_as_utc() {
    assert_eq!(UtcMillis(0).to_string(), "1970-01-01T00:00:00.000Z");
    assert_eq!(
        UtcMillis(1_781_253_777_250).to_string(),
        "2026-06-12T08:42:57.250Z"
    );
    assert_eq!(UtcMillis(-1).to_string(), "1969-12-31T23:59:59.999Z");
}

#[test]
fn the_next_minute_starts_strictly_after_the_instant() {
    let next = |at| UtcSeconds(at).next_minute().0;
    // Inside a minute.
    assert_eq!(next(1), 60);
    assert_eq!(next(59), 60);
    assert_eq!(next(90), 120);
    // At the start of a minute it is the minute after.
    assert_eq!(next(0), 60);
    assert_eq!(next(60), 120);
    // Before 1970.
    assert_eq!(next(-1), 0);
    assert_eq!(next(-60), 0);
    assert_eq!(next(-61), -60);
    // The ends of the range: the first minute that starts in it, and no further than its
    // last instant.
    assert_eq!(next(i64::MIN), (i64::MIN / 60) * 60);
    assert_eq!(next(i64::MAX), i64::MAX);
}

#[test]
fn the_second_holding_an_instant_in_milliseconds_rounds_toward_the_past() {
    let seconds = |ms| UtcMillis(ms).seconds().0;
    assert_eq!(seconds(0), 0);
    assert_eq!(seconds(999), 0);
    assert_eq!(seconds(1000), 1);
    assert_eq!(seconds(-1), -1);
    assert_eq!(seconds(-1000), -1);
    assert_eq!(seconds(-1001), -2);
    assert_eq!(seconds(i64::MIN), i64::MIN.div_euclid(1000));
    assert_eq!(seconds(i64::MAX), i64::MAX / 1000);
}

#[test]
fn the_minute_of_the_day_is_the_local_one() {
    let minute = |tz: &TimeZone, at| tz.minute_of_day_at(UtcSeconds(at));
    // Midnight and the last minute of the day.
    assert_eq!(minute(&EST, 5 * 3600), 0);
    assert_eq!(minute(&EST, 5 * 3600 - 1), 23 * 60 + 59);
    assert_eq!(minute(&EST, 5 * 3600 + 59), 0);
    assert_eq!(minute(&EST, 5 * 3600 + 60), 1);
    // Before 1970: 19:00 local on the 31st of December 1969.
    assert_eq!(minute(&EST, 0), 19 * 60);
    assert_eq!(minute(&EST, -1), 18 * 60 + 59);
    assert_eq!(minute(&EST, -86_400), 19 * 60);
    // A zone 5:45 ahead.
    let nepal = TimeZone {
        offset_s: 5 * 3600 + 45 * 60,
        next: None,
    };
    assert_eq!(minute(&nepal, 0), 5 * 60 + 45);
    assert_eq!(minute(&nepal, 18 * 3600 + 14 * 60 + 59), 23 * 60 + 59);
    assert_eq!(minute(&nepal, 18 * 3600 + 15 * 60), 0);
    // The ends of the range stay a minute of the day.
    assert!(minute(&EST, i64::MIN) < 1440);
    assert!(minute(&EST, i64::MAX) < 1440);
}

#[test]
fn the_minute_of_the_day_follows_a_change_of_offset() {
    // At local midnight on the 9th of December the clocks go forward an hour, to 01:00.
    let change = utc(2026, 12, 9, 0, 0);
    let tz = changing(0, change, 1);
    let minute = |at| tz.minute_of_day_at(at);
    assert_eq!(minute(change - 60), 23 * 60 + 59);
    assert_eq!(minute(change), 60);
    assert_eq!(minute(change + 60), 61);
}

#[test]
fn the_first_minute_not_before_an_instant() {
    let at = |s| UtcSeconds(s).minute_at_or_after().0;
    // On a boundary it is the instant itself, a second past it is the next minute.
    assert_eq!(at(120), 120);
    assert_eq!(at(121), 180);
    assert_eq!(at(179), 180);
    assert_eq!(at(0), 0);
    assert_eq!(at(1), 60);
    // Before 1970.
    assert_eq!(at(-1), 0);
    assert_eq!(at(-60), -60);
    assert_eq!(at(-61), -60);
    assert_eq!(at(-119), -60);
    // The ends of the range: the first minute that starts in it, and no further than its
    // last instant.
    assert_eq!(at(i64::MIN), (i64::MIN.div_euclid(60) + 1) * 60);
    assert_eq!(at(i64::MAX), i64::MAX);
}

/// A UTC date and time.
fn utc(y: i64, m: i64, d: i64, h: i64, min: i64) -> UtcSeconds {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    UtcSeconds(((era * 146_097 + doe - 719_468) * 24 + h) * 3600 + min * 60)
}

/// The local date written `y-m-d`.
fn date(y: i64, m: i64, d: i64) -> Date {
    Date((utc(y, m, d, 0, 0).0 / 86_400) as i32)
}

/// A zone `before` hours from UTC until `at`, and `after` hours from then on.
fn changing(before: i32, at: UtcSeconds, after: i32) -> TimeZone {
    TimeZone {
        offset_s: before * 3600,
        next: Some(TimeZoneChange {
            at,
            offset_s: after * 3600,
        }),
    }
}

const EST: TimeZone = TimeZone {
    offset_s: -5 * 3600,
    next: None,
};

#[test]
fn a_date_is_local_and_starts_at_the_local_midnight() {
    // 23:30 on the 10th local is 04:30Z on the 11th.
    assert_eq!(EST.date_at(utc(2026, 12, 11, 4, 30)), date(2026, 12, 10));
    let midnight = utc(2026, 12, 11, 5, 0);
    assert_eq!(EST.date_at(midnight - 1), date(2026, 12, 10));
    assert_eq!(EST.date_at(midnight), date(2026, 12, 11));
    assert_eq!(EST.day_start(date(2026, 12, 11)), midnight);
    // Before 1970.
    assert_eq!(EST.day_start(Date(-1)), UtcSeconds(-86_400 + 5 * 3600));
    assert_eq!(EST.date_at(UtcSeconds(-1)), Date(-1));
    assert_eq!(EST.date_at(UtcSeconds(5 * 3600 - 1)), Date(-1));
    assert_eq!(EST.date_at(UtcSeconds(5 * 3600)), Date(0));
}

#[test]
fn clocks_going_back_after_midnight_go_back_to_the_day_before() {
    // 00:30 local, from 00:30 to 23:30 the day before (03:30Z on the 5th of April, with -3h
    // before and -4h after).
    let tz = changing(-3, utc(2026, 4, 5, 3, 30), -4);
    // Ten minutes after the change it is 23:40 on the 4th, and the 5th starts again at 04:00Z.
    assert_eq!(
        tz.date_at(utc(2026, 4, 5, 3, 40)),
        tz.date_at(utc(2026, 4, 4, 12, 0))
    );
    assert_eq!(tz.date_at(utc(2026, 4, 5, 3, 59)), date(2026, 4, 4));
    assert_eq!(tz.date_at(utc(2026, 4, 5, 4, 0)), date(2026, 4, 5));
    // Midnight comes twice, at 03:00Z and again at 04:00Z; the day starts at the first.
    assert_eq!(tz.day_start(date(2026, 4, 5)), utc(2026, 4, 5, 3, 0));
}

#[test]
fn a_day_the_clocks_skip_starts_at_the_change() {
    // Samoa-style: the clocks jump a whole day ahead at local midnight, from 00:00 on the
    // 30th of December to 00:00 on the 31st (10:00Z).
    let tz = changing(-10, utc(2026, 12, 30, 10, 0), 14);
    let change = utc(2026, 12, 30, 10, 0);
    let skipped = tz.date_at(change - 1).saturating_add(1);
    assert_eq!(skipped, date(2026, 12, 30));
    assert_eq!(tz.day_start(skipped), change);
    assert_eq!(tz.date_at(change), skipped.saturating_add(1));
    // The day after it starts at its own midnight, 14 hours ahead of UTC.
    assert_eq!(tz.day_start(skipped.saturating_add(1)), change);
    assert_eq!(
        tz.day_start(skipped.saturating_add(2)),
        utc(2026, 12, 30, 10, 0) + 86_400
    );
}

#[test]
fn a_change_at_local_midnight_forward_starts_the_day_at_the_change() {
    // Santiago in 2026: the clocks go forward at local midnight, from 00:00 to 01:00 on
    // Sunday the 6th of September (04:00Z, with -4h before and -3h after).
    let tz = changing(-4, utc(2026, 9, 6, 4, 0), -3);
    let change = utc(2026, 9, 6, 4, 0);
    let day = tz.date_at(utc(2026, 9, 6, 12, 0));
    assert_eq!(day, date(2026, 9, 6));
    assert_eq!(tz.day_start(day), change);
    assert_eq!(tz.date_at(change - 1), day.saturating_add(-1));
    // The next day starts at its own midnight, 23 hours on.
    assert_eq!(tz.day_start(day.saturating_add(1)), change + 23 * 3600);
}

#[test]
fn a_change_at_local_midnight_back_starts_the_day_after_it() {
    // The clocks go back at local midnight, from 00:00 to 23:00 the day before.
    let tz = changing(-3, utc(2026, 4, 5, 3, 0), -4);
    let day = tz.date_at(utc(2026, 4, 5, 12, 0));
    // 00:00 at -4h is 04:00Z; the hour from 03:00Z is 23:00 to 00:00 of the day before.
    let midnight = utc(2026, 4, 5, 4, 0);
    assert_eq!(tz.day_start(day), midnight);
    assert_eq!(tz.date_at(midnight - 1), day.saturating_add(-1));
    assert_eq!(tz.date_at(utc(2026, 4, 5, 3, 0)), date(2026, 4, 4));
}

#[test]
fn the_ends_of_the_range_do_not_panic_and_stop_at_the_ends() {
    let far = TimeZone {
        offset_s: -5 * 3600,
        next: Some(TimeZoneChange {
            at: UtcSeconds::MIN,
            offset_s: -4 * 3600,
        }),
    };
    for tz in [EST, far, changing(-4, UtcSeconds(i64::MAX), -3)] {
        for at in [i64::MIN, -1, 0, i64::MAX] {
            let _ = tz.date_at(UtcSeconds(at));
        }
        for date in [Date(i32::MIN), Date(i32::MAX)] {
            let _ = tz.day_start(date);
        }
    }
    assert_eq!(EST.date_at(UtcSeconds::MIN), Date(i32::MIN));
    assert_eq!(EST.date_at(UtcSeconds(i64::MAX)), Date(i32::MAX));
    assert_eq!(
        EST.day_start(Date(i32::MAX)),
        UtcSeconds(i64::from(i32::MAX) * 86_400 + 5 * 3600)
    );
    assert_eq!(
        EST.day_start(Date(i32::MIN)),
        UtcSeconds(i64::from(i32::MIN) * 86_400 + 5 * 3600)
    );
}

#[test]
fn the_next_day_start_is_the_first_one_after_the_instant() {
    let midnight = utc(2026, 12, 11, 5, 0);
    assert_eq!(EST.next_day_start(midnight - 1), midnight);
    // At the boundary itself it is the one after.
    assert_eq!(EST.next_day_start(midnight), midnight + 86_400);
    assert_eq!(EST.next_day_start(midnight + 3600), midnight + 86_400);
}

#[test]
fn the_next_day_start_passes_a_date_the_clocks_have_started_already() {
    // Twelve hours ahead until 00:00Z on the 2nd of January, then twelve behind: local
    // time goes from 12:00 on the 2nd back to 12:00 on the 1st. At 01:00Z the date is the 1st
    // again, and its next midnight by the old offset is already past.
    let change = utc(2026, 1, 2, 0, 0);
    let tz = changing(12, change, -12);
    let now = change + 3600;
    assert_eq!(tz.date_at(now), date(2026, 1, 1));
    assert!(tz.day_start(date(2026, 1, 2)) <= now);
    assert_eq!(tz.next_day_start(now), utc(2026, 1, 2, 12, 0));
    // Before the change, the date changes at the change itself, back to the 1st.
    assert_eq!(tz.next_day_start(change - 1), change);
}

#[test]
fn the_next_day_start_in_the_hour_that_repeats_before_midnight() {
    // The clocks go back at local midnight, from 00:00 to 23:00 (03:00Z, -3h then -4h).
    let tz = changing(-3, utc(2026, 4, 5, 3, 0), -4);
    let midnight = utc(2026, 4, 5, 4, 0);
    // In the first pass, 02:30Z, and in the second, 03:30Z, the day ends at 04:00Z.
    assert_eq!(tz.next_day_start(utc(2026, 4, 5, 2, 30)), midnight);
    assert_eq!(tz.next_day_start(utc(2026, 4, 5, 3, 30)), midnight);
    assert_eq!(tz.next_day_start(midnight), midnight + 86_400);
}

#[test]
fn the_next_day_start_across_a_forward_change() {
    // Santiago: the clocks go forward at local midnight; the day starts at the change.
    let tz = changing(-4, utc(2026, 9, 6, 4, 0), -3);
    let change = utc(2026, 9, 6, 4, 0);
    assert_eq!(tz.next_day_start(change - 3600), change);
    assert_eq!(tz.next_day_start(change), change + 23 * 3600);
    // A skipped day starts at the change, and the one after it is the next start.
    let samoa = changing(-10, utc(2026, 12, 30, 10, 0), 14);
    let at = utc(2026, 12, 30, 10, 0);
    assert_eq!(samoa.next_day_start(at - 3600), at);
    assert_eq!(samoa.next_day_start(at), at + 86_400);
}

#[test]
fn the_next_day_start_stops_at_the_ends_of_the_range() {
    assert_eq!(
        EST.next_day_start(UtcSeconds(i64::MAX)),
        UtcSeconds(i64::MAX)
    );
    assert!(EST.next_day_start(UtcSeconds(i64::MIN)) > UtcSeconds(i64::MIN));
}
