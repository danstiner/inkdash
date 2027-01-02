//! What the dashboard says of what the device has seen. The caller fills a `Seen` from its
//! link to the add-on; nothing here reads a clock.

use std::time::Duration;

use protocol::calendar::{Calendar, Event, Events, When};
use protocol::weather::Forecast;
use protocol::{
    Action, Clock, DashState, Date, Day, SwitchIcon, TimeZone, UtcMillis, UtcSeconds, Widget,
};

use slint::{ComponentHandle, Model, ModelRc, VecModel};

use crate::calendar_widget::Shown as Calendars;
use crate::clock::{self, Widest};
use crate::slots::{self, Layout};
use crate::weather::{self, View};
use crate::weather_widget::Shown;
use crate::{ActionButton, ActionKind, App, WidgetKind, todo_widget};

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
    /// What the battery mark shows, none when the battery is unknown.
    pub battery: Option<battery::Mark>,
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

/// The clock's text for what is drawn: the text of `clock_text` when `layout` has a clock, and
/// none otherwise, as no time on the panel changes with the minute then.
pub fn clock_text_on(seen: &Seen, layout: &Layout, widest: &mut Widest) -> ClockText {
    if layout.has_clock() {
        clock_text(seen, widest)
    } else {
        ClockText::default()
    }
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
/// one of them tentative and one running into the next day, in the order of the wire.
static SAMPLE_EVENTS: [Event<'static>; 10] = {
    use sample_event::{all_day, timed};
    [
        all_day(0, 1, false, "Garden club"),
        all_day(1, 1, false, "Ines visiting"),
        timed(0, 8, 30, 30, false, "Standup"),
        timed(0, 10, 15, 45, false, "Dentist"),
        timed(0, 12, 45, 60, false, "Lunch with Marta"),
        timed(0, 14, 30, 60, true, "Coffee with Jo"),
        timed(0, 16, 30, 90, false, "Parent evening"),
        timed(0, 22, 0, 750, false, "Night shift"),
        timed(1, 9, 0, 60, false, "Design review"),
        timed(1, 18, 30, 120, false, "Dinner at Marta's"),
    ]
};

/// The sample's events, by the day after its first that they start on.
pub(crate) mod sample_event {
    use super::{Date, Event, UtcSeconds, When};

    pub(crate) const fn all_day(
        date: i32,
        days: u16,
        tentative: bool,
        title: &'static str,
    ) -> Event<'static> {
        Event {
            when: When::AllDay {
                date: Date(date),
                days,
            },
            tentative,
            title,
        }
    }

    pub(crate) const fn timed(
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
}

/// The sample's zone.
pub(crate) const SAMPLE_ZONE: TimeZone = TimeZone {
    offset_s: 0,
    next: None,
};

/// A calendar of `days` days from the sample's first, holding `events` in the wire's order.
pub(crate) fn sample_calendar(days: u8, events: &'static [Event<'static>]) -> Calendar<'static> {
    let mut calendar = Calendar {
        date: Date(0),
        days,
        event_counts: [0; protocol::calendar::DAYS_MAX],
        events: Events::from(events),
    };
    for i in 0..usize::from(days) {
        calendar.event_counts[i] = calendar.day_events(i, SAMPLE_ZONE).count() as u16;
    }
    calendar
}

/// A made-up 12-hour home whose clock starts on a Thursday at the epoch, with a forecast from
/// that day and a reading at 09:00: for the pages the desktop writes, the goldens and the
/// tests. A device that has heard from no add-on shows no such home.
pub fn sample_state() -> DashState<'static> {
    sample_home(None)
}

