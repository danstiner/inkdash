//! What the add-on sends the device, from the home's time zone and an instant.
//!
//! Every `now` must be well inside jiff's range: the `expect`s panic at its edge.

use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use protocol::weather::Forecast;
use protocol::{
    Clock, Context, DashState, Day, LayoutId, Slot, Slots, TimeZoneChange, UtcMillis, UtcSeconds,
    Widget, overview,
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
    /// The labels of the home's today and tomorrow at `now`, or why the days' starts cannot go
    /// on the wire.
    pub fn at(zone: &TimeZone, now: Timestamp) -> Result<Self, Refused> {
        let today = date_at(zone, now);
        Ok(ClockLabels {
            today: DayLabels::of(zone, today)?,
            tomorrow: DayLabels::of(zone, day_after(today))?,
        })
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
    starts: UtcSeconds,
    weekday: String,
    date: String,
}

impl DayLabels {
    fn of(zone: &TimeZone, date: Date) -> Result<Self, Refused> {
        Ok(DayLabels {
            starts: seconds(start_of(zone, date))?,
            weekday: display(&date.strftime("%A").to_string()),
            date: display(&date.strftime("%-d %B").to_string()),
        })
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

/// What the device cannot be told: the wire holds instants in whole seconds and offsets in
/// whole minutes, and the add-on does not round either.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// An offset of this many seconds is not a whole number of minutes.
    Offset(i32),
    /// An offset of this many seconds is a whole number of minutes, but too many for an `i16`.
    OffsetRange(i32),
    /// An instant with a fraction of a second.
    Fraction(Timestamp),
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::Offset(s) => {
                write!(f, "a UTC offset of {s} s is not a whole number of minutes")
            }
            Refused::OffsetRange(s) => {
                write!(
                    f,
                    "a UTC offset of {s} s is more minutes than the wire holds"
                )
            }
            Refused::Fraction(t) => write!(f, "the instant {t} has a fraction of a second"),
        }
    }
}

impl std::error::Error for Refused {}

/// `t` in whole seconds, or `Refused` when it has a fraction of one.
fn seconds(t: Timestamp) -> Result<UtcSeconds, Refused> {
    match t.subsec_nanosecond() {
        0 => Ok(UtcSeconds(t.as_second())),
        _ => Err(Refused::Fraction(t)),
    }
}

