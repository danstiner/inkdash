//! What the add-on sends the device, from the home's time zone and an instant.
//!
//! Every `now` must be well inside jiff's range: the `expect`s panic at its edge.

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Span, Timestamp};
use protocol::calendar::{Calendar, DAYS_MAX};
use protocol::weather::Forecast;
use protocol::{
    Clock, Context, DashState, Day, LayoutId, Slot, SlotId, Slots, TimeZoneChange, UtcMillis,
    UtcSeconds, Widget, overview,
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
    starts: UtcSeconds,
    weekday: String,
    date: String,
}

impl DayLabels {
    fn of(zone: &TimeZone, date: Date) -> Self {
        DayLabels {
            starts: UtcSeconds(start_of(zone, date).as_second()),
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

/// The offset changes after `from` and before `before`, in order. Other transitions are skipped:
/// the device is sent only offsets. The search stops at `before`, as a zone's rules can repeat
/// for thousands of years.
fn offset_changes<'a>(
    zone: &'a TimeZone,
    from: Timestamp,
    before: Timestamp,
) -> impl Iterator<Item = (Timestamp, i32)> + 'a {
    let mut current = zone.to_offset(from);
    zone.following(from)
        .take_while(move |t| t.timestamp() < before)
        .filter_map(move |t| {
            let changed = t.offset() != current;
            current = t.offset();
            changed.then(|| (t.timestamp(), t.offset().seconds()))
        })
}

/// `now` and the home's offset. `next` is sent only if it falls before tomorrow ends: by
/// then a new state is sent, carrying any later change.
///
/// The device takes the offset by the instant, so the clock reads the offset in force now. It
/// also places the calendar's events by this zone, which [`calendar_days`] says how far to trust.
pub fn context(zone: &TimeZone, now: Timestamp) -> Context {
    let ends = start_of(zone, day_after(day_after(date_at(zone, now))));
    let next = offset_changes(zone, now, ends)
        .next()
        .map(|(at, offset_s)| TimeZoneChange {
            at: UtcSeconds(at.as_second()),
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

/// How many of the calendar's days, from today, the [`context`]'s zone splits as the home's zone
/// does, so that the device and the add-on put every event of those days on the day the home
/// does. A day counts if the zone starts the next one at the instant the home's zone does, and
/// today counts if the zone starts it no later than the home's zone does; today starts in the
/// home's zone, which can be before `now`.
pub fn calendar_days(zone: &TimeZone, now: Timestamp) -> usize {
    let sent = context(zone, now).tz;
    let today = date_at(zone, now);
    // Whether the zone starts `date` at the instant the home's zone does, or at or before it if
    // not `exactly`.
    let starts_like_home = |date: Date, exactly: bool| {
        let home = UtcSeconds(start_of(zone, date).as_second());
        let wire = protocol::Date((date - Date::constant(1970, 1, 1)).get_days());
        let start = sent.day_start(wire);
        if exactly {
            start == home
        } else {
            start <= home
        }
    };
    if !starts_like_home(today, false) {
        return 0;
    }
    (1..=DAYS_MAX)
        .take_while(|&n| {
            let date = today
                .checked_add(Span::new().days(n as i64))
                .expect("a date near now has a date a few days on");
            starts_like_home(date, true)
        })
        .count()
}

/// The state to send: the overview layout, with the clock in the top row's wide slot, the weather
/// in the slot beside it and the calendars in their slots, each where it is given.
pub fn state<'a>(
    context: Context,
    clock: Option<Clock<'a>>,
    weather: Option<Forecast>,
    calendars: Vec<(SlotId, Calendar<'a>)>,
) -> DashState<'a> {
    let mut slots = Vec::new();
    slots.extend(clock.map(|clock| Slot {
        id: overview::TOP_1,
        widget: Widget::Clock(clock),
    }));
    slots.extend(weather.map(|forecast| Slot {
        id: overview::TOP_2,
        widget: Widget::Weather(forecast),
    }));
    slots.extend(calendars.into_iter().map(|(id, calendar)| Slot {
        id,
        widget: Widget::Calendar(calendar),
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
    offset_changes(zone, now, midnight)
        .next()
        .map_or(midnight, |(at, _)| at)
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

    /// `t` in whole seconds.
    fn secs(t: Timestamp) -> UtcSeconds {
        UtcSeconds(t.as_second())
    }

    #[test]
    fn the_state_is_the_overview_layout_with_the_clock_in_top_1() {
        let z = zone("America/New_York");
        let now = at("2025-12-09T03:00:00Z");
        let l = ClockLabels::at(&z, now);
        let s = state(context(&z, now), Some(l.clock()), None, Vec::new());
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
        let s = state(context(&z, now), Some(l.clock()), Some(f), Vec::new());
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
        assert_eq!(c.today.starts, secs(at("2025-12-08T05:00:00Z")));
        assert_eq!(c.tomorrow.starts, secs(at("2025-12-09T05:00:00Z")));
    }

    #[test]
    fn a_day_is_23_hours_when_the_clocks_go_forward() {
        let l = ClockLabels::at(&zone("America/New_York"), at("2025-03-09T12:00:00Z"));
        let c = l.clock();
        assert_eq!(c.tomorrow.starts.0 - c.today.starts.0, 23 * 3_600);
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
        assert_eq!(c.tomorrow.starts, secs(at("2025-03-09T05:00:00Z")));
    }

    #[test]
    fn a_day_is_25_hours_when_the_clocks_go_back() {
        let l = ClockLabels::at(&rule_zone(), at("2025-11-02T12:00:00Z"));
        let c = l.clock();
        assert_eq!(c.tomorrow.starts.0 - c.today.starts.0, 25 * 3_600);
    }

    #[test]
    fn a_midnight_that_happens_twice_takes_the_earlier() {
        let l = ClockLabels::at(&rule_zone(), at("2025-11-01T15:00:00Z"));
        let c = l.clock();
        assert_eq!(c.tomorrow.date, "2 November");
        assert_eq!(c.tomorrow.starts, secs(at("2025-11-02T04:00:00Z")));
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
                at: UtcSeconds(at("2025-03-09T07:00:00Z").as_second()),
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
    fn the_offset_is_the_one_in_force_now() {
        let z = zone("America/New_York");
        // 06:00 in New York on the 9th, after the change at 02:00.
        let tz = context(&z, at("2025-03-09T10:00:00Z")).tz;
        assert_eq!((tz.offset_s, tz.next), (-4 * 3600, None));
    }

    /// Whether the context's zone puts every minute from today's start to a few hours past the
    /// first `days` days of the calendar in those days only if the home's zone does, and on the
    /// date the home's zone gives it.
    fn splits_alike(z: &TimeZone, now: Timestamp, days: usize) -> bool {
        let tz = context(z, now).tz;
        let epoch = Date::constant(1970, 1, 1);
        let first = (date_at(z, now) - epoch).get_days();
        let inside = |date: i32| (first..first + days as i32).contains(&date);
        let from = start_of(z, date_at(z, now));
        let to = start_of(
            z,
            date_at(z, now)
                .checked_add(Span::new().days(days as i64))
                .unwrap(),
        ) + jiff::SignedDuration::from_hours(3);
        let mut t = from;
        while t < to {
            let home = (z.to_datetime(t).date() - epoch).get_days();
            let wire = tz.date_at(secs(t)).0;
            if inside(home) != inside(wire) || (inside(home) && home != wire) {
                return false;
            }
            t += jiff::SignedDuration::from_secs(60);
        }
        true
    }

    /// The days are all the zone splits right: one more would not be.
    fn assert_the_days_are_the_ones_split_right(z: &TimeZone, now: &str) -> usize {
        let now = at(now);
        let days = calendar_days(z, now);
        assert!(splits_alike(z, now, days), "{days} days");
        if days < DAYS_MAX {
            assert!(!splits_alike(z, now, days + 1), "{} days", days + 1);
        }
        days
    }

    #[test]
    fn a_change_earlier_today_leaves_every_day() {
        let z = zone("America/New_York");
        let days = assert_the_days_are_the_ones_split_right(&z, "2025-03-09T10:00:00Z");
        assert_eq!(days, DAYS_MAX);
    }

    #[test]
    fn a_change_back_earlier_today_leaves_no_day() {
        // At 06:00 on the 2nd of November, the hour after midnight happened twice, and the zone
        // starts the day after the home does.
        let z = zone("America/New_York");
        let days = assert_the_days_are_the_ones_split_right(&z, "2025-11-02T11:00:00Z");
        assert_eq!(days, 0);
    }

    #[test]
    fn a_change_past_tomorrow_ends_the_days_before_it() {
        // The change is on the 9th: from the 7th the zone does not carry it.
        let z = zone("America/New_York");
        let days = assert_the_days_are_the_ones_split_right(&z, "2025-03-07T12:00:00Z");
        assert_eq!(days, 2);
        let days = assert_the_days_are_the_ones_split_right(&z, "2025-03-08T12:00:00Z");
        assert_eq!(days, DAYS_MAX);
    }

    /// Forward at 00:00 on a Sunday and back at 00:00 on the Monday: two changes a day apart.
    fn two_changes() -> TimeZone {
        TimeZone::posix("AAA5BBB4,M3.2.0/0,M3.2.1/0").unwrap()
    }

    #[test]
    fn a_second_change_in_the_window_ends_the_days_before_its_day() {
        let z = two_changes();
        for now in [
            "2025-03-08T12:00:00Z",
            "2025-03-06T12:00:00Z",
            "2025-03-05T12:00:00Z",
        ] {
            assert_the_days_are_the_ones_split_right(&z, now);
        }
        assert_eq!(calendar_days(&z, at("2025-03-08T12:00:00Z")), 1);
    }

    #[test]
    fn two_changes_in_a_day_leave_the_clock_the_offset_in_force_and_the_days_alike() {
        // Forward at 01:00 and back at 23:00 on the Sunday, the 9th.
        let z = TimeZone::posix("AAA5BBB4,M3.2.0/1,M3.2.0/23").unwrap();
        // 23:30 on the 9th, after both changes.
        let late = "2025-03-10T04:30:00Z";
        assert_eq!(context(&z, at(late)).tz.offset_s, -5 * 3600);
        assert_the_days_are_the_ones_split_right(&z, late);
        // 12:00, between them.
        let noon = "2025-03-09T16:00:00Z";
        assert_eq!(context(&z, at(noon)).tz.offset_s, -4 * 3600);
        assert_the_days_are_the_ones_split_right(&z, noon);
        assert_the_days_are_the_ones_split_right(&z, "2025-03-08T12:00:00Z");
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
