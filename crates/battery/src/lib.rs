//! The battery as the product sees it: how full it is and what its charger says, from whatever
//! the board can measure.

#![no_std]
#![forbid(unsafe_code)]
#[cfg(test)]
extern crate std;

/// The latest reading. What could not be read is `None`, never a guess.
///
/// A board with a voltage pin computes the percent through its cell's curve; a board with a
/// fuel gauge would give the percent directly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Battery {
    /// How full the battery is, in percent, computed from the voltage. The voltage reads high
    /// while the charger runs, so consumers decide from the charger first.
    pub percent: Option<u8>,
    pub charger: Option<Charger>,
}

impl Battery {
    /// Whether the input supply is good, which is to say, whether something is plugged in. A
    /// charger that charges has a supply, whatever its other flag says.
    pub fn plugged_in(&self) -> bool {
        self.charger.is_some_and(|c| c.power_good || c.charging)
    }

    /// Whether the charge is done with the supply still good.
    fn done(&self) -> bool {
        self.charger.is_some_and(|c| c.full && c.power_good)
    }
}

/// What the charger says about itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Charger {
    /// Whether it is pre-charging or fast charging.
    pub charging: bool,
    /// Whether the charge is done.
    pub full: bool,
    /// Whether the input supply is good. Something is plugged in when this or `charging` is set.
    pub power_good: bool,
}

/// The reading after a check of the charger alone: `last` with the charger `checked`, which is
/// none if the charger could not be read. The percent stays the one last read.
pub fn with_charger(last: Battery, checked: Option<Charger>) -> Battery {
    Battery {
        charger: checked,
        ..last
    }
}

/// What the battery mark draws: lit segments of four, and whether a bolt says it is plugged in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark {
    /// 0 to 4, one per 20 percent above the first 20.
    pub segments: u8,
    /// Something is plugged in: the supply is good or the charger is charging.
    pub plugged_in: bool,
}

impl Mark {
    /// The mark, or none, in one byte for a thread to hand on in an atomic: 0 is none, and
    /// otherwise 1 plus the segments, plus 5 when plugged in.
    pub fn pack(mark: Option<Mark>) -> u8 {
        mark.map_or(0, |m| {
            1 + m.segments.min(4) + if m.plugged_in { 5 } else { 0 }
        })
    }

    /// The mark `pack` made `byte` of.
    pub fn unpack(byte: u8) -> Option<Mark> {
        let n = byte.checked_sub(1).filter(|&n| n < 10)?;
        Some(Mark {
            segments: n % 5,
            plugged_in: n >= 5,
        })
    }
}

/// What decides the mark across readings, kept apart from the mark shown.
///
/// While plugged in the percent reads high, so the segments are the level the device last
/// trusted, held from before plugging in (none at boot: an empty outline), and four once the
/// charger says done; charging going on or off changes nothing. Unplugged, the level is the
/// percent's, and the held one steadies it: the segments change only when the level is past a
/// boundary by `HYSTERESIS_PERCENT`, in the direction of the change, so a reading near a boundary
/// does not flip the mark and refresh the panel at each reading. A charger that stays unreadable
/// hides the mark, since neither the plug nor a percent that may have been read while charging
/// can be trusted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MarkState {
    /// The last level trusted, in segments.
    held: Option<u8>,
    /// Whether the next unplugged percent maps directly, with no hysteresis: the held level is
    /// from before, and not the percent's own.
    fresh: bool,
    /// How many readings in a row could not read the charger.
    unread: u8,
    /// The mark last shown.
    shown: Option<Mark>,
}

/// How many readings in a row may fail to read the charger before the mark is hidden: the
/// charger is read every minute, so about five minutes.
pub const UNREAD_HOLD: u8 = 5;

impl MarkState {
    /// Whether the caller is to read the battery afresh before `next`: `reading` says unplugged,
    /// and its percent is from while plugged in, when the voltage reads high, or is missing. A
    /// read that fails is wanted again at the next check, so one failure does not hide the mark
    /// until the next full reading.
    pub fn wants_fresh_read(&self, reading: &Battery) -> bool {
        reading.charger.is_some()
            && !reading.plugged_in()
            && (self.fresh || reading.percent.is_none())
    }

