//! The state the device shows, from the house's time zone and an instant.

use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use protocol::{
    Clock, Context, DashState, Day, LayoutId, Slot, Slots, TimeZoneChange, UtcMillis, Widget, home,
};

use crate::text::display;

/// A state that owns its labels, which [`DashState`] only borrows.
/// [`Shaped::state`] lends it out to encode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shaped {
    context: Context,
    today: Labels,
    tomorrow: Labels,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Labels {
    starts: UtcMillis,
    weekday: String,
    date: String,
}

impl Labels {
    fn day(&self) -> Day<'_> {
        Day {
            starts: self.starts,
            weekday: &self.weekday,
            date: &self.date,
        }
    }
}

impl Shaped {
    pub fn state(&self) -> DashState<'_> {
        DashState {
            context: self.context,
            layout: LayoutId::HOME,
            slots: Slots::from(vec![Slot {
                id: home::TOP_1,
                widget: Widget::Clock(Clock {
                    today: self.today.day(),
                    tomorrow: self.tomorrow.day(),
                }),
            }]),
        }
    }
}

fn millis(t: Timestamp) -> UtcMillis {
    UtcMillis(t.as_millisecond())
}

/// The first instant of `date` in `zone`; where midnight does not exist, the first that does.
fn start_of(zone: &TimeZone, date: Date) -> Timestamp {
    date.to_zoned_datetime(zone.clone())
        .expect("a date near now is in range")
        .timestamp()
}

fn day_after(date: Date) -> Date {
    date.tomorrow().expect("a date near now has a next day")
}

fn labels(zone: &TimeZone, date: Date) -> Labels {
    Labels {
        starts: millis(start_of(zone, date)),
        weekday: display(&date.strftime("%A").to_string()),
        date: display(&date.strftime("%-d %B").to_string()),
    }
}

/// The next transition after `now` that changes the offset; abbreviation-only ones do not.
fn next_offset_change(zone: &TimeZone, now: Timestamp) -> Option<(Timestamp, i32)> {
    let current = zone.to_offset(now);
    zone.following(now)
        .find(|t| t.offset() != current)
        .map(|t| (t.timestamp(), t.offset().seconds()))
}

/// The house's today and tomorrow at `now`, and its offset with the next offset change that
/// falls before tomorrow ends. Only that first change is sent, not any after it.
///
/// `now` must be a time near the present, well inside jiff's range; the dates around it are
/// assumed to exist, and a `now` at the edge of the range panics.
pub fn state(zone: &TimeZone, now: Timestamp) -> Shaped {
    let today = zone.to_datetime(now).date();
    let tomorrow = day_after(today);
    let ends = start_of(zone, day_after(tomorrow));
    let next = next_offset_change(zone, now)
        .filter(|&(at, _)| at < ends)
        .map(|(at, offset_s)| TimeZoneChange {
            at: millis(at),
            offset_s,
        });
    Shaped {
        context: Context {
            now: millis(now),
            tz: protocol::TimeZone {
                offset_s: zone.to_offset(now).seconds(),
                next,
            },
        },
        today: labels(zone, today),
        tomorrow: labels(zone, tomorrow),
    }
}

