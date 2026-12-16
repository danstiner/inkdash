//! What the dashboard says of what the device has seen. The caller fills a `Seen` from its
//! link to the add-on; nothing here reads a clock.

use std::time::Duration;

use protocol::weather::Forecast;
use protocol::{Clock, DashState, Day, TimeZone, UtcMillis, UtcSeconds, Widget};

use slint::ComponentHandle;

use crate::App;
use crate::WidgetKind;
use crate::clock::{self, Widest};
use crate::weather::{self, View};
use crate::weather_widget::Shown;

/// The widget in each slot of the overview layout, by the slot's number (`protocol::overview`).
/// `None` is the stand-in.
pub const WIDGETS: [WidgetKind; 9] = {
    use WidgetKind::{Clock, None as N, Weather};
    [Clock, Weather, N, N, N, N, N, N, N]
};

const DAY_MS: i64 = 86_400_000;

/// Days back from which the line stops dating the last word.
const STALE_DAYS: i64 = 7;

/// How the link to the add-on stands: `link::Status`, and having no settings (`NotSetUp`).
/// `ui` has its own enum so that it need not build `link`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Heard {
    #[default]
    NotSetUp,
    Never,
    Online,
    Lost,
    UpdateNeeded,
}

/// The default is a device that is not set up.
#[derive(Clone, Copy, Debug, Default)]
pub struct Seen<'a> {
    /// The last state heard.
    pub state: Option<&'a DashState<'a>>,
    pub heard: Heard,
    /// When the add-on was last heard, by its clock.
    pub last_heard: Option<UtcMillis>,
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
    let (time, widest_hours, widest_minutes) = match (seen.state, seen.now) {
        (Some(state), Some(now)) => {
            let offset = offset_ms(&state.context.tz, now);
            let minute = now.0.saturating_add(offset).rem_euclid(DAY_MS) / 60_000;
            let locale = state.locale.as_ref();
            let time = clock::Time::at(locale, minute as u16);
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

/// A made-up 12-hour home whose clock starts on a Thursday at the epoch, with a forecast from
/// that day and a reading at 09:00: for the pages the desktop writes, the goldens and the
/// tests. A device that has heard from no add-on shows no such home.
pub fn sample_state() -> DashState<'static> {
    use protocol::weather::{Condition, Date, Reading};
    use protocol::{
        ClockFormat, Context, HourFormat, LayoutId, Locale, Period, Slot, TimeFormat, overview,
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
        starts: UtcMillis(starts),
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
                    tomorrow: day(DAY_MS, "Friday", "2 January"),
                }),
            },
            Slot {
                id: overview::TOP_2,
                widget: Widget::Weather(forecast),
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

/// `sample_state` at `minutes` past its start, with the add-on heard.
fn sample_seen<'a>(home: &'a DashState<'a>, minutes: i64) -> Seen<'a> {
    Seen {
        state: Some(home),
        heard: Heard::Online,
        last_heard: Some(home.context.now),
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

/// Sets the clock's text and the weather's from what the device has seen. Slint redraws only
/// what a text that changed holds.
pub fn show(app: &App, seen: &Seen, widest: &mut Widest, weather: &mut Shown) {
    let (text, shown) = (clock_text(seen, widest), app.global::<crate::ClockText>());
    // The separator and the minutes are one text, and the widest of them is measured for the
    // block. Their widths are measured when the format changes, not at each minute.
    let (rest, widest_rest) = (
        format!("{}{}", text.separator, text.minutes),
        format!("{}{}", text.separator, text.widest_minutes),
    );
    let (hours_width, rest_width) =
        widest.widths(&text.widest_hours, &widest_rest, |t| app.display_width(t));
    let has_clock = !text.hours.is_empty();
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
}

/// Shows `sample_state` at 09:41.
pub fn show_sample(app: &App) {
    let home = sample_state();
    let mut widest = Widest::new(app.measure_clock_digits());
    let mut weather = Shown::of(app);
    show(
        app,
        &sample_seen(&home, 9 * 60 + 41),
        &mut widest,
        &mut weather,
    );
}

/// Shows `sample_state` at `minute` of its first day: the same call as a tick, for the bench.
pub fn show_sample_at(app: &App, widest: &mut Widest, weather: &mut Shown, minute: i64) {
    let home = sample_state();
    show(app, &sample_seen(&home, minute), widest, weather);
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

/// The local day at `seen.now`, in days since the epoch; none before a state and a clock reading.
pub fn local_date(seen: &Seen) -> Option<i64> {
    let (state, now) = (seen.state?, seen.now?);
    Some(local_day(now, offset_ms(&state.context.tz, now)))
}

/// Whether the nightly cleanup is due: `today` is a later local day than `last_cleaned`, the
/// day of the last cleanup or of the first look. A clock that steps back or stays on the day
/// never makes it due again, and the labels, which come and go, do not matter.
pub fn cleanup_due(today: i64, last_cleaned: Option<i64>) -> bool {
    last_cleaned.is_some_and(|last| today > last)
}

/// How long until `changes_at`: nothing when no change is due, and no time when it is past.
pub fn change_in(seen: &Seen) -> Option<Duration> {
    let (at, now) = (changes_at(seen)?, seen.now?);
    Some(Duration::from_millis(
        at.0.saturating_sub(now.0).max(0) as u64
    ))
}

/// When what the dashboard shows next changes with no word from the add-on: the clock's next
/// minute or day, or the weather's next change.
pub fn changes_at(seen: &Seen) -> Option<UtcMillis> {
    [
        minute_changes_at(seen),
        labels_change_at(seen),
        weather_changes_at(seen),
    ]
    .into_iter()
    .flatten()
    .min()
}

/// What the weather says at `seen.now`: none before a state and a clock reading, and none when
/// the state has no forecast for the slot.
pub fn weather_view<'a>(seen: &Seen<'a>) -> Option<View<'a>> {
    let (state, now) = (seen.state?, seen.now?);
    let forecast = weather(state)?;
    weather::view(
        &forecast,
        state.locale.as_ref(),
        &state.context.tz,
        seconds(now),
    )
}

/// When the weather next changes with no word from the add-on.
fn weather_changes_at(seen: &Seen) -> Option<UtcMillis> {
    let (state, now) = (seen.state?, seen.now?);
    let at = weather::changes_at(&weather(state)?, &state.context.tz, seconds(now))?;
    Some(UtcMillis(at.0.saturating_mul(1000)))
}

/// `at` in whole seconds, as the weather has its instants.
fn seconds(at: UtcMillis) -> UtcSeconds {
    UtcSeconds(at.0.div_euclid(1000))
}

/// The next local minute, or the change of offset that comes first: the time moves then.
fn minute_changes_at(seen: &Seen) -> Option<UtcMillis> {
    let (state, now) = (seen.state?, seen.now?);
    let tz = &state.context.tz;
    let offset = offset_ms(tz, now);
    let minute = (now.0.saturating_add(offset).div_euclid(60_000) + 1) * 60_000 - offset;
    let change = tz.next.map(|change| change.at.0).filter(|at| *at > now.0);
    Some(UtcMillis(change.map_or(minute, |at| at.min(minute))))
}

/// When the clock next changes with no word from the add-on: a day of the clock starts,
/// its last one ends or, while the add-on is lost, the line gains its weekday, goes stale or
/// moves with a change of offset, for it is written in the offset in force. Waking then
/// recomputes the midnights in the new offset. It changes at no other time, and a wake
/// costs power.
fn labels_change_at(seen: &Seen) -> Option<UtcMillis> {
    let (state, now) = (seen.state?, seen.now?);
    let tz = &state.context.tz;
    let days = clock(state).map(|c| [c.today.starts, c.tomorrow.starts, tomorrow_ends(&c, tz)]);
    let offset = offset_ms(tz, now);
    let lost = (seen.heard == Heard::Lost)
        .then_some(seen.last_heard)
        .flatten();
    let line = lost.and_then(|heard| {
        let (today, heard) = (local_day(now, offset), local_day(heard, offset));
        let day = match today.saturating_sub(heard) {
            ..=0 => heard + 1,
            back if back < STALE_DAYS => heard + STALE_DAYS,
            _ => return None,
        };
        let midnight = UtcMillis(day.saturating_mul(DAY_MS).saturating_sub(offset));
        Some([Some(midnight), tz.next.map(|change| change.at)])
    });
    let all = days
        .into_iter()
        .flatten()
        .chain(line.into_iter().flatten().flatten());
    all.filter(|at| *at > now).min()
}

/// The clock widget in its slot: the last one, when the state fills the slot twice.
fn clock<'a>(state: &DashState<'a>) -> Option<Clock<'a>> {
    let slot = WIDGETS.iter().position(|w| *w == WidgetKind::Clock)?;
    let filled = state.slots.iter().filter(|s| usize::from(s.id.0) == slot);
    match filled.last()?.widget {
        Widget::Clock(clock) => Some(clock),
        Widget::Weather(_) | Widget::Unknown => None,
    }
}

