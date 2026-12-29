//! What the timers say: each timer's name and its countdown. No drawing.
//!
//! The countdown is whole minutes, rounded up: "12 min" up to 90 minutes, "1 hr 31 min" above,
//! and hours alone from 10 hours. Past its end a timer counts how late it is, rounded down:
//! "0 min", then "\u{2212}1 min", so a glance says how long it has been waiting.
//!
//! `now` is the running clock throughout, never the held state's own, which stands still
//! between states: a countdown by it would not move, and its next change would always be due.

use std::fmt::{self, Write};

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
    /// The time left, or how late a finished timer is.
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
    /// Written behind U+2212, the true minus.
    minus: bool,
}

impl<'a> Numbers<'a> {
    fn of(pack: Option<Strings<'a>>, key: Key, numbers: [u32; 2]) -> Self {
        Numbers {
            pattern: text(pack, key),
            numbers,
            minus: false,
        }
    }

    /// The text in two pieces, for the timers widget: a lone number with its sign and then
    /// its unit ("12", "min"), or for two numbers the line each makes ("1 hr", "31 min").
    /// `true` says they are lines. A number too long for the widget's large digits is a line
    /// with its unit: the wire bounds no timer's length.
    pub fn pieces(&self) -> (String, String, bool) {
        let mut parts = self.pattern.split("{}");
        let (before, middle) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
        let minus = if self.minus { "\u{2212}" } else { "" };
        let [first, second] = self.numbers;
        match parts.next() {
            Some(after) => (
                format!("{minus}{before}{first}{}", middle.trim_end()),
                format!("{second}{after}"),
                true,
            ),
            None if first >= 100 => (self.to_string(), String::new(), true),
            None => (
                format!("{minus}{first}"),
                format!("{before}{middle}").trim().into(),
                false,
            ),
        }
    }
}

impl fmt::Display for Numbers<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.minus {
            out.write_char('\u{2212}')?;
        }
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
        TimerState::Running { ends } if ends <= now => {
            (Phase::Finished, late(seconds(ends, now) / 60, pack))
        }
        TimerState::Running { ends } => (
            Phase::Running,
            countdown(seconds(now, ends).div_ceil(60), pack),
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

/// The seconds from `from` to `to`, which is not before it. Clamps to `u32::MAX` when they are
/// far apart. The wire bounds no timer, and such a timer still shows, so it can be dismissed.
fn seconds(from: UtcSeconds, to: UtcSeconds) -> u32 {
    u32::try_from(to.0.saturating_sub(from.0)).unwrap_or(u32::MAX)
}

/// A timer's length as a chip offers it: to the second under an hour, where a countdown rounds
/// up to the minute, and whole hours as hours alone, where a countdown keeps its minutes.
pub fn length<'a>(seconds: u32, pack: Option<Strings<'a>>) -> Numbers<'a> {
    match (seconds / 60, seconds % 60) {
        (0, s) => Numbers::of(pack, Key::PackTimerSec, [s, 0]),
        (m @ 60.., 0) if m % 60 == 0 => Numbers::of(pack, Key::PackTimerHr, [m / 60, 0]),
        (m @ 1..60, s @ 1..) => Numbers::of(pack, Key::PackTimerMinSec, [m, s]),
        (m, s) => countdown(m + u32::from(s > 0), pack),
    }
}

fn countdown<'a>(minutes: u32, pack: Option<Strings<'a>>) -> Numbers<'a> {
    if minutes <= MINUTES_ONLY_MAX {
        Numbers::of(pack, Key::PackTimerMin, [minutes, 0])
    } else if minutes < HOURS_ONLY_MIN {
        Numbers::of(pack, Key::PackTimerHrMin, [minutes / 60, minutes % 60])
    } else {
        Numbers::of(pack, Key::PackTimerHr, [minutes.div_ceil(60), 0])
    }
}

/// How late a finished timer is, `minutes` past its end. The hours alone round down, as the
/// minutes late do, where a countdown's round up.
fn late<'a>(minutes: u32, pack: Option<Strings<'a>>) -> Numbers<'a> {
    let shown = if minutes >= HOURS_ONLY_MIN {
        minutes - minutes % 60
    } else {
        minutes
    };
    Numbers {
        minus: minutes > 0,
        ..countdown(shown, pack)
    }
}

/// When the timers' text next changes by itself, after `now`: the end of each running
/// timer, and, while the timers are drawn (`open`), each change of a running or finished timer's
/// text. A paused timer has none. `None` when nothing is due. The finish is due with the page
/// closed, as the dashboard's tray mark changes then.
pub fn changes_at(timers: Option<Timers<'_>>, now: UtcSeconds, open: bool) -> Option<UtcSeconds> {
    timers?
        .iter()
        .filter_map(|timer| match timer.state {
            TimerState::Running { ends } if ends > now => {
                Some(if open { next_edge(ends, now) } else { ends })
            }
            // Not after `now` when the seconds late were clamped: that text no longer changes.
            TimerState::Running { ends } if open => {
                Some(next_late_edge(ends, now)).filter(|at| *at > now)
            }
            _ => None,
        })
        .min()
}

