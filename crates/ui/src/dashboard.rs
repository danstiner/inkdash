//! What the dashboard says of what the device has seen. The caller fills a `Seen` from its
//! link to the add-on and calls `show`; nothing here reads a clock.

use protocol::{
    Clock, Context, DashState, Day, LayoutId, Locale, Slot, TimeFormat, TimeZone, UtcMillis,
    Widget, home, write_time,
};
use slint::ComponentHandle;

use crate::{App, printable};

/// The widget in each slot of the grid layout, by the slot's number (`protocol::home`).
/// "" is the stand-in.
pub const WIDGETS: [&str; 7] = ["clock", "", "", "", "", "", ""];

const DAY_MS: i64 = 86_400_000;

/// Days back from which the line stops dating the last word.
const STALE_DAYS: i64 = 7;

/// For a state with no locale: the fallback's time with English short weekdays. The fallback
/// has no weekday, and a time some days old would read as today's.
const ENGLISH: Locale = Locale {
    time: TimeFormat {
        with_weekday: "{E} {HH}:{mm}",
        ..TimeFormat::FALLBACK
    },
    weekdays: ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"],
    digits: None,
};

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
}

/// The clock's text, as the fonts can draw it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClockText {
    pub weekday: String,
    pub date: String,
    /// How the link stands; empty while it is online. Its words are English for now.
    pub line: String,
}

pub fn clock_text(seen: &Seen) -> ClockText {
    let day = shown(seen);
    ClockText {
        weekday: printable(day.map_or("", |d| d.weekday)),
        date: printable(day.map_or("", |d| d.date)),
        line: printable(&line(seen)),
    }
}

/// A text that is the same redraws nothing.
pub fn show(app: &App, seen: &Seen) {
    let (text, shown) = (clock_text(seen), app.global::<crate::ClockText>());
    shown.set_weekday(text.weekday.into());
    shown.set_date(text.date.into());
    shown.set_line(text.line.into());
}

/// An invented home at the start of a Wednesday, an hour ahead of UTC: for the pages the
/// desktop writes, the goldens and the tests. No app shows it unless it is asked to.
pub fn invented() -> DashState<'static> {
    let start = 1_790_722_800_000;
    let day = |starts, weekday, date| Day {
        starts: UtcMillis(starts),
        weekday,
        date,
    };
    let clock = Clock {
        today: day(start, "Wednesday", "30 September"),
        tomorrow: day(start + DAY_MS, "Thursday", "1 October"),
    };
    let tz = TimeZone {
        offset_s: 3_600,
        next: None,
    };
    DashState {
        context: Context {
            now: UtcMillis(start),
            tz,
        },
        layout: LayoutId::HOME,
        slots: vec![Slot {
            id: home::TOP_1,
            widget: Widget::Clock(clock),
        }]
        .into(),
        locale: None,
    }
}

/// Shows `invented` at nine in the morning, its add-on lost since 21:40 the evening before.
pub fn show_invented(app: &App) {
    let home = invented();
    let start = home.context.now.0;
    let seen = Seen {
        state: Some(&home),
        heard: Heard::Lost,
        last_heard: Some(UtcMillis(start - 140 * 60_000)),
        now: Some(UtcMillis(start + 9 * 3_600_000)),
    };
    show(app, &seen);
}

