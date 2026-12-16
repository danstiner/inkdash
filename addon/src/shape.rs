//! What the add-on sends the device, from the home's time zone and an instant.
//!
//! Every `now` must be well inside jiff's range: the `expect`s panic at its edge.

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};
use protocol::weather::Forecast;
use protocol::{
    Clock, Context, DashState, Day, LayoutId, Slot, Slots, TimeZoneChange, UtcMillis, Widget,
    overview,
};

use crate::ha::forecast::Period;
use crate::ha::states::State;
use crate::text::display;
use crate::weather;

/// The clock's labels for today and tomorrow. It owns the text that [`Clock`] borrows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClockLabels {
    today: DayLabels,
    tomorrow: DayLabels,
}

impl ClockLabels {
    /// The labels of the home's today and tomorrow at `now`.
    pub fn at(zone: &TimeZone, now: Timestamp) -> Self {
        let today = date_at(zone, now);
        ClockLabels {
            today: DayLabels::of(zone, today),
            tomorrow: DayLabels::of(zone, day_after(today)),
        }
    }

    /// The clock widget, borrowing these labels.
    pub fn clock(&self) -> Clock<'_> {
        Clock {
            today: self.today.day(),
            tomorrow: self.tomorrow.day(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct DayLabels {
    starts: UtcMillis,
    weekday: String,
    date: String,
}

impl DayLabels {
    fn of(zone: &TimeZone, date: Date) -> Self {
        DayLabels {
            starts: millis(start_of(zone, date)),
            weekday: display(&date.strftime("%A").to_string()),
            date: display(&date.strftime("%-d %B").to_string()),
        }
    }

    fn day(&self) -> Day<'_> {
        Day {
            starts: self.starts,
            weekday: &self.weekday,
            date: &self.date,
        }
    }
}

fn millis(t: Timestamp) -> UtcMillis {
    UtcMillis(t.as_millisecond())
}

/// The home's date at `now`.
fn date_at(zone: &TimeZone, now: Timestamp) -> Date {
    zone.to_datetime(now).date()
}

/// The first instant of `date` that exists: a clock change can skip midnight.
fn start_of(zone: &TimeZone, date: Date) -> Timestamp {
    date.to_zoned_datetime(zone.clone())
        .expect("a date near now is in range")
        .timestamp()
}

fn day_after(date: Date) -> Date {
    date.tomorrow().expect("a date near now has a next day")
}

/// The next offset change before `before`. Other transitions are skipped: the device is sent
/// only offsets. The search stops at `before`, as a zone's rules can repeat for thousands of years.
fn next_offset_change(
    zone: &TimeZone,
    now: Timestamp,
    before: Timestamp,
) -> Option<(Timestamp, i32)> {
    let current = zone.to_offset(now);
    zone.following(now)
        .take_while(|t| t.timestamp() < before)
        .find(|t| t.offset() != current)
        .map(|t| (t.timestamp(), t.offset().seconds()))
}

/// `now` and the home's offset. `next` is sent only if it falls before tomorrow ends: by
/// then a new state is sent, carrying any later change.
pub fn context(zone: &TimeZone, now: Timestamp) -> Context {
    let ends = start_of(zone, day_after(day_after(date_at(zone, now))));
    let next = next_offset_change(zone, now, ends).map(|(at, offset_s)| TimeZoneChange {
        at: millis(at),
        offset_s,
    });
    Context {
        now: millis(now),
        tz: protocol::TimeZone {
            offset_s: zone.to_offset(now).seconds(),
            next,
        },
    }
}

/// The context a device is told at `now` with the add-on's clock skewed by `skew_s` seconds,
/// which may be negative: the time and the zone offset in force then move together. The flag
/// keeps `skew_s` within a year, so the skewed time stays well inside jiff's range.
pub fn skewed_context(zone: &TimeZone, now: Timestamp, skew_s: i64) -> Context {
    let skewed = now
        .checked_add(SignedDuration::from_secs(skew_s))
        .expect("a skew within a year stays in range");
    context(zone, skewed)
}

/// The state to send: the overview layout, with the clock in the top row's wide slot and, when
/// there is one, the weather in the slot beside it.
pub fn state(context: Context, clock: Clock<'_>, weather: Option<Forecast>) -> DashState<'_> {
    let mut slots = vec![Slot {
        id: overview::TOP_1,
        widget: Widget::Clock(clock),
    }];
    slots.extend(weather.map(|forecast| Slot {
        id: overview::TOP_2,
        widget: Widget::Weather(forecast),
    }));
    DashState {
        context,
        layout: LayoutId::OVERVIEW,
        slots: Slots::from(slots),
        locale: None,
    }
}

/// The forecast starting on today's date in the home's zone at `now`, the same date the clock
/// shows. A reading that is stale at `now` is left out.
pub fn forecast(
    zone: &TimeZone,
    now: Timestamp,
    periods: &[Period],
    entity: Option<&State>,
) -> Forecast {
    let forecast = weather::forecast(periods, date_at(zone, now), zone, entity);
    weather::without_stale_reading(forecast, now)
}

/// When to send again: the next local midnight or offset change.
pub fn next_change(zone: &TimeZone, now: Timestamp) -> Timestamp {
    let midnight = start_of(zone, day_after(date_at(zone, now)));
    next_offset_change(zone, now, midnight).map_or(midnight, |(at, _)| at)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Zones are named for their rules only.
    fn zone(name: &str) -> TimeZone {
        TimeZone::get(name).unwrap()
    }

    fn at(s: &str) -> Timestamp {
        s.parse().unwrap()
    }

    #[test]
    fn the_state_is_the_overview_layout_with_the_clock_in_top_1() {
        let z = zone("America/New_York");
        let now = at("2025-12-09T03:00:00Z");
        let l = ClockLabels::at(&z, now);
        let s = state(context(&z, now), l.clock(), None);
        assert_eq!(s.context, context(&z, now));
        assert_eq!(s.layout, LayoutId::OVERVIEW);
        assert_eq!(
            s.slots.iter().collect::<Vec<_>>(),
            [Slot {
                id: overview::TOP_1,
                widget: Widget::Clock(l.clock()),
            }]
        );
    }

    #[test]
    fn the_weather_is_in_top_2_after_the_clock() {
        let z = zone("America/New_York");
        let now = at("2025-12-09T03:00:00Z");
        let l = ClockLabels::at(&z, now);
        let f = forecast(&z, now, &[], None);
        let s = state(context(&z, now), l.clock(), Some(f));
        assert_eq!(
            s.slots.iter().collect::<Vec<_>>(),
            [
                Slot {
                    id: overview::TOP_1,
                    widget: Widget::Clock(l.clock()),
                },
                Slot {
                    id: overview::TOP_2,
                    widget: Widget::Weather(f),
                },
            ]
        );
    }

    #[test]
    fn the_forecast_starts_on_the_homes_date() {
        // Still the 8th in New York, already the 9th in UTC.
        let now = at("2025-12-09T03:00:00Z");
        let in_new_york = forecast(&zone("America/New_York"), now, &[], None);
        let in_utc = forecast(&TimeZone::UTC, now, &[], None);
        assert_eq!(in_utc.date.0 - in_new_york.date.0, 1);
    }

    #[test]
    fn the_context_carries_now() {
        let now = at("2025-12-09T03:00:00Z");
        let c = context(&zone("America/New_York"), now);
        assert_eq!(c.now, UtcMillis(now.as_millisecond()));
    }

    #[test]
    fn a_skew_moves_the_time_either_way() {
        let (now, utc) = (at("2025-12-09T03:00:00Z"), &TimeZone::UTC);
        assert_eq!(skewed_context(utc, now, 0), context(utc, now));
        let ms = |s: &str| UtcMillis(at(s).as_millisecond());
        assert_eq!(skewed_context(utc, now, 90).now, ms("2025-12-09T03:01:30Z"));
        assert_eq!(
            skewed_context(utc, now, -90).now,
            ms("2025-12-09T02:58:30Z")
        );
    }

    #[test]
    fn a_skewed_context_has_the_offset_in_force_at_the_skewed_time() {
        // Half an hour after New York's clocks went forward, skewed back an hour: before the
        // change, so the offset is still standard time and the change is still to come.
        let z = zone("America/New_York");
        let c = skewed_context(&z, at("2026-03-08T07:30:00Z"), -3600);
        assert_eq!(
            c.now,
            UtcMillis(at("2026-03-08T06:30:00Z").as_millisecond())
        );
        assert_eq!(c.tz.offset_s, -5 * 3600);
        assert!(c.tz.next.is_some());
    }

    #[test]
    fn today_and_tomorrow_from_the_home_date() {
        // Still the 8th in New York.
        let l = ClockLabels::at(&zone("America/New_York"), at("2025-12-09T03:00:00Z"));
        let c = l.clock();
        assert_eq!((c.today.weekday, c.today.date), ("Monday", "8 December"));
        assert_eq!(
            (c.tomorrow.weekday, c.tomorrow.date),
            ("Tuesday", "9 December")
        );
    }

    #[test]
    fn the_labels_are_prepared() {
        let l = ClockLabels::at(&zone("America/New_York"), at("2025-12-09T03:00:00Z"));
        let c = l.clock();
        for label in [
            c.today.weekday,
            c.today.date,
            c.tomorrow.weekday,
            c.tomorrow.date,
        ] {
            assert_eq!(label, crate::text::display(label));
        }
    }

    #[test]
    fn a_day_starts_at_local_midnight_as_an_instant() {
        let l = ClockLabels::at(&zone("America/New_York"), at("2025-12-09T03:00:00Z"));
        let c = l.clock();
        assert_eq!(c.today.starts, millis(at("2025-12-08T05:00:00Z")));
        assert_eq!(c.tomorrow.starts, millis(at("2025-12-09T05:00:00Z")));
    }

    #[test]
    fn a_day_is_23_hours_when_the_clocks_go_forward() {
        let l = ClockLabels::at(&zone("America/New_York"), at("2025-03-09T12:00:00Z"));
        let c = l.clock();
        assert_eq!(c.tomorrow.starts.0 - c.today.starts.0, 23 * 3_600_000);
    }

    /// Forward at 00:00, so that day has no midnight; back at 01:00, so that day has two.
    fn rule_zone() -> TimeZone {
        TimeZone::posix("CST5CDT,M3.2.0/0,M11.1.0/1").unwrap()
    }

    #[test]
    fn a_midnight_that_does_not_exist_starts_at_one() {
        let l = ClockLabels::at(&rule_zone(), at("2025-03-08T15:00:00Z"));
        let c = l.clock();
        assert_eq!(c.tomorrow.date, "9 March");
        assert_eq!(c.tomorrow.starts, millis(at("2025-03-09T05:00:00Z")));
    }

    #[test]
    fn a_day_is_25_hours_when_the_clocks_go_back() {
        let l = ClockLabels::at(&rule_zone(), at("2025-11-02T12:00:00Z"));
        let c = l.clock();
        assert_eq!(c.tomorrow.starts.0 - c.today.starts.0, 25 * 3_600_000);
    }

    #[test]
    fn a_midnight_that_happens_twice_takes_the_earlier() {
        let l = ClockLabels::at(&rule_zone(), at("2025-11-01T15:00:00Z"));
        let c = l.clock();
        assert_eq!(c.tomorrow.date, "2 November");
        assert_eq!(c.tomorrow.starts, millis(at("2025-11-02T04:00:00Z")));
    }

    #[test]
    fn a_change_at_now_is_already_in_force() {
        let tz = context(&rule_zone(), at("2025-03-09T05:00:00Z")).tz;
        assert_eq!((tz.offset_s, tz.next), (-4 * 3600, None));
    }

    #[test]
    fn a_change_exactly_at_the_horizon_is_not_sent() {
        // Tomorrow, the 8th, ends at the instant of the change.
        assert_eq!(
            context(&rule_zone(), at("2025-03-07T12:00:00Z")).tz.next,
            None
        );
        assert!(
            context(&rule_zone(), at("2025-03-08T12:00:00Z"))
                .tz
                .next
                .is_some()
        );
    }

    #[test]
    fn a_transition_that_keeps_the_offset_is_not_a_change() {
        let z = TimeZone::posix("AAA5BBB5,M3.2.0/0,M11.1.0/1").unwrap();
        let now = at("2025-03-08T12:00:00Z");
        assert_eq!(context(&z, now).tz.next, None);
        assert_eq!(next_change(&z, now), at("2025-03-09T05:00:00Z"));
    }

    #[test]
    fn the_year_turns() {
        let l = ClockLabels::at(&zone("America/New_York"), at("2025-12-31T15:00:00Z"));
        let c = l.clock();
        assert_eq!(c.today.date, "31 December");
        assert_eq!(c.tomorrow.date, "1 January");
    }

    #[test]
    fn the_offset_and_its_next_change() {
        let tz = context(&zone("America/New_York"), at("2025-03-09T06:00:00Z")).tz;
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
        let z = zone("America/New_York");
        assert_eq!(context(&z, at("2025-03-07T12:00:00Z")).tz.next, None);
        assert!(context(&z, at("2025-03-08T12:00:00Z")).tz.next.is_some());
    }

    #[test]
    fn a_zone_with_no_changes_has_no_next() {
        let tz = context(&zone("Asia/Kolkata"), at("2025-03-09T12:00:00Z")).tz;
        assert_eq!((tz.offset_s, tz.next), (19_800, None));
    }

    #[test]
    fn next_change_is_the_earlier() {
        let z = zone("America/New_York");
        // Midnight is first.
        assert_eq!(
            next_change(&z, at("2025-12-09T03:00:00Z")),
            at("2025-12-09T05:00:00Z")
        );
        // The change is first.
        assert_eq!(
            next_change(&z, at("2025-03-09T06:00:00Z")),
            at("2025-03-09T07:00:00Z")
        );
        assert_eq!(
            next_change(&zone("Asia/Kolkata"), at("2025-03-09T12:00:00Z")),
            at("2025-03-09T18:30:00Z")
        );
    }
}