    /// The mark to show for `reading`, and the state after it.
    ///
    /// A charger that cannot be read leaves the mark as shown for `UNREAD_HOLD` readings, so a
    /// glitch costs no refresh, and then hides it. The state is otherwise untouched.
    pub fn next(&mut self, reading: &Battery) -> Option<Mark> {
        if reading.charger.is_none() {
            self.unread = self.unread.saturating_add(1);
            if self.unread > UNREAD_HOLD {
                self.shown = None;
            }
            return self.shown;
        }
        self.unread = 0;
        self.shown = self.read(reading);
        self.shown
    }

    /// The mark for a `reading` whose charger was read.
    fn read(&mut self, reading: &Battery) -> Option<Mark> {
        if reading.plugged_in() {
            if reading.done() {
                self.held = Some(4);
            }
            self.fresh = true;
            return Some(Mark {
                segments: self.held.unwrap_or(0),
                plugged_in: true,
            });
        }
        let percent = reading.percent?;
        let level = match self.held {
            Some(held) if !self.fresh => steadied(held, percent),
            _ => segments(percent),
        };
        self.held = Some(level);
        self.fresh = false;
        Some(Mark {
            segments: level,
            plugged_in: false,
        })
    }
}

/// How far past a segment boundary the level must be, in percent, for the segments to change.
pub const HYSTERESIS_PERCENT: u8 = 3;

/// The segments after `shown` at `level` percent: up when the level is more than
/// `HYSTERESIS_PERCENT` over the boundary above, down when it is that far under the boundary below.
fn steadied(shown: u8, level: u8) -> u8 {
    let mut now = shown;
    while now < 4 && level > 20 * (now + 1) + HYSTERESIS_PERCENT {
        now += 1;
    }
    while now > 0 && level + HYSTERESIS_PERCENT <= 20 * now {
        now -= 1;
    }
    now
}

/// The segments lit at `percent`: 4 above 80, 3 above 60, 2 above 40, 1 above 20, and none at 20
/// and below.
pub fn segments(percent: u8) -> u8 {
    match percent {
        0..=20 => 0,
        21..=40 => 1,
        41..=60 => 2,
        61..=80 => 3,
        _ => 4,
    }
}

/// The level, in percent, at and below which an unplugged device shows the empty-battery screen.
pub const EMPTY_AT_PERCENT: u8 = 5;

/// The level, in percent, at and above which the empty-battery screen is left, plugged in or not.
/// The gap above `EMPTY_AT_PERCENT` keeps a reading that wobbles around the threshold from
/// flipping the screen.
pub const EMPTY_UNTIL_PERCENT: u8 = 10;

/// Whether the empty-battery screen shows, given whether it `was` showing and the latest
/// `reading`. It is never shown while plugged in, whatever the percent. Unplugged, it is entered at
/// `EMPTY_AT_PERCENT` or less and left at `EMPTY_UNTIL_PERCENT`. An unknown percent leaves it as it
/// was, and an unreadable charger never enters it, as it cannot say the device is unplugged.
pub fn empty(was: bool, reading: &Battery) -> bool {
    if reading.plugged_in() {
        return false;
    }
    match reading.percent {
        None => was,
        Some(level) if was => level < EMPTY_UNTIL_PERCENT,
        Some(level) => reading.charger.is_some() && level <= EMPTY_AT_PERCENT,
    }
}

/// The battery's voltage from readings of the ADC pin in millivolts: their mean times the
/// divider between the battery and the pin. `None` for no readings, or a voltage that does not
/// fit.
pub fn millivolts(pin_readings: &[u16], divider: u32) -> Option<u16> {
    let n = u32::try_from(pin_readings.len()).ok().filter(|&n| n > 0)?;
    let sum: u32 = pin_readings.iter().map(|&mv| u32::from(mv)).sum();
    // Rounded to the nearest millivolt of the pin.
    let mean = (sum + n / 2) / n;
    u16::try_from(mean * divider).ok()
}

