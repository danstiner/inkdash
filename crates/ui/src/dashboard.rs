//! What the dashboard says of what the device has seen. The caller fills a `Seen` from its
//! link to the add-on; nothing here reads a clock.

use std::cell::RefCell;
use std::time::Duration;

use protocol::calendar::{Calendar, Event, Events, When};
use protocol::weather::Forecast;
use protocol::{Clock, DashState, Date, Day, TimeZone, UtcMillis, UtcSeconds, Widget};

use slint::{ComponentHandle, Model};

use crate::App;
use crate::calendar_widget::Shown as Calendars;
use crate::clock::{self, Widest};
use crate::slots::{self, Layout};
use crate::weather::{self, View};
use crate::weather_widget::Shown;

const MINUTE_S: i64 = 60;

/// The default is a device that has seen nothing.
#[derive(Clone, Copy, Debug, Default)]
pub struct Seen<'a> {
    /// The last state heard.
    pub state: Option<&'a DashState<'a>>,
    /// The time by the device's clock, none before the clock was set.
    pub now: Option<UtcMillis>,
    /// The add-on has been out of reach long enough to say so (`link::confirm::offline`).
    pub offline: bool,
    /// An update is being fetched or installed.
    pub updating: bool,
}

/// The clock's text: the time, and the day the add-on sent.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClockText {
    /// The local time at `now`; empty before a state and a clock reading.
    pub time: String,
    /// `time` in its pieces: the hours, the separator and the minutes.
    pub hours: String,
    pub separator: String,
    pub minutes: String,
    /// The widest hours the format can show and the widest minutes, for the time's block.
    pub widest_hours: String,
    pub widest_minutes: String,
    pub weekday: String,
    pub date: String,
}

pub fn clock_text(seen: &Seen, widest: &mut Widest) -> ClockText {
    let day = shown(seen);
    let (time, widest_hours, widest_minutes) = match state_now(seen) {
        Some((state, now)) => {
            let minute = state.context.tz.minute_of_day_at(now);
            let locale = state.locale.as_ref();
            let time = clock::Time::at(locale, minute);
            let hours = widest.hours(locale).to_string();
            (time, hours, widest.minutes().to_string())
        }
        _ => Default::default(),
    };
    ClockText {
        time: time.whole(),
        hours: time.hours,
        separator: time.separator,
        minutes: time.minutes,
        widest_hours,
        widest_minutes,
        weekday: day.map_or("", |d| d.weekday).to_string(),
        date: day.map_or("", |d| d.date).to_string(),
    }
}

/// The sample home's events: two all-day ones and timed ones on its first day and the next,
/// one of them tentative, in the order of the wire.
static SAMPLE_EVENTS: [Event<'static>; 9] = {
    const fn all_day(date: i32, title: &'static str) -> Event<'static> {
        Event {
            when: When::AllDay {
                date: Date(date),
                days: 1,
            },
            tentative: false,
            title,
        }
    }
    const fn timed(
        date: i64,
        hour: i64,
        minute: i64,
        duration_min: u32,
        tentative: bool,
        title: &'static str,
    ) -> Event<'static> {
        Event {
            when: When::Timed {
                start: UtcSeconds(date * 86_400 + hour * 3_600 + minute * 60),
                duration_min,
            },
            tentative,
            title,
        }
    }
    [
        all_day(0, "Garden club"),
        all_day(1, "Ines visiting"),
        timed(0, 8, 30, 30, false, "Standup"),
        timed(0, 10, 15, 45, false, "Dentist"),
        timed(0, 12, 45, 60, false, "Lunch with Marta"),
        timed(0, 14, 30, 60, true, "Coffee with Jo"),
        timed(0, 16, 30, 90, false, "Parent evening"),
        timed(1, 9, 0, 60, false, "Design review"),
        timed(1, 18, 30, 120, false, "Dinner at Marta's"),
    ]
};

