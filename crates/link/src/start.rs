//! When the device takes an offered image. The add-on decides what the device should have;
//! the device decides when, from facts only it knows.
//!
//! A standing offer waits until [`may_start`] says yes; then the device calls [`pull`](crate::pull),
//! whose first `Want` starts the transfer. Waiting is not a refusal and sends nothing.
//!
//! The firmware gathers [`Facts`] and asks again when one changes.
//! A new reason to wait is a new field here and a new test.

use battery::Battery;

/// What the firmware knows that bears on starting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Facts {
    /// The running app awaits confirmation. This holds back every image, language packs
    /// included, on purpose: a pack update restarts the device, which must not get in the way
    /// of confirming the app, and an app update would erase the slot a rollback needs.
    pub pending: bool,
    /// The battery is low and nothing is plugged in; see [`low_battery`].
    pub low_battery: bool,
}

/// Whether the device may start pulling the offer it holds. A pending app holds back both
/// kinds of image: an app, and a language pack whose update restarts the device. So does a low
/// battery that is not charging, which the add-on holds offers back for as well; the device
/// keeps its own guard in case a report is stale.
pub fn may_start(facts: Facts) -> bool {
    !facts.pending && !facts.low_battery
}

/// Whether the latest battery reading says updates should wait for charge. No reading, and a
/// part that could not be read, never wait.
pub fn low_battery(reading: Option<Battery>) -> bool {
    reading.is_some_and(|b| {
        battery::holds_updates(b.millivolts, b.status.map(|status| status.power_good))
    })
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
    fn no_reading_or_an_unread_part_is_not_low() {
        assert!(!low_battery(None));
        assert!(!low_battery(reading(None, Some(false))));
        assert!(!low_battery(reading(Some(3000), None)));
    }
}
