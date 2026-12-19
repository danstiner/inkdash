//! When the device takes an offered image. The add-on decides what the device should have;
//! the device decides when, from facts only it knows.
//!
//! A standing offer waits until [`may_start`] says yes; then the device calls [`pull`](crate::pull),
//! whose first `Want` starts the transfer. Waiting is not a refusal and sends nothing.
//!
//! The firmware gathers [`Facts`] and asks again when one changes.
//! A new reason to wait is a new field here and a new test.

use battery::Battery;

use crate::report::battery_report;

/// What the firmware knows that bears on starting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Facts {
    /// The running app awaits confirmation. This holds back every image, language packs
    /// included, on purpose: a pack update restarts the device, which must not get in the way
    /// of confirming the app, and an app update would erase the slot a rollback needs.
    pub pending: bool,
    /// The battery is discharging and low; see [`HoldWatch`].
    pub low_battery: bool,
}

/// Whether the device may start pulling the offer it holds. A pending app holds back both
/// kinds of image: an app, and a language pack whose update restarts the device. So does a low
/// battery that is not charging (see [`HoldWatch`]), which the add-on holds offers back for as
/// well; the device keeps its own guard in case a report is stale.
pub fn may_start(facts: Facts) -> bool {
    !facts.pending && !facts.low_battery
}

/// Holds updates back for a low battery, with hysteresis, and says when the hold flips, which is
/// when the device reports again.
///
/// A battery that is discharging holds when it falls under [`battery::UPDATE_MIN_PERCENT`] and
/// lets go at [`battery::UPDATE_RESUME_PERCENT`] or more, so a reading that sags under load does
/// not flip the hold. A battery that is charging, or that cannot be told, never holds. Before the
/// first reading nothing is held.
///
/// The add-on keeps no memory of this: it holds offers for a report that says discharging under
/// the lower mark, and the device reports on each flip. A device held between the marks has told
/// the add-on so by its last report, and its own guard waits for the upper one.
#[derive(Clone, Copy, Debug, Default)]
pub struct HoldWatch {
    held: bool,
}

impl HoldWatch {
    /// Takes a reading and says whether the hold flipped, either way.
    pub fn flipped(&mut self, reading: Option<Battery>) -> bool {
        let held = match battery_report(reading) {
            Some(protocol::Battery::Discharging { percent }) => {
                if self.held {
                    percent < battery::UPDATE_RESUME_PERCENT
                } else {
                    battery::too_low_to_update(percent)
                }
            }
            Some(protocol::Battery::Charging) | None => false,
        };
        std::mem::replace(&mut self.held, held) != held
    }

    /// Whether updates are held back now; this is [`Facts::low_battery`].
    pub fn held(&self) -> bool {
        self.held
    }
}

#[cfg(test)]
mod tests {
    use battery::{Charge, Status};

    use super::*;

    const GO: Facts = Facts {
        pending: false,
        low_battery: false,
    };

    #[test]
    fn a_pending_app_waits() {
        assert!(!may_start(Facts {
            pending: true,
            ..GO
        }));
    }

    #[test]
    fn a_confirmed_app_starts() {
        assert!(may_start(GO));
    }

    #[test]
    fn a_low_battery_waits() {
        assert!(!may_start(Facts {
            low_battery: true,
            ..GO
        }));
    }

    fn reading(millivolts: Option<u16>, power_good: Option<bool>) -> Option<Battery> {
        Some(Battery {
            millivolts,
            status: power_good.map(|power_good| Status {
                charge: Charge::NotCharging,
                power_good,
            }),
        })
    }

    /// A reading of `percent`, unplugged or plugged.
    fn at(percent: u8, plugged: bool) -> Option<Battery> {
        let millivolts = (3000..=4200)
            .find(|&mv| battery::percent(mv) == percent)
            .unwrap();
        reading(Some(millivolts), Some(plugged))
    }

    #[test]
    fn the_hold_starts_under_the_low_mark_and_ends_at_the_resume_mark() {
        let mut watch = HoldWatch::default();
        // Wobbling across the low mark from above never holds.
        for _ in 0..3 {
            assert!(!watch.flipped(at(31, false)));
            assert!(!watch.flipped(at(30, false)));
        }
        assert!(!watch.held());
        // 29 holds, once.
        assert!(watch.flipped(at(29, false)));
        assert!(watch.held());
        // Wobbling across 29 and 31, and sitting at 34, stays held.
        for percent in [31, 29, 31, 30, 34, 29, 34] {
            assert!(!watch.flipped(at(percent, false)), "{percent} %");
            assert!(watch.held());
        }
        // 35 lets go, and 31 then does not hold again.
        assert!(watch.flipped(at(35, false)));
        assert!(!watch.held());
        assert!(!watch.flipped(at(31, false)));
        assert!(!watch.held());
    }

    #[test]
    fn charging_ends_the_hold() {
        let mut watch = HoldWatch::default();
        assert!(watch.flipped(at(10, false)));
        assert!(watch.flipped(at(10, true)));
        assert!(!watch.held());
        assert!(!watch.flipped(at(10, true)));
    }

    #[test]
    fn a_part_that_cannot_be_read_ends_the_hold() {
        let mut watch = HoldWatch::default();
        assert!(watch.flipped(at(10, false)));
        assert!(watch.flipped(reading(None, Some(false))));
        assert!(!watch.flipped(None));
        assert!(!watch.flipped(reading(Some(3000), None)));
        assert!(!watch.held());
    }

    #[test]
    fn a_first_reading_that_is_low_flips() {
        let mut watch = HoldWatch::default();
        assert!(watch.flipped(reading(Some(3000), Some(false))));
        assert!(watch.held());
    }
}