/// A made-up 12-hour home whose clock starts on a Thursday at the epoch, with a forecast from
/// that day and a reading at 09:00: for the pages the desktop writes, the goldens and the
/// tests. A device that has heard from no add-on shows no such home.
pub fn sample_state() -> DashState<'static> {
    use protocol::weather::{Condition, Reading};
    use protocol::{
        ClockFormat, Context, Date, HourFormat, LayoutId, Locale, Period, Slot, TimeFormat,
        overview,
    };
    const PERIODS: [Period; 2] = [
        Period {
            from: 0,
            label: "am",
        },
        Period {
            from: 720,
            label: "pm",
        },
    ];
    let day = |starts, weekday, date| Day {
        starts: UtcSeconds(starts),
        weekday,
        date,
    };
    let forecast_day = |condition, high, low| protocol::weather::Day {
        condition: Some(condition),
        high: Some(high),
        low: Some(low),
    };
    let forecast = Forecast {
        date: Date(0),
        days: [
            forecast_day(Condition::PartlyCloudy, 27, 16),
            forecast_day(Condition::Sunny, 29, 17),
            forecast_day(Condition::Rainy, 21, 14),
            forecast_day(Condition::Cloudy, 24, 15),
        ],
        current: Some(Reading {
            degrees: 23,
            observed: UtcSeconds(9 * 3600),
        }),
    };
    DashState {
        context: Context {
            now: UtcMillis(0),
            tz: TimeZone {
                offset_s: 0,
                next: None,
            },
        },
        layout: LayoutId::OVERVIEW,
        slots: vec![
            Slot {
                id: overview::TOP_1,
                widget: Widget::Clock(Clock {
                    today: day(0, "Thursday", "1 January"),
                    tomorrow: day(86_400, "Friday", "2 January"),
                }),
            },
            Slot {
                id: overview::TOP_2,
                widget: Widget::Weather(forecast),
            },
            Slot {
                id: overview::MIDDLE_1,
                widget: Widget::Calendar(Calendar {
                    date: Date(0),
                    days: 2,
                    event_counts: [6, 3, 0, 0],
                    events: Events::from(&SAMPLE_EVENTS[..]),
                }),
            },
        ]
        .into(),
        locale: Some(Locale {
            time: TimeFormat {
                pattern: "{h}:{mm} {p}",
                with_weekday: "{E} {h}:{mm} {p}",
                periods: PERIODS[..].into(),
                clock: ClockFormat {
                    hours: HourFormat::h,
                    separator: ":",
                },
            },
            ..Locale::FALLBACK
        }),
    }
}

/// `sample_state` at `minutes` past its start.
fn sample_seen<'a>(home: &'a DashState<'a>, minutes: i64) -> Seen<'a> {
    Seen {
        state: Some(home),
        now: Some(UtcMillis(home.context.now.0 + minutes * 60_000)),
        offline: false,
        updating: false,
    }
}

/// What the clock says in `sample_state` at 13:05, for a device to time `clock_text` on at
/// start-up.
pub fn sample_clock_text(widest: &mut Widest) -> ClockText {
    let home = sample_state();
    clock_text(&sample_seen(&home, 13 * 60 + 5), widest)
}

/// Sets each slot's widget, the clock's text, the weather's and the calendars' lines from what
/// the device has seen. Slint redraws only what a slot, a text or a line that changed holds.
pub fn show(
    app: &App,
    seen: &Seen,
    widest: &mut Widest,
    weather: &mut Shown,
    calendars: &mut Calendars,
) {
    let layout = Layout::of(seen.state);
    set_slots(app, &layout);
    let (text, shown) = (clock_text(seen, widest), app.global::<crate::ClockText>());
    // The separator and the minutes are one text, and the widest of them is measured for the
    // block. Their widths are measured when the format changes, not at each minute.
    let (rest, widest_rest) = (
        format!("{}{}", text.separator, text.minutes),
        format!("{}{}", text.separator, text.widest_minutes),
    );
    let (hours_width, rest_width) =
        widest.widths(&text.widest_hours, &widest_rest, |t| app.display_width(t));
    // The clock widget draws the offline mark when it is on screen and shows a time.
    let has_clock = layout.has_clock() && !text.hours.is_empty();
    shown.set_hours(text.hours.into());
    shown.set_rest(rest.into());
    shown.set_hours_width(hours_width);
    shown.set_rest_width(rest_width);
    shown.set_weekday(text.weekday.into());
    shown.set_date(text.date.into());
    let status = app.global::<crate::Status>();
    status.set_offline(seen.offline);
    status.set_updating(seen.updating);
    status.set_clock(has_clock);
    weather.update(weather_view(seen).as_ref());
    weather.apply(app);
    calendars.update(seen, &layout, |t| app.body_secondary_width(t));
    calendars.apply(app);
}

