//! What the kitchen timers say: each timer's place of four, its label and its countdown. No
//! drawing.
//!
//! The countdown is whole minutes, rounded up: "12 min" up to 90 minutes, "1 hr 31 min" above,
//! and hours alone from 10 hours. A running timer whose end is not after `now` is finished.

use std::fmt;

use localepack::Strings;
use protocol::TIMER_WIRE_MAX_S;
use protocol::{Kitchen, TIMERS_MAX, Timer, TimerState, UtcSeconds};

use crate::strings::{ENGLISH, Key, NAMES, text};

/// The most minutes shown as minutes alone.
const MINUTES_ONLY_MAX: i64 = 90;
/// From this many minutes, hours alone are shown.
const HOURS_ONLY_MIN: i64 = 600;

/// The four places at `now`: each is the timer in that place, or `None`.
///
/// Nothing is allocated.
pub fn view<'a>(
    kitchen: Option<&Kitchen<'_>>,
    now: UtcSeconds,
    pack: Option<Strings<'a>>,
) -> [Option<Place<'a>>; TIMERS_MAX] {
    let mut places = [None; TIMERS_MAX];
    for timer in kitchen.iter().flat_map(|k| k.timers.iter()) {
        if let Some(slot) = places.get_mut(usize::from(timer.place)) {
            *slot = place(&timer, now, pack);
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
    /// Ink with paper text.
    Finished,
}

/// A pack string with its numbers: each `{}` takes the next of `numbers`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Numbers<'a> {
    pattern: &'a str,
    numbers: [u32; 2],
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

/// The place of `timer`, or `None` when its time left is more than the wire's two days: the
/// state's own clock allowed that, the device's may be far behind, and no number is made up
/// for it.
fn place<'a>(timer: &Timer, now: UtcSeconds, pack: Option<Strings<'a>>) -> Option<Place<'a>> {
    let of = |key, given: &[u32]| numbers(pack, key, given);
    let (phase, left_s) = if timer.finished(now) {
        (Phase::Finished, 0)
    } else {
        match timer.state {
            TimerState::Running { ends } => (Phase::Running, ends.0.saturating_sub(now.0)),
            TimerState::Paused { left_s } => (Phase::Paused, i64::from(left_s)),
        }
    };
    if left_s > i64::from(TIMER_WIRE_MAX_S) {
        log::warn!(
            "timer {} has more than two days left by this clock",
            timer.id
        );
        return None;
    }
    // At most two days, so every number below fits.
    let minutes = up(left_s, 60);
    let left = if phase == Phase::Finished {
        of(Key::PackTimerDone, &[])
    } else {
        countdown(minutes, pack)
    };
    Some(Place {
        id: timer.id,
        phase,
        label: of(Key::PackTimerStep, &[u32::from(timer.step) + 1]),
        left,
    })
}

/// A countdown's words for `minutes` whole minutes: "12 min", "1 hr 31 min", or hours alone from
/// ten. A duration chip says its time the same way.
pub fn countdown<'a>(minutes: i64, pack: Option<Strings<'a>>) -> Numbers<'a> {
    if minutes <= MINUTES_ONLY_MAX {
        numbers(pack, Key::PackTimerMin, &[minutes as u32])
    } else if minutes < HOURS_ONLY_MIN {
        let given = [(minutes / 60) as u32, (minutes % 60) as u32];
        numbers(pack, Key::PackTimerHrMin, &given)
    } else {
        numbers(pack, Key::PackTimerHr, &[up(minutes, 60) as u32])
    }
}

/// `key`'s pattern with `given` for its `{}` places.
fn numbers<'a>(pack: Option<Strings<'a>>, key: Key, given: &[u32]) -> Numbers<'a> {
    let mut numbers = [0; 2];
    numbers[..given.len()].copy_from_slice(given);
    Numbers {
        pattern: pattern(pack, key, given.len()),
        numbers,
    }
}

/// The text of `key` if it has `numbers` places for numbers, else the built-in English.
fn pattern<'a>(pack: Option<Strings<'a>>, key: Key, numbers: usize) -> &'a str {
    let text = text(pack, key);
    if text.matches("{}").count() == numbers {
        text
    } else {
        log::warn!(
            "pack string {} has the wrong places for numbers",
            NAMES[key as usize]
        );
        ENGLISH[key as usize]
    }
}