/// The forecast in the weather's slot: the last widget there, when the state fills the slot twice.
fn weather(state: &DashState<'_>) -> Option<Forecast> {
    let slot = WIDGETS.iter().position(|w| *w == WidgetKind::Weather)?;
    let filled = state.slots.iter().filter(|s| usize::from(s.id.0) == slot);
    match filled.last()?.widget {
        Widget::Weather(forecast) => Some(forecast),
        Widget::Clock(_) | Widget::Unknown => None,
    }
}

/// When tomorrow ends, which the clock does not say: a day after it starts, less what the
/// offset gains in that day.
fn tomorrow_ends(clock: &Clock, tz: &TimeZone) -> UtcMillis {
    let start = clock.tomorrow.starts;
    let later = UtcMillis(start.0.saturating_add(DAY_MS));
    let gained = i64::from(tz.offset_s_at(later)) - i64::from(tz.offset_s_at(start));
    UtcMillis(later.0.saturating_sub(gained * 1000))
}

/// None once tomorrow is over: the clock's labels are stale, and a wrong date is worse than none.
fn shown<'a>(seen: &Seen<'a>) -> Option<Day<'a>> {
    let (state, now) = (seen.state?, seen.now?);
    let clock = clock(state)?;
    if now >= tomorrow_ends(&clock, &state.context.tz) {
        return None;
    }
    let started = [clock.today, clock.tomorrow]
        .into_iter()
        .filter(|d| d.starts <= now);
    started.max_by_key(|d| d.starts)
}

