//! The battery as the product sees it: how full it is and what its charger says, from whatever
//! the board can measure.

#![no_std]
#![forbid(unsafe_code)]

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

/// The charge, in percent, below which updates wait while nothing is plugged in. An update
/// restarts the device and writes flash for a while, which a battery near empty may not see
/// through.
pub const UPDATE_MIN_PERCENT: u8 = 30;

/// The charge, in percent, at which a device that is holding updates back for a low battery
/// takes them again while still unplugged. It sits above [`UPDATE_MIN_PERCENT`] so that a reading
/// that sags under load does not flip the hold.
pub const UPDATE_RESUME_PERCENT: u8 = 35;

/// Whether a battery that is discharging at `percent` is too low for an update.
pub fn too_low_to_update(percent: u8) -> bool {
    percent < UPDATE_MIN_PERCENT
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
    fn under_the_mark_is_too_low_to_update() {
        // 3570 mV is 29 %, and 3580 mV is 30 %.
        assert!(too_low_to_update(percent(3570)));
        assert!(!too_low_to_update(percent(3580)));
        assert!(too_low_to_update(0));
        assert!(!too_low_to_update(UPDATE_MIN_PERCENT));
        assert!(!too_low_to_update(100));
    }
}