/// Sets the rows of the app's model that differ from `layout`: the model keeps its nine rows.
fn set_slots(app: &App, layout: &Layout) {
    let model = app.get_widgets();
    for (row, kind) in layout.widgets.iter().enumerate() {
        if model.row_data(row) != Some(*kind) {
            model.set_row_data(row, *kind);
        }
    }
}

/// Shows `sample_state` at 09:41. What is measured and built for it is kept for the next call
/// on this thread, so a later call, on this app or a new one, measures and allocates nothing
/// more.
pub fn show_sample(app: &App) {
    thread_local! {
        static SAMPLE: RefCell<Option<Sample>> = const { RefCell::new(None) };
    }
    SAMPLE.with_borrow_mut(|sample| {
        sample
            .get_or_insert_with(|| Sample::new(app))
            .show(app, 9 * 60 + 41)
    });
}

/// `sample_state` with what the widgets keep of it.
struct Sample {
    home: DashState<'static>,
    widest: Widest,
    weather: Shown,
    calendars: Calendars,
}

impl Sample {
    fn new(app: &App) -> Self {
        Sample {
            home: sample_state(),
            widest: Widest::new(app.measure_clock_digits()),
            weather: Shown::new(),
            calendars: Calendars::new(app, None),
        }
    }

    /// Shows the sample at `minute` of its first day. An app that was not given the sample
    /// before is given all of it.
    fn show(&mut self, app: &App, minute: i64) {
        if app.global::<crate::CalendarText>().get_slots().row_count() == 0 {
            self.weather.reinstall();
            self.calendars.reinstall();
        }
        show(
            app,
            &sample_seen(&self.home, minute),
            &mut self.widest,
            &mut self.weather,
            &mut self.calendars,
        );
    }
}

/// Shows `sample_state` at `minute` of its first day: the same call as a tick, for the bench.
pub fn show_sample_at(
    app: &App,
    widest: &mut Widest,
    weather: &mut Shown,
    calendars: &mut Calendars,
    minute: i64,
) {
    let home = sample_state();
    show(app, &sample_seen(&home, minute), widest, weather, calendars);
}

/// The clock's slot, Top 1: its digits and its names both lie inside it.
pub fn clock_slot(app: &App) -> render::Rect {
    let g = app.global::<crate::Grid>();
    render::Rect::new(
        g.invoke_left(0) as u16,
        g.get_top_y() as u16,
        g.invoke_span(8) as u16,
        g.get_top_height() as u16,
    )
}

/// The local date at `seen.now`; none before a state and a clock reading.
pub fn local_date(seen: &Seen) -> Option<Date> {
    let (state, now) = state_now(seen)?;
    Some(state.context.tz.date_at(now))
}

/// Whether the nightly cleanup is due: `today` is a later local day than `last_cleaned`, the
/// day of the last cleanup or of the first look. A clock that steps back or stays on the day
/// never makes it due again, and the labels, which come and go, do not matter.
pub fn cleanup_due(today: Date, last_cleaned: Option<Date>) -> bool {
    last_cleaned.is_some_and(|last| today > last)
}

/// Whether the dashboard is to be drawn again at `now`. `due` is the end of the minute drawn,
/// the one it was last drawn for, and it is drawn again once `now` reaches `due`.
///
/// A clock that was set back is before `due`. It holds the minute drawn while it is no more
/// than `HOLD_BEFORE_S` before that minute's start, and is drawn again when it is further
/// back.
///
/// With a time and no `due`, nothing was drawn for a time yet: it is drawn. With no time there
/// is nothing to draw for. The caller asks only while it has a state to draw.
pub fn needs_draw(due: Option<UtcSeconds>, now: Option<UtcSeconds>) -> bool {
    match (due, now) {
        (Some(due), Some(now)) => {
            let start = due - MINUTE_S;
            now >= due || now < start - HOLD_BEFORE_S
        }
        (None, Some(_)) => true,
        (_, None) => false,
    }
}

/// How far before the start of the minute drawn the clock may be while that minute holds.
///
/// The clock is set to the add-on's time at each contact. A clock that ran a little fast is
/// set back, and just after a minute turned that leaves it before the minute drawn. Drawing
/// for it would put the minute before on the panel and then the same minute again, so the
/// minute drawn holds until the clock reaches its end. A step back that lands further before
/// the minute's start than this is drawn.
const HOLD_BEFORE_S: i64 = MINUTE_S;

