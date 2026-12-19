//! The battery as the product sees it: how full it is and what its charger says, from whatever
//! the board can measure.

#![no_std]
#![forbid(unsafe_code)]
#[cfg(test)]
extern crate std;

use core::time::Duration;

/// The latest reading. What could not be read is `None`, never a guess.
///
/// A board with a voltage pin computes the percent through its cell's curve; a board with a
/// fuel gauge would give the percent directly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Battery {
    /// How full the battery is, in percent.
    pub percent: Option<u8>,
    pub charger: Option<Charger>,
}

impl Battery {
    /// The charger's say on the mark, when it has one: pre-charge or fast charge is an outline
    /// and a bolt with no segments, and charge done with the supply still good is four segments
    /// and no bolt. Otherwise the mark is the percent's level.
    fn charger_mark(&self) -> Option<Mark> {
        match self.charger? {
            Charger { charging: true, .. } => Some(Mark {
                segments: 0,
                charging: true,
            }),
            Charger {
                full: true,
                power_good: true,
                ..
            } => Some(Mark {
                segments: 4,
                charging: false,
            }),
            _ => None,
        }
    }

    /// Whether the charger decides the mark, so the percent, which reads high while it runs, does
    /// not.
    pub fn charger_decides(&self) -> bool {
        self.percent.is_some() && self.charger_mark().is_some()
    }
}

/// What the charger says about itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Charger {
    /// Whether it is pre-charging or fast charging.
    pub charging: bool,
    /// Whether the charge is done.
    pub full: bool,
    /// Whether the input supply is good, which is to say, whether something is plugged in.
    pub power_good: bool,
}

/// What the battery mark draws: lit segments of four, and whether a bolt says it is charging.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark {
    /// 0 to 4, one per 20 percent above the first 20.
    pub segments: u8,
    /// The charger is pre-charging or fast charging. Done and not charging show no bolt.
    pub charging: bool,
}

impl Mark {
    /// The mark to show for `reading`, or none when the percent is unknown.
    ///
    /// The charger decides while it charges or is done (see `charger_mark`). Otherwise the level
    /// is the percent's, and `shown`, the mark last shown from the percent, holds it steady: the
    /// segments change only when the level is past a boundary by `HYSTERESIS_PERCENT`, in the
    /// direction of the change, so a reading near a boundary does not flip the mark and
    /// refresh the panel at each reading. With no `shown`, which is at the start and on the first
    /// mark after the charger decided, the level maps directly.
    pub fn next(shown: Option<Mark>, reading: &Battery) -> Option<Mark> {
        let level = reading.percent?;
        if let Some(fixed) = reading.charger_mark() {
            return Some(fixed);
        }
        let segments = match shown {
            Some(shown) => held(shown.segments.min(4), level),
            None => segments(level),
        };
        Some(Mark {
            segments,
            charging: false,
        })
    }

    /// The mark, or none, in one byte for a thread to hand on in an atomic: 0 is none, and
    /// otherwise 1 plus the segments, plus 5 when charging.
    pub fn pack(mark: Option<Mark>) -> u8 {
        mark.map_or(0, |m| {
            1 + m.segments.min(4) + if m.charging { 5 } else { 0 }
        })
    }

    /// The mark `pack` made `byte` of.
    pub fn unpack(byte: u8) -> Option<Mark> {
        let n = byte.checked_sub(1).filter(|&n| n < 10)?;
        Some(Mark {
            segments: n % 5,
            charging: n >= 5,
        })
    }
}

/// How far past a segment boundary the level must be, in percent, for the segments to change.
pub const HYSTERESIS_PERCENT: u8 = 3;