/// The first instant after `now` at which the countdown to `ends` (after `now`) reads
/// differently: its whole minutes, rounded up, drop by one; above 10 hours, its hours.
fn next_edge(ends: UtcSeconds, now: UtcSeconds) -> UtcSeconds {
    let minutes = seconds(now, ends).div_ceil(60);
    // Above, not from: at exactly 10 hours the next change is a minute's, to "9 hr 59 min".
    let left_s = if minutes > HOURS_ONLY_MIN {
        3600 * (i64::from(minutes.div_ceil(60)) - 1)
    } else {
        60 * (i64::from(minutes) - 1)
    };
    ends - left_s
}

/// The first instant after `now` at which a timer that finished at `ends` (not after `now`)
/// reads differently: its whole minutes late go up by one; from 10 hours, its hours.
fn next_late_edge(ends: UtcSeconds, now: UtcSeconds) -> UtcSeconds {
    let minutes = i64::from(seconds(ends, now) / 60);
    let late_s = if minutes >= i64::from(HOURS_ONLY_MIN) {
        3600 * (minutes / 60 + 1)
    } else {
        60 * (minutes + 1)
    };
    ends + late_s
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: UtcSeconds = UtcSeconds(1_000_000);

    fn running(id: u16, left_s: i64) -> Timer<'static> {
        Timer {
            id,
            name: "Pasta",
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
    fn a_length_is_said_to_the_second_under_an_hour_and_whole_hours_alone() {
        let table = [
            (30, "30 sec"),
            (60, "1 min"),
            (90, "1 min 30 sec"),
            (3600, "1 hr"),
            (2 * 3600, "2 hr"),
            (150 * 60, "2 hr 30 min"),
        ];
        for (seconds, text) in table {
            assert_eq!(length(seconds, None).to_string(), text, "{seconds} s");
        }
    }

    #[test]
    fn a_timer_past_its_end_counts_how_late_rounding_down() {
        let table = [
            (0, "0 min"),
            (59, "0 min"),
            (60, "\u{2212}1 min"),
            (119, "\u{2212}1 min"),
            (90 * 60, "\u{2212}90 min"),
            (91 * 60, "\u{2212}1 hr 31 min"),
            (599 * 60 + 59, "\u{2212}9 hr 59 min"),
            (600 * 60, "\u{2212}10 hr"),
            (659 * 60 + 59, "\u{2212}10 hr"),
            (660 * 60, "\u{2212}11 hr"),
        ];
        for (late_s, text) in table {
            let timers = [running(1, -late_s)];
            let row = shown(&timers, NOW)[0];
            assert_eq!(row.phase, Phase::Finished);
            assert_eq!(row.left.to_string(), text, "{late_s} s late");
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
    fn the_pieces_are_a_number_and_its_unit_or_two_lines() {
        let pieces = |left_s| row(&running(1, left_s), NOW, None).left.pieces();
        let owned = |a: &str, b: &str, lines| (a.to_string(), b.to_string(), lines);
        assert_eq!(pieces(12 * 60), owned("12", "min", false));
        assert_eq!(pieces(-61), owned("\u{2212}1", "min", false));
        assert_eq!(pieces(91 * 60), owned("1 hr", "31 min", true));
        assert_eq!(pieces(11 * 3600), owned("11", "hr", false));
        assert_eq!(pieces(-100 * 3600), owned("\u{2212}100 hr", "", true));
    }

    #[test]
    fn a_pack_gives_the_patterns() {
        let mut strings = vec![None; Key::PackTimerHr as usize + 1];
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
            39_599, 39_600, 39_601, 86_400, 0, -1, -59, -60, -61, -5400, -5459, -5460, -35_940,
            -35_999, -36_000, -36_001, -39_599, -39_600,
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
    fn a_finished_timer_is_due_each_minute_with_the_page_open_and_a_paused_one_never() {
        let timers = [paused(1, 30), running(2, 0), running(3, -50)];
        let timers = Some(Timers::from(&timers[..]));
        assert_eq!(changes_at(timers, NOW, true), Some(NOW + 10));
        assert_eq!(changes_at(timers, NOW, false), None);
        let timers = [paused(1, 30)];
        assert_eq!(changes_at(Some(Timers::from(&timers[..])), NOW, true), None);
        assert_eq!(changes_at(Some(Timers::from(&[][..])), NOW, true), None);
        assert_eq!(changes_at(None, NOW, true), None);
    }

    #[test]
    fn a_timer_that_ended_as_early_as_can_be_shows_and_is_not_due_in_the_past() {
        let early = Timer {
            state: TimerState::Running {
                ends: UtcSeconds(i64::MIN),
            },
            ..running(1, 0)
        };
        let timers = [early];
        let timers = Some(Timers::from(&timers[..]));
        assert_eq!(
            rows(timers, NOW, None).next().unwrap().phase,
            Phase::Finished
        );
        assert_eq!(changes_at(timers, NOW, true), None);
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
