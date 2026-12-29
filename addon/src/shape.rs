//! What the add-on sends the device, from the home's time zone and an instant.
//!
//! Every `now` must be well inside jiff's range: the `expect`s panic at its edge.

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Span, Timestamp};
use protocol::calendar::{Calendar, DAYS_MAX};
use protocol::weather::Forecast;
use protocol::{
    Clock, Context, DashState, Day, LayoutId, Showcase, Slot, SlotId, Slots, TimeZoneChange,
    TodoList, UtcMillis, UtcSeconds, Widget, overview,
};

use crate::ha::forecast::Period;
use crate::ha::states::State;
use crate::text::display;
use crate::weather;
use crate::widgets::{Fixed, FixedWidget};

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

/// The calendar's window: the home's local days from today's, [`DAYS_MAX`] of them.
struct Window {
    /// The first instant of today.
    starts: Timestamp,
    /// The first instant after the last day.
    ends: Timestamp,
}

impl Window {
    fn at(zone: &TimeZone, now: Timestamp) -> Self {
        let today = date_at(zone, now);
        let after = today
            .checked_add(Span::new().days(DAYS_MAX as i64))
            .expect("a date near now has a date a few days on");
        Window {
            starts: start_of(zone, today),
            ends: start_of(zone, after),
        }
    }
}

/// `now` and the home's time zone: the offset in force when today starts, and the first change of
/// offset after that, which may be before `now`, if it falls before the calendar's window ends.
/// The device takes the offset by the instant, so the clock reads the offset in force now, and
/// it splits the days of the window as the home does. A later change in the window is left to
/// [`calendar_days`], and the next state sent at midnight carries any change past it.
///
/// A zone cannot carry two changes. If today has a second change and `now` is at or after it,
/// the zone is the offset at `now` and the next change after it instead, so the clock stays
/// right and the days before the change are left to [`calendar_days`].
pub fn context(zone: &TimeZone, now: Timestamp) -> Context {
    Context {
        now: millis(now),
        tz: wire_zone(zone, now),
    }
}

fn wire_zone(zone: &TimeZone, now: Timestamp) -> protocol::TimeZone {
    let window = Window::at(zone, now);
    let mut changes = offset_changes(zone, window.starts, window.ends);
    let first = changes.next();
    let second_is_past = changes.next().is_some_and(|(second, _)| second <= now);
    let (from, next) = if second_is_past {
        (now, offset_changes(zone, now, window.ends).next())
    } else {
        (window.starts, first)
    };
    protocol::TimeZone {
        offset_s: zone.to_offset(from).seconds(),
        next: next.map(|(at, offset_s)| TimeZoneChange {
            at: UtcSeconds(at.as_second()),
            offset_s,
        }),
    }
}