/// How long from `now` until the start of the minute `due`: no time when it is already past.
/// `now` keeps its milliseconds, so the wait ends on the minute's start.
pub fn wait_until(due: UtcSeconds, now: UtcMillis) -> Duration {
    let due_ms = due.0.saturating_mul(1000);
    Duration::from_millis(due_ms.saturating_sub(now.0).max(0) as u64)
}

/// When the dashboard next changes by itself after `seen.now`: at the end of the minute, which
/// the clock changes on, or at the calendar's next change if that is before it. The calendar's
/// changes fall on local hour boundaries, which are minute boundaries, so the time is always
/// the end of a minute. None before a state and a clock reading.
pub fn next_change(seen: &Seen, calendars: &Calendars) -> Option<UtcSeconds> {
    let (_, now) = state_now(seen)?;
    let minute = now.next_minute();
    Some(
        calendars
            .changes_at(seen)
            .map_or(minute, |at| at.min(minute)),
    )
}

/// What the weather says at `seen.now`: none before a state and a clock reading, and none when
/// the state has no forecast for the slot.
pub fn weather_view<'a>(seen: &Seen<'a>) -> Option<View<'a>> {
    let (state, now) = state_now(seen)?;
    let forecast = slots::weather(state)?;
    weather::view(&forecast, state.locale.as_ref(), &state.context.tz, now)
}

/// The state and `now` in whole seconds, which is how the zone, the labels and the weather
/// read an instant; none before a state and a clock reading.
fn state_now<'a>(seen: &Seen<'a>) -> Option<(&'a DashState<'a>, UtcSeconds)> {
    Some((seen.state?, seen.now?.seconds()))
}

/// When tomorrow ends, which the clock does not say: the start of the local day after the one
/// it starts on.
fn tomorrow_ends(clock: &Clock, tz: &TimeZone) -> UtcSeconds {
    tz.day_start(tz.date_at(clock.tomorrow.starts).saturating_add(1))
}

/// None once tomorrow is over: the clock's labels are stale, and a wrong date is worse than none.
fn shown<'a>(seen: &Seen<'a>) -> Option<Day<'a>> {
    let (state, now) = state_now(seen)?;
    let clock = slots::clock(state)?;
    if now >= tomorrow_ends(&clock, &state.context.tz) {
        return None;
    }
    let started = [clock.today, clock.tomorrow]
        .into_iter()
        .filter(|d| d.starts <= now);
    started.max_by_key(|d| d.starts)
}

#[cfg(test)]
mod tests {
    use protocol::{
        ClockFormat, Context, HourFormat, LayoutId, Locale, Period, Slot, TimeFormat,
        TimeZoneChange, overview,
    };

    use super::*;
    use crate::clock::Advances;

    const HOUR: i64 = 3_600_000;
    /// The Display digits' advances at 1000 per em, the same ratios as the font's.
    const ADVANCES: Advances = Advances([
        621.0, 572.0, 615.0, 615.0, 612.0, 596.0, 613.0, 645.0, 652.0, 612.0,
    ]);
    /// A sample Wednesday's start, in a home an hour ahead of UTC.
    const WEDNESDAY: i64 = 1_790_722_800_000;

    fn widest() -> Widest {
        Widest::new(ADVANCES)
    }

