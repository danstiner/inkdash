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
    /// The battery is discharging and low; see [`low_battery`].
    pub low_battery: bool,
}

/// Whether the device may start pulling the offer it holds. A pending app holds back both
/// kinds of image: an app, and a language pack whose update restarts the device. So does a low
/// battery that is not charging, which the add-on holds offers back for as well; the device
/// keeps its own guard in case a report is stale.
pub fn may_start(facts: Facts) -> bool {
    !facts.pending && !facts.low_battery
}

/// Whether the latest battery reading says updates should wait for charge: the battery is
/// discharging under [`battery::UPDATE_MIN_PERCENT`]. A battery that is charging, or that
/// cannot be told, never waits.
pub fn low_battery(reading: Option<Battery>) -> bool {
    matches!(
        battery_report(reading),
        Some(protocol::Battery::Discharging { percent }) if battery::too_low_to_update(percent)
    )
}

/// Watches the battery readings for the moment the hold starts or ends, which is when the
/// device reports again: the add-on holds offers by the last report, so it must hear the flip.
/// Before the first reading nothing is held.
#[derive(Clone, Copy, Debug, Default)]
pub struct HoldWatch {
    held: bool,
}

impl HoldWatch {
    /// Takes a reading and says whether [`low_battery`] flipped, either way.
    pub fn flipped(&mut self, reading: Option<Battery>) -> bool {
        let held = low_battery(reading);
        std::mem::replace(&mut self.held, held) != held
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

    #[test]
    fn a_reading_is_low_when_under_the_mark_and_unplugged() {
        assert!(low_battery(reading(Some(3570), Some(false))));
        assert!(!low_battery(reading(Some(3570), Some(true))));
        assert!(!low_battery(reading(Some(3580), Some(false))));
    }

    #[test]
    fn a_report_is_due_only_when_the_hold_flips() {
        let mut watch = HoldWatch::default();
        let low = reading(Some(3570), Some(false));
        let plugged = reading(Some(3570), Some(true));
        // Not held before and after the first reading: no flip.
        assert!(!watch.flipped(plugged));
        assert!(!watch.flipped(reading(Some(3900), Some(false))));
        // Held from here: one flip, then none while it stays.
        assert!(watch.flipped(low));
        assert!(!watch.flipped(low));
        assert!(!watch.flipped(reading(Some(3500), Some(false))));
        // A part that cannot be read ends the hold.
        assert!(watch.flipped(reading(None, Some(false))));
        assert!(!watch.flipped(None));
        assert!(watch.flipped(low));
        // Plugged in: the other flip.
        assert!(watch.flipped(plugged));
        assert!(!watch.flipped(plugged));
    }

    #[test]
    fn a_first_reading_that_is_low_flips() {
        let mut watch = HoldWatch::default();
        assert!(watch.flipped(reading(Some(3000), Some(false))));
    }

    #[test]
    fn no_reading_or_an_unread_part_is_not_low() {
        assert!(!low_battery(None));
        assert!(!low_battery(reading(None, Some(false))));
        assert!(!low_battery(reading(Some(3000), None)));
    }
}