/// The segments after `shown` at `level` percent: up when the level is more than
/// `HYSTERESIS_PERCENT` over the boundary above, down when it is that far under the boundary below.
fn held(shown: u8, level: u8) -> u8 {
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
/// `reading`. It is entered at `EMPTY_AT_PERCENT` or less with input power known to be not good,
/// and left when input power is good or the level reaches `EMPTY_UNTIL_PERCENT`. An unknown
/// percent never enters it and leaves it unchanged; an unreadable charger never enters it, as it
/// cannot say the device is unplugged.
pub fn empty(was: bool, reading: &Battery) -> bool {
    let Some(level) = reading.percent else {
        return was;
    };
    let plugged = reading.charger.map(|c| c.power_good);
    if was {
        plugged != Some(true) && level < EMPTY_UNTIL_PERCENT
    } else {
        plugged == Some(false) && level <= EMPTY_AT_PERCENT
    }
}

/// How often the charger's status alone is read while the empty-battery screen shows, so that
/// plugging in clears it within about this long. The voltage is not read then: leaving on power
/// being good needs none.
pub const EMPTY_CHECK_EVERY: Duration = Duration::from_secs(60);

/// How long until the next reading: `EMPTY_CHECK_EVERY` while the empty-battery screen shows
/// (`empty`), and `every`, the normal interval, otherwise.
pub fn next_reading_in(empty: bool, every: Duration) -> Duration {
    if empty { EMPTY_CHECK_EVERY } else { every }
}

/// The reading after a check of the charger alone: `last` with the charger `checked`, which is
/// none if the charger could not be read. The percent stays the one last read.
pub fn with_charger(last: Battery, checked: Option<Charger>) -> Battery {
    Battery {
        charger: checked,
        ..last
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
            for charging in [false, true] {
                let mark = Some(Mark { segments, charging });
                assert_eq!(Mark::unpack(Mark::pack(mark)), mark);
            }
        }
        // Every mark has its own byte.
        let bytes: std::vec::Vec<u8> = (0..=4)
            .flat_map(|segments| {
                [false, true].map(|charging| Mark::pack(Some(Mark { segments, charging })))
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

    fn mark(shown: Option<Mark>, percent: Option<u8>, charger: Option<Charger>) -> Option<Mark> {
        Mark::next(shown, &reading(percent, charger))
    }

    fn level(segments: u8) -> Option<Mark> {
        Some(Mark {
            segments,
            charging: false,
        })
    }

    #[test]
    fn the_mark_is_hidden_when_the_percent_is_unknown() {
        assert_eq!(mark(None, None, FAST), None);
        assert_eq!(mark(level(2), None, None), None);
    }

    #[test]
    fn the_first_mark_takes_the_level_from_the_percent() {
        assert_eq!(mark(None, Some(70), None), level(3));
        assert_eq!(mark(None, Some(5), None), level(0));
        assert_eq!(mark(None, Some(100), None), level(4));
    }

    #[test]
    fn charging_is_a_bolt_with_no_segments() {
        let bolt = Some(Mark {
            segments: 0,
            charging: true,
        });
        for shown in [None, level(3), bolt] {
            assert_eq!(mark(shown, Some(97), FAST), bolt);
        }
    }

    #[test]
    fn done_and_plugged_in_is_four_segments_and_no_bolt() {
        assert_eq!(mark(None, Some(70), DONE), level(4));
        assert_eq!(mark(level(1), Some(70), DONE), level(4));
    }

    #[test]
    fn not_charging_shows_the_level() {
        assert_eq!(mark(None, Some(70), IDLE), level(3));
        // Done with nothing plugged in is a level too.
        let unplugged = Battery {
            percent: Some(70),
            charger: Some(Charger {
                charging: false,
                full: true,
                power_good: false,
            }),
        };
        assert_eq!(Mark::next(None, &unplugged), level(3));
        assert!(!unplugged.charger_decides());
        assert!(reading(Some(70), FAST).charger_decides());
    }

    #[test]
    fn a_wobble_across_a_boundary_never_changes_the_mark() {
        for (low, high, seg) in [(19, 21, 0), (39, 41, 1), (59, 61, 2), (79, 81, 3)] {
            for start in [seg, seg + 1] {
                let mut shown = level(start);
                for p in [low, high, low, high, low, high] {
                    shown = mark(shown, Some(p), None);
                    assert_eq!(shown, level(start), "{p} percent from {start}");
                }
            }
        }
    }

    #[test]
    fn a_clear_move_changes_the_mark_in_both_directions() {
        // Up from 60 percent's two segments: 63 holds, 64 lights the third.
        assert_eq!(mark(level(2), Some(63), None), level(2));
        assert_eq!(mark(level(2), Some(64), None), level(3));
        // Down from three: 58 holds, 57 drops to two.
        assert_eq!(mark(level(3), Some(58), None), level(3));
        assert_eq!(mark(level(3), Some(57), None), level(2));
        // The ends, and a jump over several boundaries.
        assert_eq!(mark(level(4), Some(10), None), level(0));
        assert_eq!(mark(level(0), Some(100), None), level(4));
        assert_eq!(mark(level(0), Some(23), None), level(0));
        assert_eq!(mark(level(0), Some(24), None), level(1));
    }

    #[test]
    fn the_percent_settling_after_unplugging_only_steps_down_past_the_margins() {
        // On the charger, then off: the first mark maps directly, from a high reading.
        let on = mark(level(2), Some(70), FAST);
        assert_eq!(on.map(|m| m.charging), Some(true));
        let off = mark(None, Some(66), None);
        assert_eq!(off, level(3));
        // Settling to 62 and then 58 stays; 57 steps down.
        assert_eq!(mark(off, Some(62), None), level(3));
        assert_eq!(mark(off, Some(58), None), level(3));
        assert_eq!(mark(off, Some(57), None), level(2));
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
    fn while_the_empty_screen_shows_the_charger_is_checked_every_minute() {
        let hour = Duration::from_secs(3600);
        assert_eq!(next_reading_in(true, hour), Duration::from_secs(60));
        assert_eq!(next_reading_in(false, hour), hour);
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