    fn day(starts: i64, weekday: &'static str, date: &'static str) -> Day<'static> {
        Day {
            starts: UtcMillis(starts).seconds(),
            weekday,
            date,
        }
    }

    fn state(locale: Option<Locale<'static>>) -> DashState<'static> {
        let clock = Clock {
            today: day(WEDNESDAY, "Wednesday", "30 September"),
            tomorrow: day(WEDNESDAY + 24 * HOUR, "Thursday", "1 October"),
        };
        let tz = TimeZone {
            offset_s: 3_600,
            next: None,
        };
        DashState {
            context: Context {
                now: UtcMillis(WEDNESDAY),
                tz,
            },
            layout: LayoutId::OVERVIEW,
            slots: vec![Slot {
                id: overview::TOP_1,
                widget: Widget::Clock(clock),
            }]
            .into(),
            locale,
        }
    }

    /// A twelve-hour home.
    fn locale() -> Locale<'static> {
        const PERIODS: [Period; 2] = [
            Period {
                from: 0,
                label: "am",
            },
            Period {
                from: 720,
                label: "pm",
            },
        ];
        Locale {
            time: TimeFormat {
                pattern: "{h}:{mm} {p}",
                with_weekday: "{E} {h}:{mm} {p}",
                periods: PERIODS[..].into(),
                clock: ClockFormat {
                    hours: HourFormat::h,
                    separator: ":",
                },
            },
            weekdays: ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"],
            digits: None,
            weekdays_in_time: None,
        }
    }

    fn seen<'a>(state: &'a DashState<'a>, now: i64) -> Seen<'a> {
        Seen {
            state: Some(state),
            now: Some(UtcMillis(WEDNESDAY + now)),
            offline: false,
            updating: false,
        }
    }

    #[test]
    fn the_cleanup_is_due_once_for_each_new_local_day() {
        // The first look only notes the day.
        assert!(!cleanup_due(Date(100), None));
        assert!(!cleanup_due(Date(100), Some(Date(100))));
        assert!(cleanup_due(Date(101), Some(Date(100))));
        // A gap of days is one cleanup, and a clock that steps back asks for none.
        assert!(cleanup_due(Date(105), Some(Date(100))));
        assert!(!cleanup_due(Date(99), Some(Date(100))));
    }

    #[test]
    fn the_local_date_follows_the_offset_and_the_clock_not_the_labels() {
        let home = state(None);
        let at = |now: i64| Seen {
            state: Some(&home),
            now: Some(UtcMillis(now)),
            offline: false,
            updating: false,
        };
        let local = |s: &Seen| local_date(s).unwrap();
        // WEDNESDAY is the local midnight: 23:00 UTC, an hour ahead.
        let midnight = at(WEDNESDAY);
        let before = at(WEDNESDAY - 1);
        assert_eq!(local(&midnight), local(&before).saturating_add(1));
        // Days on, with the labels gone: the date still moves, as the minutes do.
        let later = at(WEDNESDAY + 9 * 24 * HOUR);
        assert_eq!(local(&later), local(&midnight).saturating_add(9));
        assert_eq!(clock_text(&later, &mut widest()).date, "");
        assert!(cleanup_due(local(&later), Some(local(&midnight))));
        assert_eq!(local_date(&Seen::default()), None);
    }

    #[test]
    fn the_day_holding_now_is_shown() {
        let state = state(None);
        let at = |now| {
            let m = clock_text(&seen(&state, now), &mut widest());
            (m.weekday, m.date)
        };
        let named = |weekday: &str, date: &str| (weekday.to_string(), date.to_string());
        assert_eq!(at(0), named("Wednesday", "30 September"));
        assert_eq!(at(24 * HOUR - 1), named("Wednesday", "30 September"));
        assert_eq!(at(24 * HOUR), named("Thursday", "1 October"));
        // Before today starts and once tomorrow is over, the clock names no day.
        assert_eq!(at(-1), named("", ""));
        assert_eq!(at(48 * HOUR), named("", ""));
    }

    #[test]
    fn a_tomorrow_that_starts_at_one_ends_at_the_local_midnight() {
        // The clocks skip midnight: at 00:00 local they go forward to 01:00, so a day that
        // starts at the change is 23 hours long, and tomorrow starts at 01:00.
        let mut state = state(None);
        let change = WEDNESDAY + 24 * HOUR;
        state.context.tz.next = Some(TimeZoneChange {
            at: UtcMillis(change).seconds(),
            offset_s: 7_200,
        });
        let clock = Clock {
            today: day(WEDNESDAY, "Wednesday", "30 September"),
            tomorrow: day(change, "Thursday", "1 October"),
        };
        state.slots = vec![Slot {
            id: overview::TOP_1,
            widget: Widget::Clock(clock),
        }]
        .into();
        let at = |now| clock_text(&seen(&state, now), &mut widest()).weekday;
        // Thursday runs from 01:00 to the next midnight, 23 hours.
        assert_eq!(at(24 * HOUR), "Thursday");
        assert_eq!(at(47 * HOUR - 1), "Thursday");
        assert_eq!(at(47 * HOUR), "");
    }

    /// The Thursday labels' end, in hours after WEDNESDAY, in a home whose offset changes to
    /// `offset_s` two hours into Thursday.
    fn thursday_ends_after_a_change_to(offset_s: i32) -> i64 {
        let mut state = state(None);
        state.context.tz.next = Some(TimeZoneChange {
            at: UtcMillis(WEDNESDAY + 26 * HOUR).seconds(),
            offset_s,
        });
        let at = |now| clock_text(&seen(&state, now), &mut widest()).weekday;
        let hours = (24..60).find(|h| at(h * HOUR) != "Thursday").unwrap();
        assert_eq!(at(hours * HOUR - 1), "Thursday");
        hours
    }

    #[test]
    fn tomorrow_ends_at_the_local_midnight_when_the_clocks_fall_back_in_it() {
        // At 02:00 the clocks go back to 01:00: Thursday is 25 hours long.
        assert_eq!(thursday_ends_after_a_change_to(0), 24 + 25);
    }

    #[test]
    fn tomorrow_ends_at_the_local_midnight_when_the_clocks_spring_forward_in_it() {
        // At 02:00 the clocks go forward to 03:00: Thursday is 23 hours long.
        assert_eq!(thursday_ends_after_a_change_to(7_200), 24 + 23);
    }

    #[test]
    fn nothing_is_shown_before_a_state() {
        let state = state(None);
        let mut seen = seen(&state, 0);
        seen.now = None;
        assert_eq!(clock_text(&seen, &mut widest()), ClockText::default());
        assert_eq!(
            clock_text(&Seen::default(), &mut widest()),
            ClockText::default()
        );
    }

    #[test]
    fn the_time_is_the_hours_the_separator_and_the_minutes() {
        let pieces = |hours, separator| {
            let mut locale = Locale::FALLBACK;
            locale.time.clock = ClockFormat { hours, separator };
            let state = state(Some(locale));
            let text = clock_text(&seen(&state, 21 * HOUR + 5 * 60_000), &mut widest());
            (text.hours, text.separator, text.minutes, text.time)
        };
        let row = |h: &str, s: &str, m: &str| (h.into(), s.into(), m.into(), format!("{h}{s}{m}"));
        assert_eq!(pieces(HourFormat::HH, ":"), row("21", ":", "05"));
        assert_eq!(pieces(HourFormat::h, ":"), row("9", ":", "05"));
        assert_eq!(pieces(HourFormat::KK, " h "), row("09", " h ", "05"));
        assert_eq!(pieces(HourFormat::K, "."), row("9", ".", "05"));
    }

    #[test]
    fn add_on_text_is_drawn_as_it_comes() {
        let mut state = state(None);
        let clock = Clock {
            today: day(WEDNESDAY, " Wednes\tday ", "30\u{3000}September 健"),
            tomorrow: day(WEDNESDAY + 24 * HOUR, "", ""),
        };
        state.slots = vec![Slot {
            id: overview::TOP_1,
            widget: Widget::Clock(clock),
        }]
        .into();
        let m = clock_text(&seen(&state, 0), &mut widest());
        assert_eq!(
            (m.weekday, m.date),
            (" Wednes\tday ".into(), "30\u{3000}September 健".into())
        );
    }

    fn time_at(state: &DashState, now: i64) -> String {
        clock_text(&seen(state, now), &mut widest()).time
    }

    #[test]
    fn the_time_is_the_local_minute_with_no_day_period() {
        // The home is an hour ahead of UTC: Wednesday's start is 00:00 there.
        let (plain, twelve) = (state(None), state(Some(locale())));
        assert_eq!(time_at(&plain, 0), "00:00");
        assert_eq!(time_at(&plain, 14 * HOUR + 5 * 60_000 + 59_999), "14:05");
        assert_eq!(time_at(&twelve, 0), "12:00");
        assert_eq!(time_at(&twelve, 14 * HOUR + 5 * 60_000), "2:05");
        assert_eq!(time_at(&twelve, -60_000), "11:59");
    }

    #[test]
    fn no_time_before_a_state_or_a_clock_reading() {
        let state = state(None);
        let mut seen = seen(&state, 0);
        seen.now = None;
        assert_eq!(clock_text(&seen, &mut widest()).time, "");
        let text = clock_text(&seen, &mut widest());
        assert_eq!(
            (text.widest_hours, text.widest_minutes),
            ("".into(), "".into())
        );
        let none = Seen {
            now: Some(UtcMillis(WEDNESDAY)),
            ..Seen::default()
        };
        assert_eq!(clock_text(&none, &mut widest()).time, "");
    }

    #[test]
    fn the_time_follows_a_change_of_offset() {
        // At Wednesday 01:00 local the clocks go forward an hour.
        let mut state = state(None);
        let change = WEDNESDAY + HOUR;
        state.context.tz.next = Some(TimeZoneChange {
            at: UtcMillis(change).seconds(),
            offset_s: 7_200,
        });
        assert_eq!(time_at(&state, HOUR - 60_000), "00:59");
        assert_eq!(time_at(&state, HOUR), "02:00");
    }

    #[test]
    fn the_time_outlives_the_day_labels() {
        let state = state(None);
        let m = clock_text(&seen(&state, 49 * HOUR), &mut widest());
        assert_eq!((m.weekday.as_str(), m.date.as_str()), ("", ""));
        assert_eq!(m.time, "01:00");
        assert_eq!(
            (m.widest_hours.as_str(), m.widest_minutes.as_str()),
            ("08", "08")
        );
    }

    #[test]
    fn the_time_is_ascii_even_when_the_locale_has_digits() {
        let mut state = state(Some(locale()));
        let digits = ["٠", "١", "٢", "٣", "٤", "٥", "٦", "٧", "٨", "٩"];
        state.locale.as_mut().unwrap().digits = Some(digits);
        let m = clock_text(&seen(&state, 14 * HOUR), &mut widest());
        assert_eq!(
            (
                m.time.as_str(),
                m.widest_hours.as_str(),
                m.widest_minutes.as_str()
            ),
            ("2:00", "10", "08")
        );
    }

    #[test]
    fn the_widest_hours_by_format_and_the_widest_minutes() {
        let widest = |format| clock::widest_hours(format, &ADVANCES);
        let widest_by_format = HourFormat::ALL.map(widest);
        assert_eq!(
            widest_by_format,
            ["20", "08", "10", "08", "10", "08", "20", "08"]
        );
        assert_eq!(clock::widest_minutes(&ADVANCES), "08");
    }

    #[test]
    fn the_widest_hours_have_as_many_digits_as_the_most_any_hour_has() {
        for format in HourFormat::ALL {
            let widest = clock::widest_hours(format, &ADVANCES);
            for minute in (0..1440).step_by(60) {
                let mut locale = Locale::FALLBACK;
                locale.time.clock.hours = format;
                let hours = clock::Time::at(Some(&locale), minute).hours;
                assert!(hours.len() <= widest.len(), "{format:?} {hours}");
            }
        }
    }

    #[test]
    fn the_cached_widest_hours_follow_the_format() {
        let mut cache = widest();
        let twelve = locale();
        for locale in [None, Some(&twelve), Some(&twelve), None] {
            let format = locale.map_or(HourFormat::HH, |l| l.time.clock.hours);
            assert_eq!(cache.hours(locale), clock::widest_hours(format, &ADVANCES));
        }
    }

    #[test]
    fn the_dashboard_is_drawn_again_when_the_clock_leaves_the_minute_drawn() {
        // Drawn for the minute from 600 s to 660 s.
        let (start, due) = (600, 660);
        let needs = |now| needs_draw(Some(UtcSeconds(due)), Some(UtcSeconds(now)));
        assert!(!needs(start));
        assert!(!needs(due - 1));
        assert!(needs(due));
        // A clock set forward past the minute's end is drawn.
        assert!(needs(due + 30));
        // A clock set back holds the minute drawn, up to the bound before its start.
        assert!(!needs(start - 1));
        assert!(!needs(start - HOLD_BEFORE_S));
        // A second further back it is drawn.
        assert!(needs(start - HOLD_BEFORE_S - 1));
        assert!(needs(start - 7_200));
        // The clock's first setting: there is a time, and nothing was drawn for one.
        assert!(needs_draw(None, Some(UtcSeconds(start))));
        // Before it there is no time to draw for.
        assert!(!needs_draw(None, None));
        // The ends of the range do not panic.
        for due in [i64::MIN, i64::MAX] {
            let _ = needs_draw(Some(UtcSeconds(due)), Some(UtcSeconds(0)));
        }
    }

    #[test]
    fn the_wait_is_the_time_left_to_the_due_time() {
        let wait = |due, now| wait_until(UtcSeconds(due), UtcMillis(now)).as_millis();
        assert_eq!(wait(60, 0), 60_000);
        assert_eq!(wait(60, 59_999), 1);
        assert_eq!(wait(60, 60_000), 0);
        // A due time that passed while the cycle ran waits no time.
        assert_eq!(wait(60, 60_020), 0);
        assert_eq!(wait(i64::MIN, i64::MAX), 0);
        assert!(wait(i64::MAX, i64::MIN) > 0);
    }
}
