//! What the kitchen timers say: each timer's place of four, its label and its countdown. No
//! drawing.
//!
//! The countdown is whole minutes, rounded up: "12 min" up to 90 minutes, "1 hr 31 min" above,
//! and hours alone from 10 hours.
//!
//! `now` is the running clock throughout, never the held state's own, which stands still
//! between states: a countdown by it would not move, and its next change would always be due.

use std::fmt;

use localepack::Strings;
use protocol::{TIMERS_MAX, Timer, TimerState, Timers, UtcSeconds};

use crate::strings::{Key, text};

/// The most minutes shown as minutes alone.
const MINUTES_ONLY_MAX: u32 = 90;
/// From this many minutes, hours alone are shown.
const HOURS_ONLY_MIN: u32 = 600;

/// The four places at `now`: each is the timer in that place, or `None`. A timer whose place
/// is past the fourth is not shown, and of two in one place the later is.
///
/// Nothing is allocated.
pub fn view<'a>(
    timers: Option<Timers<'_>>,
    now: UtcSeconds,
    pack: Option<Strings<'a>>,
) -> [Option<Place<'a>>; TIMERS_MAX] {
    let mut places = [None; TIMERS_MAX];
    for timer in timers.iter().flat_map(|timers| timers.iter()) {
        if let Some(slot) = places.get_mut(usize::from(timer.place)) {
            *slot = Some(place(&timer, now, pack));
        }
    }
    places
}

/// One timer's place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place<'a> {
    /// Names the timer for pause, resume and dismiss.
    pub id: u16,
    pub phase: Phase,
    /// "Step 3": the recipe step, counted from 1.
    pub label: Numbers<'a>,
    /// The time left, or "Done".
    pub left: Numbers<'a>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Running,
    Paused,
    /// Running, and at or past its end.
    Finished,
}

/// A pack string with its numbers: each `{}` takes the next of `numbers`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Numbers<'a> {
    pattern: &'a str,
    numbers: [u32; 2],
}

impl<'a> Numbers<'a> {
    fn of(pack: Option<Strings<'a>>, key: Key, numbers: [u32; 2]) -> Self {
        Numbers {
            pattern: text(pack, key),
            numbers,
        }
    }
}

impl fmt::Display for Numbers<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut numbers = self.numbers.iter();
        for (i, part) in self.pattern.split("{}").enumerate() {
            if i > 0 {
                write!(out, "{}", numbers.next().copied().unwrap_or_default())?;
            }
            out.write_str(part)?;
        }
        Ok(())
    }
}

fn place<'a>(timer: &Timer, now: UtcSeconds, pack: Option<Strings<'a>>) -> Place<'a> {
    let (phase, left) = match timer.state {
        TimerState::Running { ends } if ends <= now => (
            Phase::Finished,
            Numbers::of(pack, Key::PackTimerDone, [0; 2]),
        ),
        TimerState::Running { ends } => (
            Phase::Running,
            countdown(left_s(ends, now).div_ceil(60), pack),
        ),
        TimerState::Paused { left_s } => (Phase::Paused, countdown(left_s.div_ceil(60), pack)),
    };
    Place {
        id: timer.id,
        phase,
        label: Numbers::of(pack, Key::PackTimerStep, [u32::from(timer.step) + 1, 0]),
        left,
    }
}

/// The seconds from `now` to `ends`, which is after it; the most a `u32` holds when it is
/// further off. The wire bounds no timer, and such a timer still shows, so it can be dismissed.
fn left_s(ends: UtcSeconds, now: UtcSeconds) -> u32 {
    u32::try_from(ends.0.saturating_sub(now.0)).unwrap_or(u32::MAX)
}

/// How a time of `minutes` reads.
pub fn countdown<'a>(minutes: u32, pack: Option<Strings<'a>>) -> Numbers<'a> {
    if minutes <= MINUTES_ONLY_MAX {
        Numbers::of(pack, Key::PackTimerMin, [minutes, 0])
    } else if minutes < HOURS_ONLY_MIN {
        Numbers::of(pack, Key::PackTimerHrMin, [minutes / 60, minutes % 60])
    } else {
        Numbers::of(pack, Key::PackTimerHr, [minutes.div_ceil(60), 0])
    }
}

/// When the timers' text next changes by itself, after `now`: the end of each running
/// timer, and, while a cooking page is `open`, each change of its countdown's text. A paused
/// or finished timer has none. `None` when nothing is due. The finish is due with the page
/// closed, as the dashboard's tray mark changes then.
pub fn changes_at(timers: Option<Timers<'_>>, now: UtcSeconds, open: bool) -> Option<UtcSeconds> {
    timers?
        .iter()
        .filter_map(|timer| match timer.state {
            TimerState::Running { ends } if ends > now => {
                Some(if open { next_edge(ends, now) } else { ends })
            }
            _ => None,
        })
        .min()
}