/// When the clock next changes with no word from the add-on: a day of the clock starts,
/// its last one ends or, while the add-on is lost, the line gains its weekday, goes stale or
/// moves with a change of offset, for it is written in the offset in force. Waking then
/// recomputes the midnights in the new offset. It changes at no other time, and a wake
/// costs power.
pub fn changes_at(seen: &Seen) -> Option<UtcMillis> {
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
    let slot = WIDGETS.iter().position(|w| *w == "clock")?;
    let filled = state.slots.iter().filter(|s| usize::from(s.id.0) == slot);
    match filled.last()?.widget {
        Widget::Clock(clock) => Some(clock),
        Widget::Unknown => None,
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

fn line(seen: &Seen) -> String {
    match seen.heard {
        Heard::Online => String::new(),
        Heard::NotSetUp => "Not set up".into(),
        Heard::UpdateNeeded => "Update needed".into(),
        Heard::Never => "Not updated yet".into(),
        // Lost before any state came: there is nothing to date.
        Heard::Lost => last_updated(seen).unwrap_or_else(|| "Not updated yet".into()),
    }
}

/// When the add-on was last heard, in local time by the offset in force now: the time when
/// that was today, the weekday and the time in the six days before, and no time when it is
/// a week or more ago, where a weekday would be taken for this week's.
fn last_updated(seen: &Seen) -> Option<String> {
    let (state, heard, now) = (seen.state?, seen.last_heard?, seen.now?);
    let offset = offset_ms(&state.context.tz, now);
    let day = local_day(heard, offset);
    let weekday = match local_day(now, offset).saturating_sub(day) {
        ..=0 => None,
        // Monday is 0, and the epoch's first day was a Thursday.
        1..=6 => Some((day + 3).rem_euclid(7) as usize),
        _ => return Some("Not updated for a week".into()),
    };
    let minute = heard.0.saturating_add(offset).rem_euclid(DAY_MS) / 60_000;
    let mut line = String::from("Last updated ");
    let locale = state.locale.as_ref().unwrap_or(&ENGLISH);
    // Writing to a String cannot fail.
    let _ = write_time(&mut line, Some(locale), minute as u16, weekday);
    Some(line)
}

#[cfg(test)]
mod tests {
    use protocol::{Period, TimeZoneChange};

    use super::*;

    const HOUR: i64 = 3_600_000;
    /// The start of `invented`'s Wednesday.
    const WEDNESDAY: i64 = 1_790_722_800_000;

    fn day(starts: i64, weekday: &'static str, date: &'static str) -> Day<'static> {
        Day {
            starts: UtcMillis(starts),
            weekday,
            date,
        }
    }

    fn state(locale: Option<Locale<'static>>) -> DashState<'static> {
        DashState {
            locale,
            ..invented()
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
            },
            weekdays: ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"],
            digits: None,
        }
    }

    fn seen<'a>(state: &'a DashState<'a>, heard: Heard, last: i64, now: i64) -> Seen<'a> {
        Seen {
            state: Some(state),
            heard,
            last_heard: Some(UtcMillis(WEDNESDAY + last)),
            now: Some(UtcMillis(WEDNESDAY + now)),
        }
    }

    #[test]
    fn the_day_holding_now_is_shown() {
        let state = state(None);
        let at = |now| {
            let m = clock_text(&seen(&state, Heard::Online, 0, now));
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
        assert_eq!(clock_text(&seen), ClockText::default());
        assert_eq!(changes_at(&seen), None);
        let none = Seen::default();
        assert_eq!(clock_text(&none).line, "Not set up");
        assert_eq!(clock_text(&none).weekday, "");
    }

    #[test]
    fn the_line_is_empty_when_online() {
        let state = state(None);
        assert_eq!(clock_text(&seen(&state, Heard::Online, 0, HOUR)).line, "");
    }

    #[test]
    fn lost_says_when_and_adds_the_day_when_it_is_not_today() {
        let (plain, local) = (state(None), state(Some(locale())));
        let line = |state, last, now| clock_text(&seen(state, Heard::Lost, last, now)).line;
        // 14:05 on Wednesday, seen that evening.
        let last = 14 * HOUR + 5 * 60_000;
        assert_eq!(line(&plain, last, 20 * HOUR), "Last updated 14:05");
        assert_eq!(line(&local, last, 20 * HOUR), "Last updated 2:05 pm");
        // From midnight, and for six days, the weekday comes first.
        assert_eq!(line(&local, last, 24 * HOUR), "Last updated Wed 2:05 pm");
        assert_eq!(
            line(&local, last, 7 * 24 * HOUR - 1),
            "Last updated Wed 2:05 pm"
        );
        assert_eq!(line(&local, last, 7 * 24 * HOUR), "Not updated for a week");
        // With no locale, the weekday is English and the time the fallback's.
        assert_eq!(line(&plain, last, 24 * HOUR), "Last updated Wed 14:05");
        assert_eq!(
            line(&plain, last, 7 * 24 * HOUR - 1),
            "Last updated Wed 14:05"
        );
        assert_eq!(line(&plain, last - 48 * HOUR, 0), "Last updated Mon 14:05");
        // Sunday is the last of the week.
        assert_eq!(
            line(&local, last - 72 * HOUR, 0),
            "Last updated Sun 2:05 pm"
        );
    }

    #[test]
    fn each_other_status_has_its_words() {
        let state = state(None);
        let line = |heard| clock_text(&seen(&state, heard, 0, HOUR)).line;
        assert_eq!(line(Heard::NotSetUp), "Not set up");
        assert_eq!(line(Heard::Never), "Not updated yet");
        assert_eq!(line(Heard::UpdateNeeded), "Update needed");
        let mut never = seen(&state, Heard::Lost, 0, HOUR);
        never.last_heard = None;
        assert_eq!(clock_text(&never).line, "Not updated yet");
    }

    #[test]
    fn add_on_text_is_made_printable() {
        let mut state = state(Some(locale()));
        state.locale.as_mut().unwrap().weekdays[2] = "W\te\u{301}d";
        let clock = Clock {
            today: day(WEDNESDAY, " Wednes\tday ", "30\u{3000}September 健"),
            tomorrow: day(WEDNESDAY + 24 * HOUR, "", ""),
        };
        state.slots = vec![Slot {
            id: home::TOP_1,
            widget: Widget::Clock(clock),
        }]
        .into();
        let m = clock_text(&seen(&state, Heard::Lost, 0, 0));
        assert_eq!(
            (m.weekday, m.date),
            ("Wednes day".into(), "30 September".into())
        );
        let m = clock_text(&seen(&state, Heard::Lost, 0, 24 * HOUR));
        assert_eq!(m.line, "Last updated W ed 12:00 am");
    }

    #[test]
    fn it_changes_when_a_day_turns() {
        let state = state(None);
        let at = |heard, now| changes_at(&seen(&state, heard, 0, now)).map(|at| at.0 - WEDNESDAY);
        assert_eq!(at(Heard::Online, -HOUR), Some(0));
        assert_eq!(at(Heard::Online, 0), Some(24 * HOUR));
        assert_eq!(at(Heard::Online, 24 * HOUR), Some(48 * HOUR));
        assert_eq!(at(Heard::Online, 48 * HOUR), None);
        // Lost two days on, the line next changes when it goes stale, not at each midnight.
        assert_eq!(at(Heard::Lost, 50 * HOUR), Some(7 * 24 * HOUR));
        // Lost the same day, it next changes at midnight, when it gains its weekday.
        assert_eq!(
            changes_at(&seen(&state, Heard::Lost, 0, HOUR)).map(|at| at.0 - WEDNESDAY),
            Some(24 * HOUR)
        );
    }

    #[test]
    fn a_stale_line_has_no_midnight_wake() {
        let state = state(None);
        let at = |last, now| changes_at(&seen(&state, Heard::Lost, last, now));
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
    fn a_last_heard_in_the_future_reads_as_today() {
        let state = state(None);
        let m = clock_text(&seen(&state, Heard::Lost, 5 * HOUR, HOUR));
        assert_eq!(m.line, "Last updated 05:00");
    }

    #[test]
    fn a_last_heard_at_local_midnight_is_that_day() {
        let state = state(None);
        let line = |now| clock_text(&seen(&state, Heard::Lost, 0, now)).line;
        assert_eq!(line(HOUR), "Last updated 00:00");
        assert_eq!(line(24 * HOUR), "Last updated Wed 00:00");
        // One millisecond before midnight belongs to the day before.
        let mut before = seen(&state, Heard::Lost, 0, HOUR);
        before.last_heard = Some(UtcMillis(WEDNESDAY - 1));
        assert_eq!(clock_text(&before).line, "Last updated Tue 23:59");
    }

    #[test]
    fn a_lost_line_wakes_when_the_offset_changes() {
        // The clocks go forward an hour at 02:00 on Friday, after the clock's days are over.
        let mut state = state(None);
        let change = UtcMillis(WEDNESDAY + 48 * HOUR + HOUR);
        state.context.tz.next = Some(TimeZoneChange {
            at: change,
            offset_s: 7_200,
        });
        // Friday 00:30, lost since Wednesday: the line's time moves at the change.
        assert_eq!(
            changes_at(&seen(&state, Heard::Lost, 0, 48 * HOUR + HOUR / 2)),
            Some(change)
        );
        // After it, the line next goes stale at next Wednesday's midnight in the new offset.
        let after = 48 * HOUR + 2 * HOUR;
        assert_eq!(
            changes_at(&seen(&state, Heard::Lost, 0, after)),
            Some(UtcMillis(WEDNESDAY + 7 * 24 * HOUR - HOUR))
        );
        // Online, a change of offset wakes nothing.
        assert_eq!(
            changes_at(&seen(&state, Heard::Online, 0, 48 * HOUR + HOUR / 2)),
            None
        );
    }
}