/// How many of the calendar's days, from today, the [`context`]'s zone splits as the home's zone
/// does, so that the device and the add-on put every event of those days on the day the home
/// does. A day counts if the zone starts the next one at the instant the home's zone does, and
/// today counts if the zone starts it no later than the home's zone does. Today starts in the
/// home's zone, which can be before `now`. A window with a second change leaves the days before
/// the one that holds it, and none if that is today.
pub fn calendar_days(zone: &TimeZone, now: Timestamp) -> usize {
    let sent = wire_zone(zone, now);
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
/// in the slot beside it, and the calendars, the actions widgets, the to-do list and the
/// showcase in their slots, each where it is given.
pub fn state<'a>(
    context: Context,
    clock: Option<Clock<'a>>,
    weather: Option<Forecast<'a>>,
    calendars: Vec<(SlotId, Calendar<'a>)>,
    fixed: &'a [FixedWidget],
    todo: Option<(SlotId, TodoList<'a>)>,
    showcase: Option<(SlotId, Showcase<'a>)>,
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
    slots.extend(fixed.iter().map(|w| Slot {
        id: w.slot,
        widget: match &w.kind {
            Fixed::Actions(buttons) => Widget::Actions(buttons.as_slice().into()),
            Fixed::Timers => Widget::Timers,
        },
    }));
    slots.extend(todo.map(|(id, list)| Slot {
        id,
        widget: Widget::Todo(list),
    }));
    slots.extend(showcase.map(|(id, showcase)| Slot {
        id,
        widget: Widget::Showcase(showcase),
    }));
    DashState {
        context,
        layout: LayoutId::OVERVIEW,
        slots: Slots::from(slots),
        locale: None,
        timers: None,
    }
}

/// The forecast starting on today's date in the home's zone at `now`, the same date the clock
/// shows. A reading that is stale at `now` is left out.
pub fn forecast(
    zone: &TimeZone,
    now: Timestamp,
    periods: &[Period],
    entity: Option<&State>,
) -> Forecast<'static> {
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
    use protocol::Action;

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
    fn the_state_is_the_overview_layout_with_the_clock_in_top_1_and_the_weather_in_top_2() {
        let z = zone("America/New_York");
        let now = at("2025-12-09T03:00:00Z");
        let l = ClockLabels::at(&z, now);
        let s = state(
            context(&z, now),
            Some(l.clock()),
            None,
            Vec::new(),
            &[],
            None,
            None,
        );
        assert_eq!(s.context, context(&z, now));
        assert_eq!(s.layout, LayoutId::OVERVIEW);
        assert_eq!(
            s.slots.iter().collect::<Vec<_>>(),
            [Slot {
                id: overview::TOP_1,
                widget: Widget::Clock(l.clock()),
            }]
        );
        // The weather follows the clock, in Top 2.
        let f = forecast(&z, now, &[], None);
        let s = state(
            context(&z, now),
            Some(l.clock()),
            Some(f),
            Vec::new(),
            &[],
            None,
            None,
        );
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
        // An actions widget is in the slot the option gave it, with its buttons.
        let actions = [FixedWidget {
            slot: overview::BOTTOM_2,
            kind: Fixed::Actions(vec![Action::Cook]),
        }];
        let s = state(
            context(&z, now),
            None,
            None,
            Vec::new(),
            &actions,
            None,
            None,
        );
        assert_eq!(
            s.slots.iter().collect::<Vec<_>>(),
            [Slot {
                id: overview::BOTTOM_2,
                widget: Widget::Actions([Action::Cook][..].into()),
            }]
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
    fn today_and_tomorrow_from_the_home_date() {
        // Still the 8th in New York.
        let l = ClockLabels::at(&zone("America/New_York"), at("2025-12-09T03:00:00Z"));
        let c = l.clock();
        assert_eq!((c.today.weekday, c.today.date), ("Monday", "8 December"));
        assert_eq!(
            (c.tomorrow.weekday, c.tomorrow.date),
            ("Tuesday", "9 December")
        );
        // The year turns.
        let l = ClockLabels::at(&zone("America/New_York"), at("2025-12-31T15:00:00Z"));
        let c = l.clock();
        assert_eq!(c.today.date, "31 December");
        assert_eq!(c.tomorrow.date, "1 January");
    }

    #[test]
    fn a_day_starts_at_local_midnight_as_an_instant() {
        let l = ClockLabels::at(&zone("America/New_York"), at("2025-12-09T03:00:00Z"));
        let c = l.clock();
        assert_eq!(c.today.starts, secs(at("2025-12-08T05:00:00Z")));
        assert_eq!(c.tomorrow.starts, secs(at("2025-12-09T05:00:00Z")));
    }

    #[test]
    fn a_day_is_23_or_25_hours_when_the_clocks_change() {
        let l = ClockLabels::at(&zone("America/New_York"), at("2025-03-09T12:00:00Z"));
        let c = l.clock();
        assert_eq!(c.tomorrow.starts.0 - c.today.starts.0, 23 * 3_600);
        // And 25 hours when they go back, in a zone whose midnight happens twice.
        let l = ClockLabels::at(&rule_zone(), at("2025-11-02T12:00:00Z"));
        let c = l.clock();
        assert_eq!(c.tomorrow.starts.0 - c.today.starts.0, 25 * 3_600);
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
    fn a_transition_that_keeps_the_offset_is_not_a_change() {
        let z = TimeZone::posix("AAA5BBB5,M3.2.0/0,M11.1.0/1").unwrap();
        let now = at("2025-03-08T12:00:00Z");
        assert_eq!(context(&z, now).tz.next, None);
        assert_eq!(next_change(&z, now), at("2025-03-09T05:00:00Z"));
    }

    #[test]
    fn the_offset_and_its_next_change() {
        let now = at("2025-03-09T06:00:00Z");
        // The context carries now, in milliseconds.
        assert_eq!(
            context(&zone("America/New_York"), now).now,
            UtcMillis(now.as_millisecond())
        );
        let tz = context(&zone("America/New_York"), now).tz;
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
    fn the_horizon_is_the_end_of_the_calendars_window() {
        let z = zone("America/New_York");
        // Four local days from the 6th end at the 10th's midnight; the change is three days on.
        let tz = context(&z, at("2025-03-06T12:00:00Z")).tz;
        assert_eq!(tz.next.unwrap().at, secs(at("2025-03-09T07:00:00Z")));
        // From the 5th the window ends at the 9th's midnight, before the change.
        assert_eq!(context(&z, at("2025-03-05T12:00:00Z")).tz.next, None);
        // In the rule zone the change is at that midnight's instant: it is not sent.
        assert_eq!(
            context(&rule_zone(), at("2025-03-05T12:00:00Z")).tz.next,
            None
        );
        assert!(
            context(&rule_zone(), at("2025-03-06T12:00:00Z"))
                .tz
                .next
                .is_some()
        );
    }

    #[test]
    fn a_change_earlier_today_is_carried_so_the_night_before_is_dated_right() {
        let z = zone("America/New_York");
        // 06:00 in New York, after the change at 02:00.
        let tz = context(&z, at("2025-03-09T10:00:00Z")).tz;
        assert_eq!(tz.offset_s, -5 * 3600);
        assert_eq!(tz.next.unwrap().at, secs(at("2025-03-09T07:00:00Z")));
        // 23:30 on the 8th is the 8th, and 03:30 on the 9th is the 9th.
        let eighth = protocol::Date((at("2025-03-08T12:00:00Z").as_second() / 86_400) as i32);
        assert_eq!(tz.date_at(secs(at("2025-03-09T04:30:00Z"))), eighth);
        assert_eq!(
            tz.date_at(secs(at("2025-03-09T07:30:00Z"))),
            eighth.saturating_add(1)
        );
    }

    /// Whether the context's zone puts every minute from today's start to a few hours past the
    /// first `days` days of the calendar in those days only if the home's zone does, and on the
    /// date the home's zone gives it.
    fn splits_alike(z: &TimeZone, now: Timestamp, days: usize) -> bool {
        let tz = context(z, now).tz;
        let epoch = Date::constant(1970, 1, 1);
        let today = date_at(z, now);
        let first = (today - epoch).get_days();
        let inside = |date: i32| (first..first + days as i32).contains(&date);
        let from = start_of(z, today);
        let to = start_of(z, today.checked_add(Span::new().days(days as i64)).unwrap())
            + jiff::SignedDuration::from_hours(3);
        let mut t = from;
        while t < to {
            let home = (z.to_datetime(t).date() - epoch).get_days();
            let wire = tz.date_at(secs(t)).0;
            if inside(home) != inside(wire) || (inside(home) && home != wire) {
                return false;
            }
            t += jiff::SignedDuration::from_secs(600);
        }
        true
    }

    /// The days are all the zone splits right: one more would not be.
    fn assert_the_days_are_the_ones_split_right(z: &TimeZone, now: &str) -> usize {
        let now = at(now);
        let days = calendar_days(z, now);
        assert!(splits_alike(z, now, days), "{days} days at {now}");
        if days < DAYS_MAX {
            assert!(!splits_alike(z, now, days + 1), "{} days", days + 1);
        }
        days
    }

    /// Whether the device's clock, with the zone sent at `now`, reads the home's local time.
    fn clock_is_right(z: &TimeZone, now: Timestamp) -> bool {
        let tz = context(z, now).tz;
        let home = z.to_datetime(now);
        let minute = home.hour() as u16 * 60 + home.minute() as u16;
        tz.minute_of_day_at(secs(now)) == minute
            && tz.date_at(secs(now)).0 == (home.date() - Date::constant(1970, 1, 1)).get_days()
    }

    #[test]
    fn on_a_real_change_day_and_the_days_before_it_the_clock_is_right_and_every_day_counts() {
        let z = TimeZone::posix("EST5EDT,M3.2.0,M11.1.0").unwrap();
        // The change days, the 9th of March and the 2nd of November, and the 3 days before.
        for first in ["2025-03-06T05:00:00Z", "2025-10-30T04:00:00Z"] {
            let (mut now, end) = (at(first), at(first) + jiff::SignedDuration::from_hours(96));
            while now < end {
                assert!(clock_is_right(&z, now), "the clock at {now}");
                if now.as_second() % 1800 == 0 {
                    let days = calendar_days(&z, now);
                    assert_eq!(days, DAYS_MAX, "days at {now}");
                    assert!(splits_alike(&z, now, days), "split at {now}");
                }
                now += jiff::SignedDuration::from_secs(60);
            }
        }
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
    fn two_changes_in_a_day_leave_the_clock_right() {
        // Forward at 01:00 and back at 23:00 on the Sunday, the 9th.
        let z = TimeZone::posix("AAA5BBB4,M3.2.0/1,M3.2.0/23").unwrap();
        let (mut now, end) = (at("2025-03-09T00:00:00Z"), at("2025-03-11T00:00:00Z"));
        while now < end {
            assert!(clock_is_right(&z, now), "the clock at {now}");
            now += jiff::SignedDuration::from_secs(300);
        }
        // 23:30 on the 9th, after both changes.
        let late = "2025-03-10T04:30:00Z";
        assert_eq!(context(&z, at(late)).tz.offset_s, -5 * 3600);
        assert_the_days_are_the_ones_split_right(&z, late);
        // Between them, and the day before.
        assert_the_days_are_the_ones_split_right(&z, "2025-03-09T16:00:00Z");
        assert_the_days_are_the_ones_split_right(&z, "2025-03-08T12:00:00Z");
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
        // A zone with no changes has no next.
        let tz = context(&zone("Asia/Kolkata"), at("2025-03-09T12:00:00Z")).tz;
        assert_eq!((tz.offset_s, tz.next), (19_800, None));
    }
}
