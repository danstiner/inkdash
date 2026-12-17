//! The days a calendar event is on, and a calendar's day.

use protocol::calendar::{Calendar, DAYS_MAX, Event, Events, When};
use protocol::{Date, TimeZone, TimeZoneChange, UtcSeconds};

/// 2025-12-09, a Tuesday.
const DATE: Date = Date(20_431);
const MIDNIGHT: i64 = 1_765_238_400;
const H: i64 = 3600;

const UTC: TimeZone = TimeZone {
    offset_s: 0,
    next: None,
};

fn zone(offset_h: i32) -> TimeZone {
    TimeZone {
        offset_s: offset_h * 3600,
        next: None,
    }
}

fn timed(start: i64, duration_min: u32) -> Event<'static> {
    Event {
        when: When::Timed {
            start: UtcSeconds(start),
            duration_min,
        },
        tentative: false,
        title: "",
    }
}

fn all_day(date: Date, days: u16) -> Event<'static> {
    Event {
        when: When::AllDay { date, days },
        tentative: false,
        title: "",
    }
}

fn day(n: i32) -> Date {
    Date(DATE.0 + n)
}

#[test]
fn the_dates_of_an_event() {
    // (event, zone, first day, last day), days counted from DATE.
    let cases = [
        ("within a day", timed(MIDNIGHT + 9 * H, 60), UTC, 0, 0),
        ("across midnight", timed(MIDNIGHT + 23 * H, 120), UTC, 0, 1),
        (
            "ending at midnight",
            timed(MIDNIGHT + 23 * H, 60),
            UTC,
            0,
            0,
        ),
        (
            "a minute past midnight",
            timed(MIDNIGHT + 23 * H, 61),
            UTC,
            0,
            1,
        ),
        ("a whole day", timed(MIDNIGHT, 24 * 60), UTC, 0, 0),
        (
            "of no length at 23:59",
            timed(MIDNIGHT + 23 * H + 59 * 60, 0),
            UTC,
            0,
            0,
        ),
        (
            "of no length at 00:00",
            timed(MIDNIGHT + 24 * H, 0),
            UTC,
            1,
            1,
        ),
        (
            "longer than a day",
            timed(MIDNIGHT + 12 * H, 3 * 24 * 60),
            UTC,
            0,
            3,
        ),
        ("all day, one day", all_day(DATE, 1), UTC, 0, 0),
        ("all day, three days", all_day(DATE, 3), UTC, 0, 2),
        // 03:00Z to 04:00Z is the evening of the 8th at UTC-8.
        (
            "at a negative offset",
            timed(MIDNIGHT + 3 * H, 60),
            zone(-8),
            -1,
            -1,
        ),
        (
            "at a negative offset, across midnight",
            timed(MIDNIGHT + 7 * H, 120),
            zone(-8),
            -1,
            0,
        ),
        // 14:00Z on the 8th is 23:00 on the 8th at UTC+9.
        (
            "at a positive offset, across midnight",
            timed(MIDNIGHT - 10 * H, 120),
            zone(9),
            -1,
            0,
        ),
        (
            "at a positive offset",
            timed(MIDNIGHT - 4 * H, 240),
            zone(9),
            0,
            0,
        ),
        (
            "all day ignores the offset",
            all_day(DATE, 2),
            zone(9),
            0,
            1,
        ),
    ];
    for (name, event, zone, first, last) in cases {
        assert_eq!(event.dates(zone), (day(first), day(last)), "{name}");
        for n in -2..5 {
            assert_eq!(
                event.is_on(day(n), zone),
                first <= n && n <= last,
                "{name}, day {n}"
            );
        }
    }
}

/// 2026-03-08, when New York's clocks go forward at 02:00 to 03:00 (07:00Z).
const SPRING: Date = Date(20_520);
/// 2026-11-01, when they go back at 02:00 to 01:00 (06:00Z).
const FALL: Date = Date(20_758);

fn spring() -> TimeZone {
    TimeZone {
        offset_s: -5 * 3600,
        next: Some(TimeZoneChange {
            at: UtcSeconds(i64::from(SPRING.0) * 86_400 + 7 * H),
            offset_s: -4 * 3600,
        }),
    }
}

fn fall() -> TimeZone {
    TimeZone {
        offset_s: -4 * 3600,
        next: Some(TimeZoneChange {
            at: UtcSeconds(i64::from(FALL.0) * 86_400 + 6 * H),
            offset_s: -5 * 3600,
        }),
    }
}