/// When the timers' text next changes by itself, after `now`: the end of each running
/// timer, and, while a cooking page is `open`, each change of its countdown's text. A paused
/// or finished timer has none. `None` when nothing is due. The finish is due with the page
/// closed, as the dashboard's tray mark changes then.
pub fn changes_at(
    kitchen: Option<&Kitchen<'_>>,
    now: UtcSeconds,
    open: bool,
) -> Option<UtcSeconds> {
    kitchen?
        .timers
        .iter()
        .filter_map(|timer| match timer.state {
            // One with more than two days left by this clock is not shown, so it is not due.
            TimerState::Running { ends }
                if !timer.finished(now)
                    && ends.0.saturating_sub(now.0) <= i64::from(TIMER_WIRE_MAX_S) =>
            {
                Some(if open { next_edge(ends, now) } else { ends })
            }
            _ => None,
        })
        .min()
}

/// `n / by` rounded up, for a positive `n`.
fn up(n: i64, by: i64) -> i64 {
    n.saturating_add(by - 1) / by
}

/// The first instant after `now` at which the countdown to `ends` (after `now`) reads
/// differently: its whole minutes, rounded up, drop by one; above 10 hours, its hours.
fn next_edge(ends: UtcSeconds, now: UtcSeconds) -> UtcSeconds {
    let minutes = up(ends.0.saturating_sub(now.0), 60);
    let left_s = if minutes > HOURS_ONLY_MIN {
        3600 * (up(minutes, 60) - 1)
    } else {
        60 * (minutes - 1)
    };
    UtcSeconds(ends.0.saturating_sub(left_s))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_countdown_says_minutes_then_hours_and_minutes_then_hours() {
        let say = |m| countdown(m, None).to_string();
        assert_eq!(say(1), "1 min");
        assert_eq!(say(90), "90 min");
        assert_eq!(say(91), "1 hr 31 min");
        assert_eq!(say(599), "9 hr 59 min");
        assert_eq!(say(600), "10 hr");
        assert_eq!(say(1440), "24 hr");
    }
    use protocol::cooking::List;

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

    fn kitchen(timers: &[Timer]) -> Kitchen<'_> {
        Kitchen {
            timers: List::from(timers),
        }
    }

    fn left(timer: Timer, now: UtcSeconds) -> String {
        let timers = [timer];
        let k = kitchen(&timers);
        let shown = view(Some(&k), now, None)[usize::from(timer.place)].unwrap();
        shown.left.to_string()
    }

    #[test]
    fn the_countdown_rounds_up_and_has_three_forms() {
        let table = [
            (1, "1 min"),
            (59, "1 min"),
            (60, "1 min"),
            (61, "2 min"),
            (12 * 60, "12 min"),
            (12 * 60 - 1, "12 min"),
            (89 * 60 + 1, "90 min"),
            (90 * 60, "90 min"),
            (90 * 60 + 1, "1 hr 31 min"),
            (91 * 60, "1 hr 31 min"),
            (120 * 60, "2 hr 0 min"),
            (599 * 60, "9 hr 59 min"),
            (599 * 60 + 1, "10 hr"),
            (600 * 60, "10 hr"),
            (600 * 60 + 1, "11 hr"),
            (24 * 3600, "24 hr"),
        ];
        for (left_s, text) in table {
            assert_eq!(left(running(1, 0, left_s), NOW), text, "{left_s} s");
        }
        assert_eq!(left(paused(1, 0, 91 * 60 + 1), NOW), "1 hr 32 min");
        assert_eq!(left(paused(1, 0, 1), NOW), "1 min");
    }

    #[test]
    fn a_timer_at_or_past_its_end_is_finished_by_the_clock() {
        for left_s in [0, -1, -3600] {
            let timers = [running(1, 1, left_s)];
            let k = kitchen(&timers);
            let shown = view(Some(&k), NOW, None)[1].unwrap();
            assert_eq!(shown.phase, Phase::Finished);
            assert_eq!(shown.left.to_string(), "Done");
        }
        let timers = [running(1, 1, 1), paused(2, 2, 60)];
        let k = kitchen(&timers);
        let places = view(Some(&k), NOW, None);
        assert_eq!(places[1].unwrap().phase, Phase::Running);
        assert_eq!(places[2].unwrap().phase, Phase::Paused);
        assert_eq!(places[1].unwrap().label.to_string(), "Step 3");
    }

    #[test]
    fn each_timer_keeps_its_place_and_an_empty_one_stays_empty() {
        let timers = [running(9, 3, 600), running(4, 1, 60)];
        let k = kitchen(&timers);
        let places = view(Some(&k), NOW, None);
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
        let k = kitchen(&timers);
        let shown = view(Some(&k), NOW, pack.strings())[0].unwrap();
        assert_eq!(shown.left.to_string(), "1 h 40 m");
        assert_eq!(shown.label.to_string(), "Paso 3");
    }

    #[test]
    fn the_countdown_wakes_on_every_edge_where_its_text_changes() {
        // Each is the seconds left and the seconds from `NOW` to the edge.
        for (left_s, expect) in [
            (12 * 60, 60),
            (12 * 60 - 1, 59),
            (61, 1),
            (60, 60),
            (1, 1),
            (90 * 60 + 1, 1),
            (90 * 60, 60),
            (600 * 60, 60),
            (600 * 60 + 1, 600 * 60 + 1 - 600 * 60),
            (599 * 60 + 1, 1),
        ] {
            let timers = [running(1, 0, left_s)];
            let k = kitchen(&timers);
            let at = changes_at(Some(&k), NOW, true).unwrap();
            assert_eq!(at.0 - NOW.0, expect, "{left_s} s");
        }
    }

    #[test]
    fn the_text_is_the_same_until_the_edge_and_differs_at_it() {
        for left_s in [
            1, 59, 60, 61, 600, 5399, 5400, 5401, 5460, 35_939, 35_940, 35_941, 36_000, 36_001,
            39_599, 39_600, 39_601, 86_400,
        ] {
            let timer = running(1, 0, left_s);
            let timers = [timer];
            let k = kitchen(&timers);
            let edge = changes_at(Some(&k), NOW, true).unwrap();
            let before = left(timer, NOW);
            assert_eq!(left(timer, UtcSeconds(edge.0 - 1)), before, "{left_s} s");
            assert_ne!(left(timer, edge), before, "{left_s} s");
        }
    }

    #[test]
    fn the_earliest_of_several_timers_is_due() {
        let timers = [running(1, 0, 600), running(2, 1, 100), paused(3, 2, 5)];
        let k = kitchen(&timers);
        assert_eq!(changes_at(Some(&k), NOW, true), Some(NOW + 40));
    }

    #[test]
    fn nothing_is_due_while_paused_finished_or_without_timers() {
        let timers = [paused(1, 0, 30), running(2, 1, 0), running(3, 2, -50)];
        let k = kitchen(&timers);
        assert_eq!(changes_at(Some(&k), NOW, true), None);
        assert_eq!(changes_at(Some(&k), NOW, false), None);
        assert_eq!(changes_at(Some(&kitchen(&[])), NOW, true), None);
        assert_eq!(changes_at(None, NOW, true), None);
    }

    #[test]
    fn with_the_page_closed_only_the_finish_is_due() {
        let timers = [running(1, 0, 600)];
        let k = kitchen(&timers);
        assert_eq!(changes_at(Some(&k), NOW, false), Some(NOW + 600));
    }

    #[test]
    fn a_time_left_beyond_two_days_by_the_devices_clock_leaves_the_place_empty() {
        let year = 365 * 86_400;
        let far = Timer {
            state: TimerState::Running {
                ends: UtcSeconds(i64::MAX),
            },
            ..running(1, 0, 0)
        };
        let timers = [far, running(2, 1, 100), running(3, 2, 2 * 24 * 3600 + 1)];
        let k = kitchen(&timers);
        for now in [NOW, UtcSeconds(NOW.0 - year), UtcSeconds(i64::MIN)] {
            let places = view(Some(&k), now, None);
            assert!(places[0].is_none() && places[2].is_none());
            assert_eq!(places[1].is_some(), now == NOW);
            let due = changes_at(Some(&k), now, true);
            assert_eq!(due.is_some(), now == NOW);
        }
        assert_eq!(changes_at(Some(&k), NOW, true), Some(NOW + 40));
    }

    #[test]
    fn a_time_left_past_a_day_but_within_the_wires_slack_still_shows_in_hours() {
        let timers = [running(1, 0, 25 * 3600)];
        let k = kitchen(&timers);
        let places = view(Some(&k), NOW, None);
        assert_eq!(
            places[0].as_ref().map(|p| p.left.to_string()).as_deref(),
            Some("25 hr")
        );
    }

    #[test]
    fn a_pattern_with_the_wrong_number_of_places_gives_the_english() {
        let mut strings = vec![None; Key::PackTimerDone as usize + 1];
        strings[Key::PackTimerMin as usize] = Some("{} {} min");
        strings[Key::PackTimerHrMin as usize] = Some("{} hr");
        strings[Key::PackTimerStep as usize] = Some("Step");
        strings[Key::PackTimerDone as usize] = Some("Done {}");
        let bytes = localepack::pack("xx", "test", &[], &strings).unwrap();
        let pack = localepack::parse(&bytes).unwrap();
        let timers = [
            running(1, 0, 5 * 60),
            running(2, 1, 100 * 60),
            running(3, 2, 0),
        ];
        let k = kitchen(&timers);
        let places = view(Some(&k), NOW, pack.strings());
        assert_eq!(places[0].unwrap().left.to_string(), "5 min");
        assert_eq!(places[0].unwrap().label.to_string(), "Step 3");
        assert_eq!(places[1].unwrap().left.to_string(), "1 hr 40 min");
        assert_eq!(places[2].unwrap().left.to_string(), "Done");
    }
}