/// `sample_state`, with `showcase` in Middle 3.
fn sample_home(showcase: Option<protocol::Showcase<'static>>) -> DashState<'static> {
    use protocol::weather::{Condition, Reading};
    use protocol::{
        ClockFormat, Context, Date, HourFormat, LayoutId, Locale, Period, Slot, Temperature,
        TimeFormat, overview,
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
    // A mild day in Celsius: clear until a shower comes through in the late afternoon.
    let mut sky = [protocol::weather::Sky::CLEAR; 24];
    for (hour, intensity, shade) in [(16, 1, 4), (17, 2, 7), (18, 3, 8), (19, 2, 6), (20, 1, 3)] {
        sky[hour] = protocol::weather::Sky {
            snow: false,
            intensity,
            shade,
        }
        .pack();
    }
    let forecast = Forecast {
        today: Some(protocol::weather::Hours {
            degrees: [
                18, 18, 17, 17, 16, 16, 17, 18, 20, 22, 23, 25, 26, 27, 27, 26, 24, 22, 21, 20, 20,
                19, 19, 18, 18,
            ],
            sky,
            wind: [16; 24],
        }),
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
    let showcase = showcase.map(|showcase| Slot {
        id: overview::MIDDLE_3,
        widget: Widget::Showcase(showcase),
    });
    DashState {
        context: Context {
            now: UtcMillis(0),
            tz: SAMPLE_ZONE,
        },
        layout: LayoutId::OVERVIEW,
        slots: [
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
                widget: Widget::Calendar(sample_calendar(2, &SAMPLE_EVENTS)),
            },
            // A warm room being cooled, past both its set points.
            Slot {
                id: overview::BOTTOM_1,
                widget: Widget::Thermostat(protocol::Thermostat {
                    temperature: Some(Temperature(262)),
                    scale_low: Temperature(188),
                    scale_high: Temperature(258),
                    heat_setpoint: Some(Temperature(205)),
                    cool_setpoint: Some(Temperature(240)),
                    state: protocol::ThermostatState::Cooling,
                    readings: [].as_slice().into(),
                }),
            },
        ]
        .into_iter()
        .chain(showcase)
        .collect::<Vec<_>>()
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
        timers: None,
    }
}

/// `sample_state` at `minutes` past its start.
fn sample_seen<'a>(home: &'a DashState<'a>, minutes: i64) -> Seen<'a> {
    Seen {
        state: Some(home),
        now: Some(UtcMillis(home.context.now.0 + minutes * 60_000)),
        offline: false,
        updating: false,
        battery: Some(SAMPLE_BATTERY),
    }
}

/// The battery in the sample: 70 percent, unplugged.
const SAMPLE_BATTERY: battery::Mark = battery::Mark {
    segments: 3,
    plugged_in: false,
};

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
    set_actions(app, &layout, seen.state);
    set_showcase(app, seen.state);
    if let Some(card) = seen.state.and_then(slots::thermostat) {
        crate::thermostat_widget::show(app, &card);
    }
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
    show_battery(app, seen.battery);
    weather.update(weather_view(seen).as_ref());
    weather.apply(app);
    calendars.update(seen, &layout, &|text| app.body_width(text));
    calendars.apply(app);
}

/// Sets the battery mark's properties when its segments or its bolt differ from what they are,
/// and says whether it did: Slint redraws the mark only then.
pub fn show_battery(app: &App, mark: Option<battery::Mark>) -> bool {
    let status = app.global::<crate::Status>();
    let (segments, plugged_in) = match mark {
        // The bolt stands alone: a level cannot be measured while charging.
        Some(mark) if mark.plugged_in => (0, true),
        Some(mark) => (i32::from(mark.segments), false),
        None => (-1, false),
    };
    let changed = status.get_battery() != segments || status.get_plugged_in() != plugged_in;
    if changed {
        status.set_battery(segments);
        status.set_plugged_in(plugged_in);
    }
    changed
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

/// Gives each slot that draws an actions widget its buttons, less the kinds this build does not
/// know, and every other slot none. A slot is given a new list only when its buttons differ, so
/// a state that repeats them allocates and redraws nothing.
fn set_actions(app: &App, layout: &Layout, state: Option<&DashState<'_>>) {
    let by_slot = app.global::<crate::ActionButtons>().get_by_slot();
    for (slot, kind) in layout.widgets.iter().enumerate() {
        let listed = match (kind, state) {
            (WidgetKind::Actions, Some(state)) => slots::actions(state, slot),
            _ => None,
        };
        let buttons = || listed.iter().flat_map(slots::buttons);
        let icon = |icon| match icon {
            SwitchIcon::Bulb => "bulb",
            SwitchIcon::Vacuum => "vacuum",
            SwitchIcon::Unknown => "",
        };
        // An id is the same 32 bits either side: Slint has no unsigned number.
        let drawn = |(row, action): (ActionButton, Action<'_>)| match action {
            Action::Switch(switch) => {
                row.kind == ActionKind::Switch
                    && row.id == switch.id as i32
                    && row.icon == icon(switch.icon)
                    && row.name == switch.name
                    && row.on == switch.on
            }
            _ => row.kind == ActionKind::Cook,
        };
        let same = by_slot.row_data(slot).is_some_and(|row| {
            row.row_count() == buttons().count() && row.iter().zip(buttons()).all(drawn)
        });
        if !same {
            let made = buttons().map(|action| match action {
                Action::Switch(switch) => ActionButton {
                    kind: ActionKind::Switch,
                    id: switch.id as i32,
                    icon: icon(switch.icon).into(),
                    name: switch.name.into(),
                    on: switch.on,
                },
                _ => ActionButton {
                    kind: ActionKind::Cook,
                    ..Default::default()
                },
            });
            by_slot.set_row_data(slot, ModelRc::new(made.collect::<VecModel<_>>()));
        }
    }
}

/// Gives the showcase widget its words and its picture's size; with no showcase they stand, as
/// nothing draws them.
fn set_showcase(app: &App, state: Option<&DashState<'_>>) {
    let Some((_, showcase)) = state.and_then(slots::showcase) else {
        return;
    };
    let say = app.global::<crate::ShowcaseText>();
    say.set_picture_width(f32::from(showcase.width));
    say.set_picture_height(f32::from(showcase.height));
    say.set_title(showcase.title.into());
    say.set_caption(showcase.caption.into());
    say.set_note(showcase.note.into());
}

/// The minute of the sample's first day that the gallery and the goldens show: 09:41.
pub const SAMPLE_MINUTE: i64 = 9 * 60 + 41;

/// The sample home's picture, as large as a middle slot takes: a pale disc over a ground that
/// darkens down it, in noise as a dithered cover is. It takes the place of the picture held.
fn sample_picture() -> protocol::Showcase<'static> {
    use protocol::{PictureId, Showcase};
    // An id no test asks for.
    let (id, width, height) = (PictureId(0x5a4d_504c), 504, 756);
    let mut noise = 1u32;
    crate::showcase_widget::hold_drawn(id, (width, height), |x, y| {
        noise ^= noise << 13;
        noise ^= noise >> 17;
        noise ^= noise << 5;
        let (x, y) = (i32::from(x), i32::from(y));
        let (dx, dy) = (x - 252, y - 252);
        let disc = dx * dx + dy * dy < 150 * 150;
        let tone = if disc { 235 } else { 200 - y * 160 / 756 };
        ((tone * 15 + (noise % 255) as i32) / 255) as u8
    });
    Showcase {
        picture: id,
        width,
        height,
        title: "",
        caption: "\u{2605}\u{2605}\u{2605}\u{2605}\u{2bea}",
        note: "Read 2026",
    }
}

/// `sample_state` and a showcase, with what the widgets keep of them, for one app. The caller
/// that shows it builds it once, and then every `show` measures and allocates nothing more.
pub struct Sample {
    pub(crate) home: DashState<'static>,
    widest: Widest,
    weather: Shown,
    calendars: Calendars,
    picture: crate::showcase_widget::Shown,
    /// The gallery's calendar page.
    #[cfg(feature = "gallery")]
    pub(crate) page: crate::calendar_screen::Shown,
}

impl Sample {
    /// A sample for `app`, which `show` then gives all of it. The calendars' time column is
    /// measured here. The sample's calendar words are the built-in English ones.
    pub fn new(app: &App) -> Self {
        let home = sample_home(Some(sample_picture()));
        let mut picture = crate::showcase_widget::Shown::new();
        let wanted = crate::showcase_widget::showcase(Some(&home));
        picture.update(wanted, false, |_, _| {}, &mut |_| false);
        let mut calendars = Calendars::new(app, None);
        calendars.update(
            &sample_seen(&home, SAMPLE_MINUTE),
            &Layout::of(Some(&home)),
            &|text| app.body_width(text),
        );
        Sample {
            home,
            widest: Widest::new(app.measure_clock_digits()),
            weather: Shown::new(),
            calendars,
            picture,
            #[cfg(feature = "gallery")]
            page: crate::calendar_screen::Shown::new(),
        }
    }

    /// Shows the sample on `app` at `minute` of its first day: the same call as a tick.
    pub fn show(&mut self, app: &App, minute: i64) {
        show(
            app,
            &sample_seen(&self.home, minute),
            &mut self.widest,
            &mut self.weather,
            &mut self.calendars,
        );
        self.picture.apply(app);
    }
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

/// Whether the dashboard is to be drawn again at `now`. `due` is when it next changes by itself
/// (`next_change`) and `looked` is the instant it was last looked at, both as of that look.
/// It is drawn again once `now` reaches `due`.
///
/// A clock that was set back is before `looked`. It holds what was drawn while it is no more
/// than `HOLD_BEFORE_S` before the start of `looked`'s minute, and is drawn again when it is
/// further back.
///
/// With a time and no look, nothing was drawn for a time yet: it is drawn. With no time there
/// is nothing to draw for. The caller asks only while it has a state to draw.
pub fn needs_draw(
    due: Option<UtcSeconds>,
    looked: Option<UtcSeconds>,
    now: Option<UtcSeconds>,
) -> bool {
    match (looked, now) {
        (Some(looked), Some(now)) => {
            let start = looked - looked.0.rem_euclid(MINUTE_S);
            due.is_some_and(|due| now >= due) || now < start - HOLD_BEFORE_S
        }
        (None, Some(_)) => true,
        (_, None) => false,
    }
}

/// How far before the start of the minute last looked at the clock may be while what was
/// drawn holds.
///
/// The clock is set to the add-on's time at each contact. A clock that ran a little fast is
/// set back, and just after a minute turned that leaves it before the minute drawn. Drawing
/// for it would put the minute before on the panel and then the same minute again, so the
/// minute drawn holds until the clock reaches its end. A step back that lands further before
/// the minute's start than this is drawn.
const HOLD_BEFORE_S: i64 = MINUTE_S;

/// How long from `now` until `due`: no time when it is already past. `now` keeps its
/// milliseconds, so the wait ends on the instant.
pub fn wait_until(due: UtcSeconds, now: UtcMillis) -> Duration {
    let due_ms = due.0.saturating_mul(1000);
    Duration::from_millis(due_ms.saturating_sub(now.0).max(0) as u64)
}

/// When the dashboard next changes by itself after `seen.now`: the earliest of what the widgets
/// of `layout` say of themselves. The clock changes at the next minute; each calendar slot, the
/// weather and the to-do list at their own times (their `changes_at`), and the timers when a
/// countdown reads differently. None before a state and a clock reading, and when nothing on
/// the layout changes with time alone. It is always after `seen.now`: an instant a widget names
/// at or before `seen.now` has already happened and is skipped.
pub fn next_change(seen: &Seen, layout: &Layout, calendars: &Calendars) -> Option<UtcSeconds> {
    let (state, now) = state_now(seen)?;
    let clock = layout.has_clock().then(|| now.next_minute());
    let weather = slots::weather(state)
        .filter(|_| layout.has_weather())
        .and_then(|forecast| weather::changes_at(&forecast, &state.context.tz, now));
    let todo =
        slots::todo(state).and_then(|list| todo_widget::changes_at(&list, &state.context.tz, now));
    let timers = state.timers.filter(|_| layout.has_timers());
    let timers = crate::timers::changes_at(timers, now, true);
    let calendars = calendars.changes_at(seen, layout);
    earliest_after(now, [clock, weather, calendars, todo, timers])
}

/// The earliest of the instants after `now`; those at or before it have already happened.
fn earliest_after(
    now: UtcSeconds,
    instants: impl IntoIterator<Item = Option<UtcSeconds>>,
) -> Option<UtcSeconds> {
    instants.into_iter().flatten().filter(|&at| at > now).min()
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
pub(crate) fn shown<'a>(seen: &Seen<'a>) -> Option<Day<'a>> {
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
            timers: None,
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
            temperature_scale: protocol::TemperatureScale::Celsius,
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
            weekdays_long: None,
        }
    }

    fn seen<'a>(state: &'a DashState<'a>, now: i64) -> Seen<'a> {
        Seen {
            state: Some(state),
            now: Some(UtcMillis(WEDNESDAY + now)),
            offline: false,
            updating: false,
            battery: None,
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
            battery: None,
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
    fn the_dashboard_is_drawn_again_when_the_clock_reaches_due_or_steps_back() {
        // Looked at 630 s, in the minute from 600 s, with a change due at 660 s.
        let (start, looked, due) = (600, 630, 660);
        let needs = |now| {
            needs_draw(
                Some(UtcSeconds(due)),
                Some(UtcSeconds(looked)),
                Some(UtcSeconds(now)),
            )
        };
        assert!(!needs(looked));
        assert!(!needs(due - 1));
        assert!(needs(due));
        // A clock set forward past due is drawn.
        assert!(needs(due + 30));
        // A clock set back holds what was drawn, up to the bound before the minute's start.
        assert!(!needs(start - 1));
        assert!(!needs(start - HOLD_BEFORE_S));
        // A second further back it is drawn.
        assert!(needs(start - HOLD_BEFORE_S - 1));
        assert!(needs(start - 7_200));
        // A due time far from the look is no matter to a clock that stays on course.
        let late = |now| {
            needs_draw(
                Some(UtcSeconds(36_000)),
                Some(UtcSeconds(looked)),
                Some(UtcSeconds(now)),
            )
        };
        assert!(!late(due) && !late(35_999) && late(36_000));
        // With nothing changing by itself, only a step back draws.
        let none = |now| needs_draw(None, Some(UtcSeconds(looked)), Some(UtcSeconds(now)));
        assert!(!none(looked) && !none(1_000_000) && none(start - HOLD_BEFORE_S - 1));
        // The clock's first setting: there is a time, and nothing was looked at for one.
        assert!(needs_draw(None, None, Some(UtcSeconds(start))));
        // Before it there is no time to draw for.
        assert!(!needs_draw(None, None, None));
        // The ends of the range do not panic.
        for at in [i64::MIN, i64::MAX] {
            let _ = needs_draw(
                Some(UtcSeconds(at)),
                Some(UtcSeconds(at)),
                Some(UtcSeconds(0)),
            );
            let _ = needs_draw(None, Some(UtcSeconds(0)), Some(UtcSeconds(at)));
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

    /// What `next_change` is given: a home in UTC with the widgets in the slots named, and
    /// calendar slots that hold `rows` rows.
    struct Home<'a> {
        state: DashState<'a>,
        calendars: Calendars,
    }

    const HOUR_S: i64 = 3_600;
    const DAY_S: i64 = 86_400;

    fn at(h: i64, m: i64) -> UtcSeconds {
        UtcSeconds(h * HOUR_S + m * 60)
    }

    fn timed(start: UtcSeconds, duration_min: u32, title: &'static str) -> Event<'static> {
        Event {
            when: When::Timed {
                start,
                duration_min,
            },
            tentative: false,
            title,
        }
    }

    fn home<'a>(widgets: Vec<(protocol::SlotId, Widget<'a>)>, rows: usize) -> Home<'a> {
        let slots: Vec<Slot<'a>> = widgets
            .into_iter()
            .map(|(id, widget)| Slot { id, widget })
            .collect();
        Home {
            state: DashState {
                context: Context {
                    now: UtcMillis(0),
                    tz: TimeZone {
                        offset_s: 0,
                        next: None,
                    },
                },
                layout: LayoutId::OVERVIEW,
                slots: slots.into(),
                locale: None,
                timers: None,
            },
            calendars: Calendars::with_rows(
                crate::calendar_widget::Rows {
                    middle: rows,
                    bottom: rows,
                    quote_rows: 5,
                },
                None,
            ),
        }
    }

    fn clock_widget() -> Widget<'static> {
        Widget::Clock(Clock {
            today: day(0, "Thursday", "1 January"),
            tomorrow: day(DAY_S * 1000, "Friday", "2 January"),
        })
    }

    fn forecast(current: Option<protocol::weather::Reading>) -> Widget<'static> {
        Widget::Weather(Forecast {
            today: None,
            date: Date(0),
            days: [protocol::weather::Day::EMPTY; protocol::weather::DAYS_MAX],
            current,
        })
    }

    /// A calendar of the first day with `events`.
    fn calendar<'a>(events: &'a [Event<'a>]) -> Widget<'a> {
        let zone = TimeZone {
            offset_s: 0,
            next: None,
        };
        let mut calendar = Calendar {
            date: Date(0),
            days: 1,
            event_counts: [0; protocol::calendar::DAYS_MAX],
            events: Events::from(events),
        };
        calendar.event_counts[0] = calendar.day_events(0, zone).count() as u16;
        Widget::Calendar(calendar)
    }

    fn next(home: &Home, now: UtcSeconds) -> Option<UtcSeconds> {
        let seen = Seen {
            state: Some(&home.state),
            now: Some(UtcMillis(now.0 * 1000)),
            ..Seen::default()
        };
        next_change(&seen, &Layout::of(seen.state), &home.calendars)
    }

    #[test]
    fn a_calendar_with_no_clock_wakes_at_its_own_change() {
        // Three events for two rows: the first, ending at 09:20, gives up its row at 10:00.
        let events = [
            timed(at(8, 50), 30, "A"),
            timed(at(12, 0), 60, "B"),
            timed(at(13, 0), 60, "C"),
        ];
        let short = home(vec![(overview::MIDDLE_1, calendar(&events))], 2);
        assert_eq!(next(&short, at(9, 30)), Some(at(10, 0)));
        // On a day that fits, the next local midnight.
        let fits = home(vec![(overview::MIDDLE_1, calendar(&events))], 13);
        assert_eq!(next(&fits, at(9, 30)), Some(UtcSeconds(DAY_S)));
    }

    #[test]
    fn a_clock_wakes_at_the_next_minute() {
        let events = [timed(at(8, 50), 30, "A")];
        let both = home(
            vec![
                (overview::TOP_1, clock_widget()),
                (overview::MIDDLE_1, calendar(&events)),
            ],
            13,
        );
        let now = UtcSeconds(9 * HOUR_S + 30 * 60 + 17);
        assert_eq!(next(&both, now), Some(at(9, 31)));
        let alone = home(vec![(overview::TOP_1, clock_widget())], 13);
        assert_eq!(next(&alone, now), Some(at(9, 31)));
    }

    #[test]
    fn the_weather_wakes_at_midnight_or_when_its_reading_ends() {
        let plain = home(vec![(overview::TOP_2, forecast(None))], 13);
        assert_eq!(next(&plain, at(9, 30)), Some(UtcSeconds(DAY_S)));
        let reading = protocol::weather::Reading {
            degrees: 20,
            observed: at(9, 0),
        };
        let read = home(vec![(overview::TOP_2, forecast(Some(reading)))], 13);
        let shown_for = protocol::weather::CURRENT_SHOWN_FOR_S;
        assert_eq!(shown_for, 12 * HOUR_S);
        assert_eq!(next(&read, at(9, 30)), Some(at(21, 1)));
        // A reading not yet shown starts the wake before it does.
        assert_eq!(next(&read, at(8, 0)), Some(at(8, 55)));
        // A forecast that is stale gives nothing.
        assert_eq!(next(&plain, UtcSeconds(2 * DAY_S)), None);
    }

    #[test]
    fn nothing_that_changes_by_itself_gives_none() {
        let empty = home(vec![], 13);
        assert_eq!(next(&empty, at(9, 30)), None);
        let events = [timed(at(8, 50), 30, "A")];
        // A calendar gone stale and a state before a clock reading say nothing either.
        let stale = home(vec![(overview::MIDDLE_1, calendar(&events))], 13);
        assert_eq!(next(&stale, UtcSeconds(2 * DAY_S)), None);
        let seen = Seen {
            state: Some(&stale.state),
            ..Seen::default()
        };
        let layout = Layout::of(seen.state);
        assert_eq!(next_change(&seen, &layout, &stale.calendars), None);
        assert_eq!(
            next_change(&Seen::default(), &layout, &stale.calendars),
            None
        );
    }

    #[test]
    fn the_earliest_change_wins() {
        let events = [
            timed(at(8, 50), 30, "A"),
            timed(at(12, 0), 60, "B"),
            timed(at(13, 0), 60, "C"),
        ];
        let reading = protocol::weather::Reading {
            degrees: 20,
            observed: at(9, 0),
        };
        let mixed = |weather| {
            home(
                vec![
                    (overview::TOP_2, weather),
                    (overview::MIDDLE_1, calendar(&events)),
                ],
                2,
            )
        };
        // The calendar's 10:00 comes before the weather's midnight.
        assert_eq!(next(&mixed(forecast(None)), at(9, 30)), Some(at(10, 0)));
        // The reading not yet shown comes before the calendar's 10:00.
        assert_eq!(
            next(&mixed(forecast(Some(reading))), at(8, 0)),
            Some(at(8, 55))
        );
    }

    #[test]
    fn a_clock_in_a_slot_that_cannot_draw_it_gives_no_minute() {
        let events = [timed(at(8, 50), 30, "A")];
        let refused = home(
            vec![
                (overview::MIDDLE_2, clock_widget()),
                (overview::MIDDLE_1, calendar(&events)),
            ],
            13,
        );
        assert_eq!(
            next(&refused, UtcSeconds(9 * HOUR_S + 30 * 60 + 17)),
            Some(UtcSeconds(DAY_S))
        );
    }

    #[test]
    fn a_wake_is_after_now_even_when_a_zone_change_puts_midnight_in_the_past() {
        // Twelve hours ahead until the 2nd of January 00:00Z, then twelve behind: the local
        // date at 01:00Z is the 1st, whose next midnight by the old offset is already past.
        let mut home = home(
            vec![
                (overview::TOP_2, forecast(None)),
                (overview::MIDDLE_1, calendar(&[])),
            ],
            13,
        );
        home.state.context.tz = TimeZone {
            offset_s: 12 * 3600,
            next: Some(protocol::TimeZoneChange {
                at: UtcSeconds(DAY_S),
                offset_s: -12 * 3600,
            }),
        };
        let now = UtcSeconds(DAY_S + HOUR_S);
        // The local date is the 1st again, and its day ends at the 2nd's midnight by the new
        // offset, 12:00Z.
        let wake = next(&home, now).unwrap();
        assert_eq!(wake, UtcSeconds(DAY_S + 12 * HOUR_S));
    }

    #[test]
    fn a_widget_instant_in_the_past_is_skipped() {
        let now = UtcSeconds(1000);
        let later = Some(UtcSeconds(1500));
        assert_eq!(
            earliest_after(now, [Some(UtcSeconds(900)), later, Some(UtcSeconds(2000))]),
            later
        );
        assert_eq!(earliest_after(now, [Some(now), later]), later);
        assert_eq!(earliest_after(now, [Some(UtcSeconds(900)), None]), None);
        assert_eq!(earliest_after(now, [None, None]), None);
    }

    #[test]
    fn the_clock_is_read_only_for_a_layout_with_one() {
        let events = [timed(at(8, 50), 30, "A")];
        let clock_text_at = |home: &Home, minute: i64| {
            let seen = Seen {
                state: Some(&home.state),
                now: Some(UtcMillis((9 * HOUR_S + minute * 60) * 1000)),
                ..Seen::default()
            };
            clock_text_on(&seen, &Layout::of(seen.state), &mut widest())
        };
        let calendar_only = home(vec![(overview::MIDDLE_1, calendar(&events))], 13);
        assert_eq!(clock_text_at(&calendar_only, 30), ClockText::default());
        assert_eq!(
            clock_text_at(&calendar_only, 30),
            clock_text_at(&calendar_only, 31)
        );
        let with_clock = home(vec![(overview::TOP_1, clock_widget())], 13);
        assert_ne!(
            clock_text_at(&with_clock, 30),
            clock_text_at(&with_clock, 31)
        );
        assert_ne!(clock_text_at(&with_clock, 30), ClockText::default());
    }
}