#[test]
fn a_day_the_clocks_change() {
    let (spring, fall) = (spring(), fall());
    let spring_midnight = spring.day_start(SPRING).0;
    let fall_midnight = fall.day_start(FALL).0;
    // The day is 23 hours long, and 25.
    assert_eq!(
        spring.day_start(Date(SPRING.0 + 1)).0 - spring_midnight,
        23 * H
    );
    assert_eq!(fall.day_start(Date(FALL.0 + 1)).0 - fall_midnight, 25 * H);

    let one = |event: Event<'_>, zone: TimeZone, date: Date| event.dates(zone) == (date, date);
    let two = |event: Event<'_>, zone: TimeZone, date: Date| {
        event.dates(zone) == (date, Date(date.0 + 1))
    };
    // The short day ends after 23 hours, the long one after 25.
    assert!(one(timed(spring_midnight, 23 * 60), spring, SPRING));
    assert!(two(timed(spring_midnight, 23 * 60 + 1), spring, SPRING));
    assert!(two(timed(spring_midnight, 24 * 60), spring, SPRING));
    assert!(one(timed(fall_midnight, 25 * 60), fall, FALL));
    assert!(two(timed(fall_midnight, 25 * 60 + 1), fall, FALL));
    // Across the skipped hour, 01:30 to 03:30 local, and the repeated one, 01:30 to 01:30.
    assert!(one(timed(spring_midnight + 90 * 60, 60), spring, SPRING));
    assert!(one(timed(fall_midnight + 90 * 60, 60), fall, FALL));
    // Across the midnight after the change, the day before it counted by the old offset.
    let late = spring_midnight + 22 * H;
    assert!(one(timed(late, 60), spring, SPRING));
    assert!(two(timed(late, 90), spring, SPRING));
    // No length, on the first and last instants of the long day.
    assert!(one(timed(fall_midnight, 0), fall, FALL));
    assert!(one(timed(fall_midnight + 25 * H - 1, 0), fall, FALL));
    assert!(one(
        timed(fall_midnight + 25 * H, 0),
        fall,
        Date(FALL.0 + 1)
    ));
}

fn on<'a>(cal: &Calendar<'a>, i: usize) -> Vec<Event<'a>> {
    cal.day_events(i, UTC).collect()
}

#[test]
fn a_calendars_day() {
    let events = [
        all_day(day(0), 2),
        timed(MIDNIGHT + 9 * H, 60),
        timed(MIDNIGHT + 23 * H, 120),
        timed(MIDNIGHT + 25 * H, 0),
    ];
    let cal = |counts: &[u16]| {
        let mut event_counts = [0; DAYS_MAX];
        event_counts[..counts.len()].copy_from_slice(counts);
        Calendar {
            date: DATE,
            days: counts.len() as u8,
            event_counts,
            events: Events::from(&events[..]),
        }
    };

    let c = cal(&[3, 5, 0]);
    assert_eq!(on(&c, 0), [events[0], events[1], events[2]]);
    assert_eq!(on(&c, 1), [events[0], events[2], events[3]]);
    assert_eq!(on(&c, 2), []);
    assert_eq!(on(&c, 9), []);
    assert_eq!(on(&c, usize::MAX), []);
    // Left out: a count equal to the events on the day (day 0), above them (day 1), and both
    // zero (day 2), then days past the calendar's.
    assert_eq!(c.left_out(0, UTC), 0);
    assert_eq!(c.left_out(1, UTC), 2);
    assert_eq!(c.left_out(2, UTC), 0);
    assert_eq!(c.left_out(9, UTC), 0);
    assert_eq!(c.left_out(usize::MAX, UTC), 0);
    // A day the calendar does not cover has no events, though the events are on it: day 1 of
    // a one-day calendar.
    let one = cal(&[3]);
    assert_eq!(on(&one, 0), [events[0], events[1], events[2]]);
    assert_eq!(on(&one, 1), []);
    assert_eq!(one.left_out(1, UTC), 0);
    // A count below the events on the day is clamped to 0.
    let c = cal(&[1, 0]);
    assert_eq!(c.left_out(0, UTC), 0);
    assert_eq!(c.left_out(1, UTC), 0);
    // An event on two days is counted on both.
    let c = cal(&[4, 4]);
    assert_eq!(c.left_out(0, UTC), 1);
    assert_eq!(c.left_out(1, UTC), 1);
    // The days follow the zone.
    assert_eq!(on(&c, 0).len(), 3);
    assert_eq!(c.day_events(0, zone(-8)).count(), 4);
    assert_eq!(c.day_events(1, zone(-8)).count(), 1);
}