/// `seconds` of offset in whole minutes, or `Refused` when it is not a whole number of them or
/// they do not fit.
fn minutes(seconds: i32) -> Result<i16, Refused> {
    if seconds % 60 != 0 {
        return Err(Refused::Offset(seconds));
    }
    i16::try_from(seconds / 60).map_err(|_| Refused::OffsetRange(seconds))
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
///
/// Fails when the offset is not whole minutes or the change has a fraction of a second.
pub fn context(zone: &TimeZone, now: Timestamp) -> Result<Context, Refused> {
    let ends = start_of(zone, day_after(day_after(date_at(zone, now))));
    let next = next_offset_change(zone, now, ends)
        .map(|(at, offset_s)| {
            Ok(TimeZoneChange {
                at: seconds(at)?,
                offset_min: minutes(offset_s)?,
            })
        })
        .transpose()?;
    Ok(Context {
        now: millis(now),
        tz: protocol::TimeZone {
            offset_min: minutes(zone.to_offset(now).seconds())?,
            next,
        },
    })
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

    fn labels(zone: &TimeZone, now: Timestamp) -> ClockLabels {
        ClockLabels::at(zone, now).unwrap()
    }

    fn context(zone: &TimeZone, now: Timestamp) -> Context {
        super::context(zone, now).unwrap()
    }

    /// `t` in whole seconds.
    fn secs(t: Timestamp) -> UtcSeconds {
        UtcSeconds(t.as_second())
    }

    #[test]
    fn the_state_is_the_overview_layout_with_the_clock_in_top_1() {
        let z = zone("America/New_York");
        let now = at("2025-12-09T03:00:00Z");
        let l = labels(&z, now);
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
        let l = labels(&z, now);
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
    fn today_and_tomorrow_from_the_home_date() {
        // Still the 8th in New York.
        let l = labels(&zone("America/New_York"), at("2025-12-09T03:00:00Z"));
        let c = l.clock();
        assert_eq!((c.today.weekday, c.today.date), ("Monday", "8 December"));
        assert_eq!(
            (c.tomorrow.weekday, c.tomorrow.date),
            ("Tuesday", "9 December")
        );
    }

    #[test]
    fn the_labels_are_prepared() {
        let l = labels(&zone("America/New_York"), at("2025-12-09T03:00:00Z"));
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
        let l = labels(&zone("America/New_York"), at("2025-12-09T03:00:00Z"));
        let c = l.clock();
        assert_eq!(c.today.starts, secs(at("2025-12-08T05:00:00Z")));
        assert_eq!(c.tomorrow.starts, secs(at("2025-12-09T05:00:00Z")));
    }

    #[test]
    fn a_day_is_23_hours_when_the_clocks_go_forward() {
        let l = labels(&zone("America/New_York"), at("2025-03-09T12:00:00Z"));
        let c = l.clock();
        assert_eq!(c.tomorrow.starts.0 - c.today.starts.0, 23 * 3_600);
    }

    /// Forward at 00:00, so that day has no midnight; back at 01:00, so that day has two.
    fn rule_zone() -> TimeZone {
        TimeZone::posix("CST5CDT,M3.2.0/0,M11.1.0/1").unwrap()
    }

    #[test]
    fn a_midnight_that_does_not_exist_starts_at_one() {
        let l = labels(&rule_zone(), at("2025-03-08T15:00:00Z"));
        let c = l.clock();
        assert_eq!(c.tomorrow.date, "9 March");
        assert_eq!(c.tomorrow.starts, secs(at("2025-03-09T05:00:00Z")));
    }

    #[test]
    fn a_day_is_25_hours_when_the_clocks_go_back() {
        let l = labels(&rule_zone(), at("2025-11-02T12:00:00Z"));
        let c = l.clock();
        assert_eq!(c.tomorrow.starts.0 - c.today.starts.0, 25 * 3_600);
    }

    #[test]
    fn a_midnight_that_happens_twice_takes_the_earlier() {
        let l = labels(&rule_zone(), at("2025-11-01T15:00:00Z"));
        let c = l.clock();
        assert_eq!(c.tomorrow.date, "2 November");
        assert_eq!(c.tomorrow.starts, secs(at("2025-11-02T04:00:00Z")));
    }

    #[test]
    fn a_change_at_now_is_already_in_force() {
        let tz = context(&rule_zone(), at("2025-03-09T05:00:00Z")).tz;
        assert_eq!((tz.offset_min, tz.next), (-4 * 60, None));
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
        let l = labels(&zone("America/New_York"), at("2025-12-31T15:00:00Z"));
        let c = l.clock();
        assert_eq!(c.today.date, "31 December");
        assert_eq!(c.tomorrow.date, "1 January");
    }

    #[test]
    fn the_offset_and_its_next_change() {
        let tz = context(&zone("America/New_York"), at("2025-03-09T06:00:00Z")).tz;
        assert_eq!(tz.offset_min, -5 * 60);
        assert_eq!(
            tz.next,
            Some(TimeZoneChange {
                at: secs(at("2025-03-09T07:00:00Z")),
                offset_min: -4 * 60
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
        assert_eq!((tz.offset_min, tz.next), (330, None));
    }

    #[test]
    fn offsets_go_out_in_whole_minutes() {
        let offset = |name, now| context(&zone(name), at(now)).tz.offset_min;
        assert_eq!(offset("America/New_York", "2025-12-09T12:00:00Z"), -300);
        assert_eq!(offset("America/New_York", "2025-07-09T12:00:00Z"), -240);
        assert_eq!(offset("Asia/Kolkata", "2025-12-09T12:00:00Z"), 330);
        assert_eq!(offset("Asia/Kathmandu", "2025-12-09T12:00:00Z"), 345);
    }

    #[test]
    fn an_offset_that_is_not_whole_minutes_is_refused() {
        let off = jiff::tz::Offset::from_seconds(19_801).unwrap();
        let fixed = TimeZone::fixed(off);
        let now = at("2025-12-09T12:00:00Z");
        assert_eq!(super::context(&fixed, now), Err(Refused::Offset(19_801)));
        // A zone that is whole minutes now but changes to one that is not.
        let changing = TimeZone::posix("AAA5BBB4:00:30,M3.2.0/0,M11.1.0/1").unwrap();
        let before = at("2025-03-08T12:00:00Z");
        assert_eq!(
            super::context(&changing, before),
            Err(Refused::Offset(-14_430))
        );
        assert_eq!(minutes(-19_800), Ok(-330));
        assert_eq!(minutes(-19_801), Err(Refused::Offset(-19_801)));
        assert_eq!(minutes(60 * i32::from(i16::MAX)), Ok(i16::MAX));
        assert_eq!(
            minutes(60 * (i32::from(i16::MAX) + 1)),
            Err(Refused::OffsetRange(60 * (i32::from(i16::MAX) + 1)))
        );
    }

    #[test]
    fn an_instant_with_a_fraction_of_a_second_is_refused() {
        let whole = Timestamp::new(1_765_272_900, 0).unwrap();
        let part = Timestamp::new(1_765_272_900, 1).unwrap();
        assert_eq!(seconds(whole), Ok(UtcSeconds(1_765_272_900)));
        assert_eq!(seconds(part), Err(Refused::Fraction(part)));
        // Before 1970 too: -1 s and a fraction is a second and a half of a second.
        let before = Timestamp::new(-2, 500_000_000).unwrap();
        assert_eq!(seconds(before), Err(Refused::Fraction(before)));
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
