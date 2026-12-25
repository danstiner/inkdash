//! What the timers say: each timer's name and its countdown. No drawing.
//!
//! The countdown is whole minutes, rounded up: "12 min" up to 90 minutes, "1 hr 31 min" above,
//! and hours alone from 10 hours.
//!
//! `now` is the running clock throughout, never the held state's own, which stands still
//! between states: a countdown by it would not move, and its next change would always be due.

use std::fmt;

use localepack::Strings;
use protocol::{Timer, TimerState, Timers, UtcSeconds};

use crate::strings::{Key, text};

const MINUTES_ONLY_MAX: u32 = 90;
const HOURS_ONLY_MIN: u32 = 600;

/// The timers at `now`, in the order the state has them.
///
/// Nothing is allocated.
pub fn rows<'a>(
    timers: Option<Timers<'a>>,
    now: UtcSeconds,
    pack: Option<Strings<'a>>,
) -> impl Iterator<Item = Row<'a>> {
    timers
        .into_iter()
        .flat_map(|timers| timers.iter())
        .map(move |timer| row(&timer, now, pack))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row<'a> {
    /// Names the timer for pause, resume and dismiss.
    pub id: u16,
    pub phase: Phase,
    pub name: &'a str,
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

fn row<'a>(timer: &Timer<'a>, now: UtcSeconds, pack: Option<Strings<'a>>) -> Row<'a> {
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
    Row {
        id: timer.id,
        phase,
        name: timer.name,
        left,
    }
}

/// Clamps to `u32::MAX` when `ends` is far off. The wire bounds no timer, and such a timer
/// still shows, so it can be dismissed.
fn left_s(ends: UtcSeconds, now: UtcSeconds) -> u32 {
    u32::try_from(ends.0.saturating_sub(now.0)).unwrap_or(u32::MAX)
}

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

    fn running(id: u16, left_s: i64) -> Timer<'static> {
        Timer {
            id,
            name: "Pasta",
            key: None,
            state: TimerState::Running { ends: NOW + left_s },
        }
    }

    fn paused(id: u16, left_s: u32) -> Timer<'static> {
        Timer {
            state: TimerState::Paused { left_s },
            ..running(id, 0)
        }
    }

    fn shown<'a>(timers: &'a [Timer<'a>], now: UtcSeconds) -> Vec<Row<'a>> {
        rows(Some(Timers::from(timers)), now, None).collect()
    }

    fn left(timer: Timer, now: UtcSeconds) -> String {
        shown(&[timer], now)[0].left.to_string()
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
            assert_eq!(left(running(1, left_s), NOW), text, "{left_s} s");
        }
        assert_eq!(left(paused(1, 91 * 60 + 1), NOW), "1 hr 32 min");
    }

    #[test]
    fn a_timer_at_or_past_its_end_is_finished_by_the_clock() {
        for left_s in [0, -1] {
            let timers = [running(1, left_s)];
            let row = shown(&timers, NOW)[0];
            assert_eq!(row.phase, Phase::Finished);
            assert_eq!(row.left.to_string(), "Done");
        }
    }

    #[test]
    fn the_rows_are_the_timers_in_their_order_each_with_its_name() {
        let named = Timer {
            name: "10 min",
            ..paused(4, 60)
        };
        let timers = [running(9, 600), named, running(5, 1)];
        let said: Vec<_> = shown(&timers, NOW)
            .iter()
            .map(|row| (row.id, row.name, row.phase))
            .collect();
        assert_eq!(
            said,
            [
                (9, "Pasta", Phase::Running),
                (4, "10 min", Phase::Paused),
                (5, "Pasta", Phase::Running),
            ]
        );
        assert_eq!(rows(None, NOW, None).count(), 0);
    }

    #[test]
    fn a_pack_gives_the_patterns() {
        let mut strings = vec![None; Key::PackTimerDone as usize + 1];
        strings[Key::PackTimerHrMin as usize] = Some("{} h {} m");
        let bytes = localepack::pack("xx", "test", &[], &strings).unwrap();
        let pack = localepack::parse(&bytes).unwrap();
        let timers = [running(1, 100 * 60)];
        let row = rows(Some(Timers::from(&timers[..])), NOW, pack.strings())
            .next()
            .unwrap();
        assert_eq!(row.left.to_string(), "1 h 40 m");
    }

    #[test]
    fn the_text_is_the_same_until_the_edge_and_differs_at_it() {
        for left_s in [
            1, 59, 60, 61, 600, 5399, 5400, 5401, 5460, 35_939, 35_940, 35_941, 36_000, 36_001,
            39_599, 39_600, 39_601, 86_400,
        ] {
            let timer = running(1, left_s);
            let timers = [timer];
            let edge = changes_at(Some(Timers::from(&timers[..])), NOW, true).unwrap();
            let before = left(timer, NOW);
            assert_eq!(left(timer, edge - 1), before, "{left_s} s");
            assert_ne!(left(timer, edge), before, "{left_s} s");
        }
    }

    #[test]
    fn the_earliest_of_several_timers_is_due_and_only_a_finish_with_the_page_closed() {
        let timers = [running(1, 600), running(2, 100), paused(3, 5)];
        let timers = Some(Timers::from(&timers[..]));
        assert_eq!(changes_at(timers, NOW, true), Some(NOW + 40));
        assert_eq!(changes_at(timers, NOW, false), Some(NOW + 100));
    }

    #[test]
    fn nothing_is_due_while_paused_finished_or_without_timers() {
        let timers = [paused(1, 30), running(2, 0), running(3, -50)];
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
            ..running(1, 0)
        };
        let timers = [far];
        let timers = Some(Timers::from(&timers[..]));
        for now in [NOW, UtcSeconds(i64::MIN)] {
            let row = rows(timers, now, None).next().unwrap();
            assert_eq!(row.phase, Phase::Running);
            assert!(changes_at(timers, now, true).unwrap() > now);
        }
    }
}