/// When `state` next gives a different answer: the next local midnight or offset change.
/// The same range limit on `now` as `state` applies.
pub fn next_change(zone: &TimeZone, now: Timestamp) -> Timestamp {
    let today = zone.to_datetime(now).date();
    let midnight = start_of(zone, day_after(today));
    match next_offset_change(zone, now) {
        Some((at, _)) => midnight.min(at),
        None => midnight,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Zones are named for their rules only: New York changes its clocks and Kolkata never does.
    fn zone(name: &str) -> TimeZone {
        TimeZone::get(name).unwrap()
    }

    fn at(s: &str) -> Timestamp {
        s.parse().unwrap()
    }

    fn clock(shaped: &Shaped) -> Clock<'_> {
        let state = shaped.state();
        let slot = state.slots.iter().next().unwrap();
        assert_eq!(slot.id, home::TOP_1);
        match slot.widget {
            Widget::Clock(c) => c,
            _ => panic!("not a clock"),
        }
    }

    #[test]
    fn today_and_tomorrow_from_the_house_date() {
        // 03:00 UTC on the 9th is still the 8th in New York.
        let s = state(&zone("America/New_York"), at("2025-12-09T03:00:00Z"));
        let c = clock(&s);
        assert_eq!((c.today.weekday, c.today.date), ("Monday", "8 December"));
        assert_eq!(
            (c.tomorrow.weekday, c.tomorrow.date),
            ("Tuesday", "9 December")
        );
        assert_eq!(s.state().layout, LayoutId::HOME);
        assert_eq!(
            s.state().context.now,
            UtcMillis(at("2025-12-09T03:00:00Z").as_millisecond())
        );
    }

    #[test]
    fn a_day_starts_at_local_midnight_as_an_instant() {
        let s = state(&zone("America/New_York"), at("2025-12-09T03:00:00Z"));
        let c = clock(&s);
        assert_eq!(c.today.starts, millis(at("2025-12-08T05:00:00Z")));
        assert_eq!(c.tomorrow.starts, millis(at("2025-12-09T05:00:00Z")));
    }

    #[test]
    fn a_day_is_23_hours_when_the_clocks_go_forward() {
        let s = state(&zone("America/New_York"), at("2025-03-09T12:00:00Z"));
        let c = clock(&s);
        assert_eq!(c.tomorrow.starts.0 - c.today.starts.0, 23 * 3_600_000);
    }

    /// Clocks go forward at 00:00 on the second Sunday of March (the gap swallows midnight)
    /// and back at 01:00 daylight time on the first Sunday of November (midnight happens twice).
    fn rule_zone() -> TimeZone {
        TimeZone::posix("CST5CDT,M3.2.0/0,M11.1.0/1").unwrap()
    }

    #[test]
    fn a_midnight_that_does_not_exist_starts_at_one() {
        let s = state(&rule_zone(), at("2025-03-08T15:00:00Z"));
        let c = clock(&s);
        assert_eq!(c.tomorrow.date, "9 March");
        assert_eq!(c.tomorrow.starts, millis(at("2025-03-09T05:00:00Z")));
    }

    #[test]
    fn a_day_is_25_hours_when_the_clocks_go_back() {
        let s = state(&rule_zone(), at("2025-11-02T12:00:00Z"));
        let c = clock(&s);
        assert_eq!(c.tomorrow.starts.0 - c.today.starts.0, 25 * 3_600_000);
    }

    #[test]
    fn a_midnight_that_happens_twice_takes_the_earlier() {
        let s = state(&rule_zone(), at("2025-11-01T15:00:00Z"));
        let c = clock(&s);
        assert_eq!(c.tomorrow.date, "2 November");
        assert_eq!(c.tomorrow.starts, millis(at("2025-11-02T04:00:00Z")));
    }

    #[test]
    fn a_change_at_now_is_already_in_force() {
        let s = state(&rule_zone(), at("2025-03-09T05:00:00Z"));
        let tz = s.state().context.tz;
        // The next change is in November, past the horizon.
        assert_eq!((tz.offset_s, tz.next), (-4 * 3600, None));
    }

    #[test]
    fn a_change_exactly_at_the_horizon_is_not_sent() {
        // Tomorrow is the 8th, which ends at the 9th's start: the instant of the change.
        let s = state(&rule_zone(), at("2025-03-07T12:00:00Z"));
        assert_eq!(s.state().context.tz.next, None);
        // A moment later the 9th is tomorrow, and the change falls inside it.
        let s = state(&rule_zone(), at("2025-03-08T12:00:00Z"));
        assert!(s.state().context.tz.next.is_some());
    }

    #[test]
    fn a_transition_that_keeps_the_offset_is_not_a_change() {
        // Only the abbreviation differs between the two halves of the year.
        let z = TimeZone::posix("AAA5BBB5,M3.2.0/0,M11.1.0/1").unwrap();
        let now = at("2025-03-08T12:00:00Z");
        let s = state(&z, now);
        assert_eq!(s.state().context.tz.next, None);
        assert_eq!(next_change(&z, now), at("2025-03-09T05:00:00Z"));
    }

    #[test]
    fn the_year_turns() {
        let s = state(&zone("America/New_York"), at("2025-12-31T15:00:00Z"));
        let c = clock(&s);
        assert_eq!(c.today.date, "31 December");
        assert_eq!(c.tomorrow.date, "1 January");
    }

    #[test]
    fn the_offset_and_its_next_change() {
        let s = state(&zone("America/New_York"), at("2025-03-09T06:00:00Z"));
        let tz = s.state().context.tz;
        assert_eq!(tz.offset_s, -5 * 3600);
        assert_eq!(
            tz.next,
            Some(TimeZoneChange {
                at: millis(at("2025-03-09T07:00:00Z")),
                offset_s: -4 * 3600
            })
        );
    }

    #[test]
    fn a_change_after_tomorrow_is_not_sent() {
        // The change is early on the 9th. Two days before, tomorrow ends before it.
        let z = zone("America/New_York");
        let s = state(&z, at("2025-03-07T12:00:00Z"));
        assert_eq!(s.state().context.tz.next, None);
        let s = state(&z, at("2025-03-08T12:00:00Z"));
        assert!(s.state().context.tz.next.is_some());
    }

    #[test]
    fn a_zone_with_no_changes_has_no_next() {
        let s = state(&zone("Asia/Kolkata"), at("2025-03-09T12:00:00Z"));
        let tz = s.state().context.tz;
        assert_eq!((tz.offset_s, tz.next), (19_800, None));
    }

    #[test]
    fn next_change_is_the_earlier() {
        let z = zone("America/New_York");
        // Midnight comes first.
        assert_eq!(
            next_change(&z, at("2025-12-09T03:00:00Z")),
            at("2025-12-09T05:00:00Z")
        );
        // The change at 02:00 comes before the next midnight.
        assert_eq!(
            next_change(&z, at("2025-03-09T06:00:00Z")),
            at("2025-03-09T07:00:00Z")
        );
        // No changes: midnight.
        assert_eq!(
            next_change(&zone("Asia/Kolkata"), at("2025-03-09T12:00:00Z")),
            at("2025-03-09T18:30:00Z")
        );
    }
}