/// The voltage and percent points of the E1003 cell's discharge, from the battery curve in
/// Seeed's ESPHome example for the reTerminal E10xx (a `calibrate_linear` filter on the battery
/// voltage). It is a resting curve: the voltage reads high while charging. A board with another
/// cell adds its own table.
const CURVE: [(u16, u8); 12] = [
    (3270, 0),
    (3300, 5),
    (3410, 10),
    (3490, 20),
    (3580, 30),
    (3680, 40),
    (3750, 50),
    (3800, 60),
    (3850, 70),
    (3910, 80),
    (3960, 90),
    (4150, 100),
];

/// How full the battery is, in percent, by straight lines between the points of Seeed's curve:
/// 0 at and below 3.27 V and 100 at and above 4.15 V.
pub fn percent(millivolts: u16) -> u8 {
    let [(low_mv, low), ..] = CURVE;
    let (high_mv, high) = CURVE[CURVE.len() - 1];
    if millivolts <= low_mv {
        return low;
    }
    if millivolts >= high_mv {
        return high;
    }
    for pair in CURVE.windows(2) {
        let [(from_mv, from), (to_mv, to)] = [pair[0], pair[1]];
        if millivolts <= to_mv {
            let run = u32::from(to_mv - from_mv);
            let along = u32::from(millivolts - from_mv);
            let rise = u32::from(to - from);
            // Rounded to the nearest percent.
            return from + ((along * rise + run / 2) / run) as u8;
        }
    }
    high
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_charger_check_keeps_the_percent_and_replaces_the_charger() {
        let charger = |power_good| Charger {
            charging: false,
            full: false,
            power_good,
        };
        let last = Battery {
            percent: Some(42),
            charger: Some(charger(false)),
        };
        let after = with_charger(last, Some(charger(true)));
        assert_eq!(after.percent, Some(42));
        assert_eq!(after.charger, Some(charger(true)));
        // A check that cannot read the charger leaves it unknown, not as it was.
        let blind = with_charger(last, None);
        assert_eq!(blind.percent, Some(42));
        assert_eq!(blind.charger, None);
    }

    #[test]
    fn it_doubles_the_pins_mean() {
        assert_eq!(millivolts(&[2000], 2), Some(4000));
        assert_eq!(millivolts(&[1990, 2010, 2000, 2000], 2), Some(4000));
    }

    #[test]
    fn it_rounds_the_mean_to_a_millivolt() {
        // 1999.5 rounds up to 2000, 1999.25 down to 1999.
        assert_eq!(millivolts(&[1999, 2000], 2), Some(4000));
        assert_eq!(millivolts(&[1999, 1999, 1999, 2000], 2), Some(3998));
    }

    #[test]
    fn it_has_no_voltage_without_readings_or_past_the_range() {
        assert_eq!(millivolts(&[], 2), None);
        assert_eq!(millivolts(&[u16::MAX], 2), None);
        assert_eq!(millivolts(&[32767], 2), Some(65534));
    }

    #[test]
    fn it_maps_the_curve_points_exactly() {
        for (mv, percent_at) in CURVE {
            assert_eq!(percent(mv), percent_at, "{mv} mV");
        }
    }

    #[test]
    fn it_clamps_beyond_the_ends() {
        assert_eq!(percent(0), 0);
        assert_eq!(percent(3000), 0);
        assert_eq!(percent(4150), 100);
        assert_eq!(percent(4400), 100);
        assert_eq!(percent(u16::MAX), 100);
    }

    #[test]
    fn it_runs_straight_lines_between_points() {
        // Half way from 3.27 V (0) to 3.30 V (5): 2.5, rounded up.
        assert_eq!(percent(3285), 3);
        // Half way from 3.41 V (10) to 3.49 V (20).
        assert_eq!(percent(3450), 15);
        // From 3.96 V (90) to 4.15 V (100), 92.5 falls at 4007.5 mV.
        assert_eq!(percent(4007), 92);
        assert_eq!(percent(4008), 93);
    }

    #[test]
    fn it_never_falls_as_the_voltage_rises() {
        let mut last = 0;
        for mv in 3000..=4300 {
            let p = percent(mv);
            assert!(p >= last, "{mv} mV");
            last = p;
        }
    }

    #[test]
    fn segments_step_at_every_fifth_of_the_charge() {
        let at = |p| segments(p);
        assert_eq!(
            [0, 20, 21, 40, 41, 60, 61, 80, 81, 100].map(at),
            [0, 0, 1, 1, 2, 2, 3, 3, 4, 4]
        );
    }

    #[test]
    fn a_mark_packs_into_a_byte_and_back() {
        assert_eq!(Mark::pack(None), 0);
        assert_eq!(Mark::unpack(0), None);
        for segments in 0..=4 {
            for plugged_in in [false, true] {
                let mark = Some(Mark {
                    segments,
                    plugged_in,
                });
                assert_eq!(Mark::unpack(Mark::pack(mark)), mark);
            }
        }
        // Every mark has its own byte.
        let bytes: std::vec::Vec<u8> = (0..=4)
            .flat_map(|segments| {
                [false, true].map(|plugged_in| {
                    Mark::pack(Some(Mark {
                        segments,
                        plugged_in,
                    }))
                })
            })
            .collect();
        assert_eq!(
            bytes
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len(),
            10
        );
        assert_eq!(Mark::unpack(11), None);
    }

    fn reading(percent: Option<u8>, charger: Option<Charger>) -> Battery {
        Battery { percent, charger }
    }

    /// The charger with the input supply good, in the state its flags give.
    const fn supplied(charging: bool, full: bool) -> Option<Charger> {
        Some(Charger {
            charging,
            full,
            power_good: true,
        })
    }

    const FAST: Option<Charger> = supplied(true, false);
    const DONE: Option<Charger> = supplied(false, true);
    const IDLE: Option<Charger> = supplied(false, false);
    const OFF: Option<Charger> = Some(Charger {
        charging: false,
        full: false,
        power_good: false,
    });
    /// Charging with the supply flag clear: still plugged in.
    const ODD: Option<Charger> = Some(Charger {
        charging: true,
        full: false,
        power_good: false,
    });

    fn level(segments: u8) -> Option<Mark> {
        Some(Mark {
            segments,
            plugged_in: false,
        })
    }

    fn bolt(segments: u8) -> Option<Mark> {
        Some(Mark {
            segments,
            plugged_in: true,
        })
    }

    /// Feeds `steps`, each a percent and a charger, through a state from `start`, and returns
    /// the marks shown.
    fn run_from(
        mut state: MarkState,
        steps: &[(Option<u8>, Option<Charger>)],
    ) -> std::vec::Vec<Option<Mark>> {
        steps
            .iter()
            .map(|&(percent, charger)| state.next(&reading(percent, charger)))
            .collect()
    }

    fn run(steps: &[(Option<u8>, Option<Charger>)]) -> std::vec::Vec<Option<Mark>> {
        run_from(MarkState::default(), steps)
    }

    /// The state after resting unplugged at `percent`.
    fn resting(percent: u8) -> MarkState {
        let mut state = MarkState::default();
        state.next(&reading(Some(percent), OFF));
        state
    }

    #[test]
    fn plugging_in_keeps_the_resting_level_through_charging() {
        assert_eq!(
            run(&[
                (Some(45), OFF),
                (Some(45), OFF),
                (Some(60), FAST),
                (Some(85), FAST),
                (Some(97), FAST),
                (Some(97), IDLE),
                (Some(97), ODD),
            ]),
            [
                level(2),
                level(2),
                bolt(2),
                bolt(2),
                bolt(2),
                bolt(2),
                bolt(2)
            ]
        );
    }

    #[test]
    fn one_unreadable_charger_changes_nothing() {
        assert_eq!(
            run(&[
                (Some(45), OFF),
                (Some(60), FAST),
                (Some(85), None),
                (Some(85), FAST),
                (Some(90), IDLE),
            ]),
            [level(2), bolt(2), bolt(2), bolt(2), bolt(2)]
        );
        // Unplugged, held at 2 near a boundary: a glitch at 63 percent changes nothing.
        assert_eq!(
            run(&[(Some(50), OFF), (Some(63), OFF), (Some(63), None)]),
            [level(2); 3]
        );
        // Charging with bolt(2) and one unknown read at 85 percent.
        assert_eq!(
            run(&[(Some(50), OFF), (Some(70), FAST), (Some(85), None)]),
            [level(2), bolt(2), bolt(2)]
        );
    }

    #[test]
    fn a_long_outage_while_plugged_in_hides_the_mark_after_the_hold() {
        let mut state = resting(50);
        state.next(&reading(Some(70), FAST));
        for i in 0..100u8 {
            let percent = 90 - u8::try_from(u32::from(i) * 9 / 10).unwrap();
            let shown = state.next(&reading(Some(percent), None));
            let expected = if i < UNREAD_HOLD { bolt(2) } else { None };
            assert_eq!(shown, expected, "read {i}");
        }
        // The charger comes back: the held level is as it was.
        assert_eq!(state.next(&reading(Some(5), FAST)), bolt(2));
    }

    #[test]
    fn a_long_outage_unplugged_hides_the_mark_and_the_held_level_steadies_after() {
        let mut state = resting(66);
        assert_eq!(state.next(&reading(Some(62), OFF)), level(3));
        for i in 0..100u8 {
            let percent = if i % 2 == 0 { 57 } else { 58 };
            let shown = state.next(&reading(Some(percent), None));
            let expected = if i < UNREAD_HOLD { level(3) } else { None };
            assert_eq!(shown, expected, "read {i}");
        }
        // Back, at 58 percent: steadied against the held 3, not mapped directly to 2.
        assert_eq!(state.next(&reading(Some(58), OFF)), level(3));
        assert_eq!(state.next(&reading(Some(57), OFF)), level(2));
    }

    #[test]
    fn the_fresh_read_is_wanted_once_at_the_unplugging() {
        let mut state = resting(50);
        assert!(!state.wants_fresh_read(&reading(Some(50), OFF)));
        state.next(&reading(Some(70), FAST));
        assert!(!state.wants_fresh_read(&reading(Some(90), FAST)));
        assert!(!state.wants_fresh_read(&reading(Some(90), None)));
        let unplugged = reading(Some(90), OFF);
        assert!(state.wants_fresh_read(&unplugged));
        state.next(&unplugged);
        assert!(!state.wants_fresh_read(&unplugged));
    }

    #[test]
    fn a_fresh_read_is_wanted_until_a_voltage_reads() {
        // The read at the unplugging failed: the checks after it carry no percent, and ask again.
        let mut state = resting(50);
        state.next(&reading(Some(90), FAST));
        let failed = reading(None, OFF);
        for _ in 0..3 {
            assert!(state.wants_fresh_read(&failed));
            assert_eq!(state.next(&failed), None);
        }
        assert_eq!(state.next(&reading(Some(50), OFF)), level(2));
        assert!(!state.wants_fresh_read(&reading(Some(50), OFF)));

        // So does a failed read at boot, or an hourly one.
        for mut state in [MarkState::default(), resting(50)] {
            state.next(&failed);
            assert!(state.wants_fresh_read(&failed));
        }
    }

    #[test]
    fn a_failed_voltage_read_at_unplugging_leaves_the_next_to_map_directly() {
        assert_eq!(
            run(&[
                (Some(50), OFF),
                (Some(70), FAST),
                (None, OFF),
                (Some(62), OFF),
                (Some(58), OFF),
            ]),
            [level(2), bolt(2), None, level(3), level(3)]
        );
    }

    #[test]
    fn done_is_four_segments_with_the_bolt_and_a_top_up_changes_nothing() {
        assert_eq!(
            run_from(
                resting(50),
                &[
                    (Some(90), FAST),
                    (Some(100), DONE),
                    (Some(98), FAST),
                    (Some(100), DONE),
                    (Some(99), IDLE),
                    (None, FAST),
                ]
            ),
            [bolt(2), bolt(4), bolt(4), bolt(4), bolt(4), bolt(4)]
        );
    }

    #[test]
    fn a_failed_voltage_read_while_plugged_in_changes_nothing() {
        let mut held = resting(70);
        held.next(&reading(Some(90), FAST));
        assert_eq!(
            run_from(held, &[(None, FAST), (Some(95), FAST), (None, IDLE)]),
            [bolt(3); 3]
        );
    }

    #[test]
    fn unplugging_maps_straight_from_the_voltage() {
        // From a held 4 at the charger, the resting 66 percent is three segments, not a step.
        assert_eq!(
            run(&[(Some(40), OFF), (Some(100), DONE), (Some(66), OFF)]),
            [level(1), bolt(4), level(3)]
        );
        // And from there it holds with the margins.
        assert_eq!(
            run_from(
                resting(66),
                &[(Some(62), OFF), (Some(58), OFF), (Some(57), OFF)]
            ),
            [level(3), level(3), level(2)]
        );
    }

    #[test]
    fn a_hidden_mark_stays_hidden_while_the_charger_is_unreadable() {
        let mut state = MarkState::default();
        state.next(&reading(Some(45), FAST));
        assert_eq!(
            run_from(state, &[(None, OFF), (Some(60), None), (Some(30), None)]),
            [None, None, None]
        );
    }

    #[test]
    fn charging_alone_counts_as_plugged_in() {
        assert!(reading(Some(70), ODD).plugged_in());
        assert!(reading(Some(70), FAST).plugged_in());
        assert!(reading(None, IDLE).plugged_in());
        assert!(!reading(Some(70), OFF).plugged_in());
        assert!(!reading(Some(70), None).plugged_in());
        assert_eq!(
            run(&[(Some(45), OFF), (Some(90), ODD)]),
            [level(2), bolt(2)]
        );
    }

    #[test]
    fn plugged_in_at_boot_is_the_outline_with_the_bolt_until_done() {
        assert_eq!(
            run(&[(Some(70), FAST), (Some(95), FAST), (Some(100), DONE)]),
            [bolt(0), bolt(0), bolt(4)]
        );
        // Plugged in and idle at boot is the same outline.
        assert_eq!(run(&[(Some(70), IDLE)]), [bolt(0)]);
    }

    #[test]
    fn done_at_boot_is_four_segments_with_the_bolt_even_without_a_percent() {
        assert_eq!(run(&[(Some(70), DONE)]), [bolt(4)]);
        assert_eq!(run(&[(None, DONE)]), [bolt(4)]);
        assert_eq!(run(&[(None, FAST)]), [bolt(0)]);
        assert_eq!(run_from(resting(30), &[(Some(70), DONE)]), [bolt(4)]);
    }

    #[test]
    fn the_mark_is_hidden_when_unplugged_and_the_percent_is_unknown() {
        assert_eq!(run(&[(None, OFF), (None, None)]), [None, None]);
        // The held level survives the hidden mark: resuming within the margin holds it.
        assert_eq!(
            run_from(resting(66), &[(None, OFF), (Some(58), OFF)]),
            [None, level(3)]
        );
    }

    #[test]
    fn the_first_mark_takes_the_level_from_the_percent() {
        assert_eq!(run(&[(Some(70), OFF)]), [level(3)]);
        assert_eq!(run(&[(Some(5), OFF)]), [level(0)]);
        assert_eq!(run(&[(Some(100), OFF)]), [level(4)]);
    }

    #[test]
    fn the_mark_changes_only_when_the_plug_done_or_the_level_does() {
        // While plugged in no wandering percent changes the mark, and a flicker of the charger
        // between charging and idle does not either.
        let mut state = resting(50);
        let mut last = level(2);
        let mut changes = 0;
        for (percent, charger) in [
            (60, FAST),
            (85, FAST),
            (97, IDLE),
            (92, FAST),
            (99, IDLE),
            (96, FAST),
        ] {
            let next = state.next(&reading(Some(percent), charger));
            changes += usize::from(next != last);
            last = next;
        }
        // One change: the plug.
        assert_eq!(changes, 1);
        assert_eq!(last, bolt(2));
        // Done is the next; the flicker after it is none.
        for (percent, charger, changes) in [(100, DONE, 1), (97, FAST, 0), (100, DONE, 0)] {
            let next = state.next(&reading(Some(percent), charger));
            assert_eq!(usize::from(next != last), changes);
            last = next;
        }
    }

    #[test]
    fn a_wobble_across_a_boundary_never_changes_the_mark() {
        for (low, high, seg) in [(19, 21, 0), (39, 41, 1), (59, 61, 2), (79, 81, 3)] {
            for start in [seg, seg + 1] {
                let mut state = resting(start * 20 + 10);
                for p in [low, high, low, high, low, high] {
                    let shown = state.next(&reading(Some(p), OFF));
                    assert_eq!(shown, level(start), "{p} percent from {start}");
                }
            }
        }
    }

    #[test]
    fn a_clear_move_changes_the_mark_in_both_directions() {
        let at = |from: u8, to: u8| *run_from(resting(from), &[(Some(to), OFF)]).last().unwrap();
        // Up from 60 percent's two segments: 63 holds, 64 lights the third.
        assert_eq!(at(50, 63), level(2));
        assert_eq!(at(50, 64), level(3));
        // Down from three: 58 holds, 57 drops to two.
        assert_eq!(at(70, 58), level(3));
        assert_eq!(at(70, 57), level(2));
        // The ends, and a jump over several boundaries.
        assert_eq!(at(90, 10), level(0));
        assert_eq!(at(10, 100), level(4));
        assert_eq!(at(10, 23), level(0));
        assert_eq!(at(10, 24), level(1));
    }

    #[test]
    fn the_hysteresis_is_three_percent() {
        assert_eq!(HYSTERESIS_PERCENT, 3);
    }

    fn unplugged(p: u8) -> Battery {
        Battery {
            percent: Some(p),
            charger: Some(Charger {
                charging: false,
                full: false,
                power_good: false,
            }),
        }
    }

    fn plugged(p: u8) -> Battery {
        let mut battery = unplugged(p);
        battery.charger = battery.charger.map(|c| Charger {
            power_good: true,
            ..c
        });
        battery
    }

    #[test]
    fn the_empty_screen_is_entered_at_five_percent_unplugged() {
        assert!(empty(false, &unplugged(5)));
        assert!(empty(false, &unplugged(0)));
        assert!(!empty(false, &unplugged(6)));
    }

    #[test]
    fn the_empty_screen_is_never_entered_plugged_in() {
        assert!(!empty(false, &plugged(3)));
    }

    #[test]
    fn the_empty_screen_is_left_when_plugged_in_or_at_ten_percent() {
        assert!(!empty(true, &plugged(3)));
        assert!(empty(true, &unplugged(9)));
        assert!(empty(true, &unplugged(6)));
        assert!(!empty(true, &unplugged(10)));
        assert!(!empty(true, &unplugged(50)));
    }

    #[test]
    fn plugging_in_ends_the_empty_screen_whatever_the_last_voltage_read() {
        // The voltage could not be read, and the charger is all there is to go by.
        let unread = Battery {
            percent: None,
            ..plugged(3)
        };
        assert!(!empty(true, &unread));
        // A charger that charges has a supply, whatever its other flag says: the mark's rule.
        let charging = reading(
            Some(3),
            supplied(true, false).map(|c| Charger {
                power_good: false,
                ..c
            }),
        );
        assert!(!empty(true, &charging));
        assert!(!empty(false, &charging));
    }

    #[test]
    fn the_empty_screen_ignores_an_unknown_battery() {
        let unknown = Battery {
            percent: None,
            charger: unplugged(3).charger,
        };
        assert!(!empty(false, &unknown));
        // A lost reading does not end it either: the next one says.
        assert!(empty(true, &unknown));
    }

    #[test]
    fn the_empty_screen_is_not_entered_when_the_charger_cannot_be_read() {
        let blind = Battery {
            charger: None,
            ..unplugged(3)
        };
        assert!(!empty(false, &blind));
        assert!(empty(true, &blind));
    }

    #[test]
    fn the_empty_thresholds_are_five_and_ten_percent() {
        assert_eq!((EMPTY_AT_PERCENT, EMPTY_UNTIL_PERCENT), (5, 10));
    }

    #[test]
    fn plugging_in_is_seen_at_the_next_check_with_no_new_percent() {
        let last = unplugged(3);
        assert!(empty(false, &last));
        // Still unplugged at the minute's check: still empty.
        let same = with_charger(last, last.charger);
        assert!(empty(true, &same));
        // Power comes good: the check alone ends it, the voltage as it was.
        let charger = plugged(3).charger;
        let after = with_charger(last, charger);
        assert_eq!(after.percent, last.percent);
        assert!(!empty(true, &after));
        // A check that cannot read the charger does not end it.
        assert!(empty(true, &with_charger(last, None)));
    }
}