fn offset_ms(tz: &TimeZone, now: UtcMillis) -> i64 {
    i64::from(tz.offset_s_at(now)) * 1000
}

/// The local day holding `at`, in days since the epoch.
fn local_day(at: UtcMillis, offset: i64) -> i64 {
    at.0.saturating_add(offset).div_euclid(DAY_MS)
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
            starts: UtcMillis(starts),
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

    fn seen<'a>(state: &'a DashState<'a>, heard: Heard, last: i64, now: i64) -> Seen<'a> {
        Seen {
            state: Some(state),
            heard,
            last_heard: Some(UtcMillis(WEDNESDAY + last)),
            now: Some(UtcMillis(WEDNESDAY + now)),
            offline: false,
            updating: false,
        }
    }

    #[test]
    fn the_cleanup_is_due_once_for_each_new_local_day() {
        // The first look only notes the day.
        assert!(!cleanup_due(100, None));
        assert!(!cleanup_due(100, Some(100)));
        assert!(cleanup_due(101, Some(100)));
        // A gap of days is one cleanup, and a clock that steps back asks for none.
        assert!(cleanup_due(105, Some(100)));
        assert!(!cleanup_due(99, Some(100)));
    }

    #[test]
    fn the_local_date_follows_the_offset_and_the_clock_not_the_labels() {
        let home = state(None);
        let at = |now: i64, heard| Seen {
            state: Some(&home),
            heard,
            last_heard: Some(UtcMillis(WEDNESDAY)),
            now: Some(UtcMillis(now)),
            offline: false,
            updating: false,
        };
        let local = |s: &Seen| local_date(s).unwrap();
        // WEDNESDAY is the local midnight: 23:00 UTC, an hour ahead.
        let midnight = at(WEDNESDAY, Heard::Online);
        let before = at(WEDNESDAY - 1, Heard::Online);
        assert_eq!(local(&midnight), local(&before) + 1);
        // Lost for days, with the labels gone: the date still moves, as the minutes do.
        let lost = at(WEDNESDAY + 9 * 24 * HOUR, Heard::Lost);
        assert_eq!(local(&lost), local(&midnight) + 9);
        assert_eq!(clock_text(&lost, &mut widest()).date, "");
        assert!(cleanup_due(local(&lost), Some(local(&midnight))));
        assert_eq!(local_date(&Seen::default()), None);
    }

    #[test]
    fn the_day_holding_now_is_shown() {
        let state = state(None);
        let at = |now| {
            let m = clock_text(&seen(&state, Heard::Online, 0, now), &mut widest());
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
    fn nothing_is_shown_before_a_state() {
        let state = state(None);
        let mut seen = seen(&state, Heard::Online, 0, 0);
        seen.now = None;
        assert_eq!(clock_text(&seen, &mut widest()), ClockText::default());
        assert_eq!(changes_at(&seen), None);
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
            let text = clock_text(
                &seen(&state, Heard::Online, 0, 21 * HOUR + 5 * 60_000),
                &mut widest(),
            );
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
        let m = clock_text(&seen(&state, Heard::Online, 0, 0), &mut widest());
        assert_eq!(
            (m.weekday, m.date),
            (" Wednes\tday ".into(), "30\u{3000}September 健".into())
        );
    }

    fn time_at(state: &DashState, now: i64) -> String {
        clock_text(&seen(state, Heard::Online, 0, now), &mut widest()).time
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
        let mut seen = seen(&state, Heard::Online, 0, 0);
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
            at: UtcMillis(change),
            offset_s: 7_200,
        });
        assert_eq!(time_at(&state, HOUR - 60_000), "00:59");
        assert_eq!(time_at(&state, HOUR), "02:00");
        // The time moves at the change, not at the minute after it.
        let next = |now| minute_changes_at(&seen(&state, Heard::Online, 0, now));
        assert_eq!(
            next(HOUR - 90_000),
            Some(UtcMillis(WEDNESDAY + HOUR - 60_000))
        );
        assert_eq!(next(HOUR - 30_000), Some(UtcMillis(change)));
        assert_eq!(next(HOUR), Some(UtcMillis(change + 60_000)));
    }

    #[test]
    fn the_time_outlives_the_day_labels() {
        let state = state(None);
        let m = clock_text(&seen(&state, Heard::Online, 0, 49 * HOUR), &mut widest());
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
        let m = clock_text(&seen(&state, Heard::Online, 0, 14 * HOUR), &mut widest());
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
    fn it_changes_at_the_next_local_minute() {
        let state = state(None);
        let at = |now| changes_at(&seen(&state, Heard::Online, 0, now)).map(|at| at.0 - WEDNESDAY);
        assert_eq!(at(0), Some(60_000));
        assert_eq!(at(59_999), Some(60_000));
        assert_eq!(at(60_000), Some(120_000));
        assert_eq!(at(-1), Some(0));
        // Past tomorrow's end there is still a next minute.
        assert_eq!(at(60 * HOUR + 1), Some(60 * HOUR + 60_000));
        // A clock off the minute by 30 s has its boundaries 30 s from UTC's.
        let mut odd = state;
        odd.context.tz.offset_s = 30;
        let next = changes_at(&seen(&odd, Heard::Online, 0, 0)).map(|at| at.0 - WEDNESDAY);
        assert_eq!(next, Some(30_000));
    }

    #[test]
    fn the_wait_is_the_time_left_to_the_next_change() {
        let state = state(None);
        let wait = |now| change_in(&seen(&state, Heard::Online, 0, now)).map(|d| d.as_millis());
        assert_eq!(wait(0), Some(60_000));
        assert_eq!(wait(59_999), Some(1));
        assert_eq!(wait(60_000), Some(60_000));
        // Lost or not, a midnight is a minute too.
        let mut lost = seen(&state, Heard::Lost, 0, 24 * HOUR - 30_000);
        assert_eq!(change_in(&lost).map(|d| d.as_millis()), Some(30_000));
        lost.now = None;
        assert_eq!(change_in(&lost), None);
        assert_eq!(change_in(&Seen::default()), None);
    }

    /// A clock that steps as the real one does, for the add-on's time to be applied to.
    struct Stepping(Option<UtcMillis>);

    impl timesync::WallClock for Stepping {
        fn now(&self) -> Option<UtcMillis> {
            self.0
        }

        fn step(&mut self, to: UtcMillis) -> bool {
            self.0 = Some(to);
            true
        }
    }

    /// The reading after the add-on's time, `back` ms behind the clock's, is applied.
    fn stepped_back(at: i64, back: i64) -> i64 {
        let (mut sync, now) = (timesync::ClockSync::new(), std::time::Instant::now());
        let mut clock = Stepping(Some(UtcMillis(WEDNESDAY + at)));
        let sample = timesync::Sample {
            addon: UtcMillis(WEDNESDAY + at - back),
            heard: now,
        };
        sync.heard(sample, now, &clock);
        let reading = sync.wake(&mut clock, now);
        assert!(reading.stepped);
        reading.now.map_or(0, |now| now.0 - WEDNESDAY)
    }

    #[test]
    fn the_wait_follows_a_clock_stepped_back() {
        let state = state(None);
        let wait = |now| change_in(&seen(&state, Heard::Online, 0, now)).map(|d| d.as_millis());
        // 58 s past the minute: 2 s before the step, 7 s after one 5 s back.
        assert_eq!(wait(58_000), Some(2_000));
        assert_eq!(wait(stepped_back(58_000, 5_000)), Some(7_000));
    }

    #[test]
    fn a_step_back_over_a_minute_shows_the_earlier_minute() {
        let state = state(None);
        let at = 21 * HOUR + 5 * 60_000 + 2_000;
        assert_eq!(time_at(&state, at), "21:05");
        assert_eq!(time_at(&state, stepped_back(at, 5_000)), "21:04");
    }

    #[test]
    fn a_day_turning_is_also_a_minute() {
        let state = state(None);
        let at = |now| changes_at(&seen(&state, Heard::Online, 0, now)).map(|at| at.0 - WEDNESDAY);
        assert_eq!(at(24 * HOUR - 1), Some(24 * HOUR));
        // Online, the labels never wake before the minute does.
        assert_eq!(
            labels_change_at(&seen(&state, Heard::Online, 0, 0)).map(|at| at.0 - WEDNESDAY),
            Some(24 * HOUR)
        );
        assert_eq!(at(0), Some(60_000));
    }

    #[test]
    fn the_labels_change_when_a_day_turns() {
        let state = state(None);
        let at =
            |heard, now| labels_change_at(&seen(&state, heard, 0, now)).map(|at| at.0 - WEDNESDAY);
        assert_eq!(at(Heard::Online, -HOUR), Some(0));
        assert_eq!(at(Heard::Online, 0), Some(24 * HOUR));
        assert_eq!(at(Heard::Online, 24 * HOUR), Some(48 * HOUR));
        assert_eq!(at(Heard::Online, 48 * HOUR), None);
        // Lost two days on, the line next changes when it goes stale, not at each midnight.
        assert_eq!(at(Heard::Lost, 50 * HOUR), Some(7 * 24 * HOUR));
        // Lost the same day, it next changes at midnight, when it gains its weekday.
        assert_eq!(
            labels_change_at(&seen(&state, Heard::Lost, 0, HOUR)).map(|at| at.0 - WEDNESDAY),
            Some(24 * HOUR)
        );
    }

    #[test]
    fn stale_labels_have_no_midnight_wake() {
        let state = state(None);
        let at = |last, now| labels_change_at(&seen(&state, Heard::Lost, last, now));
        // Heard at Wednesday 00:00. Six days on, the line still goes stale at midnight.
        assert_eq!(
            at(0, 6 * 24 * HOUR + HOUR),
            Some(UtcMillis(WEDNESDAY + 7 * 24 * HOUR))
        );
        // From the seventh day the line is fixed, and no clock day is left to turn.
        assert_eq!(at(0, 7 * 24 * HOUR), None);
        assert_eq!(at(0, 9 * 24 * HOUR + HOUR), None);
    }

    #[test]
    fn lost_labels_wake_when_the_offset_changes() {
        // The clocks go forward an hour at 02:00 on Friday, after the clock's days are over.
        let mut state = state(None);
        let change = UtcMillis(WEDNESDAY + 48 * HOUR + HOUR);
        state.context.tz.next = Some(TimeZoneChange {
            at: change,
            offset_s: 7_200,
        });
        // Friday 00:30, lost since Wednesday: the line's time moves at the change.
        assert_eq!(
            labels_change_at(&seen(&state, Heard::Lost, 0, 48 * HOUR + HOUR / 2)),
            Some(change)
        );
        // After it, the line next goes stale at next Wednesday's midnight in the new offset.
        let after = 48 * HOUR + 2 * HOUR;
        assert_eq!(
            labels_change_at(&seen(&state, Heard::Lost, 0, after)),
            Some(UtcMillis(WEDNESDAY + 7 * 24 * HOUR - HOUR))
        );
        // Online, a change of offset wakes nothing.
        assert_eq!(
            labels_change_at(&seen(&state, Heard::Online, 0, 48 * HOUR + HOUR / 2)),
            None
        );
    }
}