/// The first instant after `now` at which the countdown to `ends` (after `now`) reads
/// differently: its whole minutes, rounded up, drop by one; above 10 hours, its hours.
fn next_edge(ends: UtcSeconds, now: UtcSeconds) -> UtcSeconds {
    let minutes = left_s(ends, now).div_ceil(60);
    // Above, not from: at exactly 10 hours the next change is a minute's, to "9 hr 59 min".
    let left_s = if minutes > HOURS_ONLY_MIN {
        3600 * (i64::from(minutes.div_ceil(60)) - 1)
    } else {
        60 * (i64::from(minutes) - 1)
    };
    ends - left_s
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: UtcSeconds = UtcSeconds(1_000_000);

    fn running(id: u16, place: u8, left_s: i64) -> Timer {
        Timer {
            id,
            place,
            key: 7,
            step: 2,
            state: TimerState::Running { ends: NOW + left_s },
        }
    }

    fn paused(id: u16, place: u8, left_s: u32) -> Timer {
        Timer {
            state: TimerState::Paused { left_s },
            ..running(id, place, 0)
        }
    }

    fn left(timer: Timer, now: UtcSeconds) -> String {
        let timers = [timer];
        let shown = view(Some(Timers::from(&timers[..])), now, None);
        shown[usize::from(timer.place)].unwrap().left.to_string()
    }

    #[test]
    fn the_countdown_rounds_up_and_has_three_forms() {
        let table = [
            (1, "1 min"),
            (60, "1 min"),
            (61, "2 min"),
            (12 * 60, "12 min"),
            (90 * 60, "90 min"),
            (90 * 60 + 1, "1 hr 31 min"),
            (120 * 60, "2 hr 0 min"),
            (599 * 60, "9 hr 59 min"),
            (599 * 60 + 1, "10 hr"),
            (600 * 60 + 1, "11 hr"),
            (25 * 3600, "25 hr"),
        ];
        for (left_s, text) in table {
            assert_eq!(left(running(1, 0, left_s), NOW), text, "{left_s} s");
        }
        assert_eq!(left(paused(1, 0, 91 * 60 + 1), NOW), "1 hr 32 min");
    }

    #[test]
    fn a_timer_at_or_past_its_end_is_finished_by_the_clock() {
        for left_s in [0, -1] {
            let timers = [running(1, 1, left_s)];
            let shown = view(Some(Timers::from(&timers[..])), NOW, None)[1].unwrap();
            assert_eq!(shown.phase, Phase::Finished);
            assert_eq!(shown.left.to_string(), "Done");
        }
        let timers = [running(1, 1, 1), paused(2, 2, 60)];
        let places = view(Some(Timers::from(&timers[..])), NOW, None);
        assert_eq!(places[1].unwrap().phase, Phase::Running);
        assert_eq!(places[2].unwrap().phase, Phase::Paused);
        assert_eq!(places[1].unwrap().label.to_string(), "Step 3");
    }

    #[test]
    fn each_timer_keeps_its_place_and_one_past_the_fourth_is_not_shown() {
        let timers = [running(9, 3, 600), running(4, 1, 60), running(5, 4, 60)];
        let places = view(Some(Timers::from(&timers[..])), NOW, None);
        assert!(places[0].is_none() && places[2].is_none());
        assert_eq!(places[1].unwrap().id, 4);
        assert_eq!(places[3].unwrap().id, 9);
        assert_eq!(view(None, NOW, None), [None; TIMERS_MAX]);
    }

    #[test]
    fn a_pack_gives_the_patterns() {
        let mut strings = vec![None; Key::PackTimerDone as usize + 1];
        strings[Key::PackTimerHrMin as usize] = Some("{} h {} m");
        strings[Key::PackTimerStep as usize] = Some("Paso {}");
        let bytes = localepack::pack("xx", "test", &[], &strings).unwrap();
        let pack = localepack::parse(&bytes).unwrap();
        let timers = [running(1, 0, 100 * 60)];
        let shown = view(Some(Timers::from(&timers[..])), NOW, pack.strings())[0].unwrap();
        assert_eq!(shown.left.to_string(), "1 h 40 m");
        assert_eq!(shown.label.to_string(), "Paso 3");
    }

    #[test]
    fn the_text_is_the_same_until_the_edge_and_differs_at_it() {
        for left_s in [
            1, 59, 60, 61, 600, 5399, 5400, 5401, 5460, 35_939, 35_940, 35_941, 36_000, 36_001,
            39_599, 39_600, 39_601, 86_400,
        ] {
            let timer = running(1, 0, left_s);
            let timers = [timer];
            let edge = changes_at(Some(Timers::from(&timers[..])), NOW, true).unwrap();
            let before = left(timer, NOW);
            assert_eq!(left(timer, edge - 1), before, "{left_s} s");
            assert_ne!(left(timer, edge), before, "{left_s} s");
        }
    }

    #[test]
    fn the_earliest_of_several_timers_is_due_and_only_a_finish_with_the_page_closed() {
        let timers = [running(1, 0, 600), running(2, 1, 100), paused(3, 2, 5)];
        let timers = Some(Timers::from(&timers[..]));
        assert_eq!(changes_at(timers, NOW, true), Some(NOW + 40));
        assert_eq!(changes_at(timers, NOW, false), Some(NOW + 100));
    }

    #[test]
    fn nothing_is_due_while_paused_finished_or_without_timers() {
        let timers = [paused(1, 0, 30), running(2, 1, 0), running(3, 2, -50)];
        let timers = Some(Timers::from(&timers[..]));
        assert_eq!(changes_at(timers, NOW, true), None);
        assert_eq!(changes_at(timers, NOW, false), None);
        assert_eq!(changes_at(Some(Timers::from(&[][..])), NOW, true), None);
        assert_eq!(changes_at(None, NOW, true), None);
    }

    #[test]
    fn a_timer_that_ends_as_late_as_can_be_shows_and_is_due_later() {
        let far = Timer {
            state: TimerState::Running {
                ends: UtcSeconds(i64::MAX),
            },
            ..running(1, 0, 0)
        };
        let timers = [far];
        let timers = Some(Timers::from(&timers[..]));
        for now in [NOW, UtcSeconds(i64::MIN)] {
            assert_eq!(view(timers, now, None)[0].unwrap().phase, Phase::Running);
            assert!(changes_at(timers, now, true).unwrap() > now);
        }
    }
}
