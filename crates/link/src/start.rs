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
    /// The latest battery reading says the device is plugged in: input power is good or the
    /// charger is charging; see [`plugged_in`]. An unknown charger is not plugged in. A boot
    /// that reads no battery and needs none says true: the update boot, a bench check-in.
    pub plugged_in: bool,
    /// The UI says the device is in use: a restart now would lose something of the person's.
    /// The firmware says so while a page is open, whose state is the device's alone, a recipe's
    /// crossed-off rows say; a page closes itself once idle for three hours, so that waits no
    /// longer.
    pub in_use: bool,
}

/// Whether the device may start pulling the offer it holds. A pending app holds back both
/// kinds of image: an app, and a language pack whose update restarts the device. So does a device
/// that is not plugged in: an update restarts it and writes flash for a while, so it starts only
/// when the latest reading says it is plugged in. A charger that has not been read, or cannot
/// be, waits too. And so does a device in use. Once a pull has started it runs to the end, even
/// if unplugged.
pub fn may_start(facts: Facts) -> bool {
    !facts.pending && facts.plugged_in && !facts.in_use
}

/// Watches whether the device is plugged in and says when that changes, which is when the device
/// reports again. The link needs no telling to ask [`may_start`] again: it asks on every pass
/// over the offer it holds, with the latest reading.
///
/// Plugged in is the battery's own rule (`Battery::plugged_in`), the one the battery mark uses:
/// input power is good or the charger is charging, whatever the charge state. Before the first
/// reading, with no charger reading, or with a charger that could not be read, it is not.
#[derive(Clone, Copy, Debug, Default)]
pub struct PlugWatcher {
    plugged_in: bool,
}

impl PlugWatcher {
    /// Takes a reading and says whether plugged in changed, either way.
    pub fn changed(&mut self, reading: Option<Battery>) -> bool {
        let plugged_in = plugged_in(reading);
        std::mem::replace(&mut self.plugged_in, plugged_in) != plugged_in
    }

    /// Whether the device was plugged in at the last reading.
    pub fn plugged_in(&self) -> bool {
        self.plugged_in
    }
}

pub fn plugged_in(reading: Option<Battery>) -> bool {
    reading.is_some_and(|r| r.plugged_in())
}

#[cfg(test)]
mod tests {
    use battery::Charger;

    use super::*;

    const GO: Facts = Facts {
        pending: false,
        plugged_in: true,
        in_use: false,
    };

    #[test]
    fn a_pending_app_waits() {
        assert!(!may_start(Facts {
            pending: true,
            ..GO
        }));
    }

    #[test]
    fn a_confirmed_app_plugged_in_starts() {
        assert!(may_start(GO));
    }

    #[test]
    fn an_unplugged_device_waits() {
        assert!(!may_start(Facts {
            plugged_in: false,
            ..GO
        }));
    }

    #[test]
    fn a_device_in_use_waits() {
        assert!(!may_start(Facts { in_use: true, ..GO }));
    }

    fn reading(charger: Option<Charger>) -> Option<Battery> {
        Some(Battery {
            percent: Some(50),
            charger,
        })
    }

    fn charger(charging: bool, full: bool, power_good: bool) -> Option<Charger> {
        Some(Charger {
            charging,
            full,
            power_good,
        })
    }

    /// The facts a device with `reading` gives, with the app confirmed.
    fn facts(watch: &mut PlugWatcher, reading: Option<Battery>) -> Facts {
        watch.changed(reading);
        Facts {
            plugged_in: watch.plugged_in(),
            ..GO
        }
    }

    #[test]
    fn a_charger_with_power_good_starts_whatever_its_state() {
        for (charging, full) in [(true, false), (false, true), (false, false)] {
            let mut watch = PlugWatcher::default();
            let facts = facts(&mut watch, reading(charger(charging, full, true)));
            assert!(may_start(facts), "charging {charging}, full {full}");
        }
    }

    #[test]
    fn a_charger_that_charges_without_power_good_starts() {
        let mut watch = PlugWatcher::default();
        assert!(may_start(facts(
            &mut watch,
            reading(charger(true, false, false))
        )));
    }

    #[test]
    fn a_charger_without_power_good_waits() {
        let mut watch = PlugWatcher::default();
        assert!(!may_start(facts(
            &mut watch,
            reading(charger(false, false, false))
        )));
    }

    #[test]
    fn an_unknown_charger_waits() {
        // No reading yet, a reading with no charger, and a charger that went unreadable.
        let mut watch = PlugWatcher::default();
        assert!(!may_start(facts(&mut watch, None)));
        assert!(!may_start(facts(&mut watch, reading(None))));
        facts(&mut watch, reading(charger(false, true, true)));
        assert!(watch.plugged_in());
        assert!(!may_start(facts(&mut watch, reading(None))));
    }

    #[test]
    fn a_change_is_said_once_and_a_change_to_plugged_in_starts() {
        let mut watch = PlugWatcher::default();
        let unplugged = reading(charger(false, false, false));
        let plugged = reading(charger(true, false, true));
        // Not plugged in before the first reading, so an unplugged first reading is no change.
        assert!(!watch.changed(unplugged));
        assert!(!watch.changed(unplugged));
        assert!(!may_start(Facts {
            plugged_in: watch.plugged_in(),
            ..GO
        }));
        // Plugging in changes it once; the device asks again and starts.
        assert!(watch.changed(plugged));
        assert!(!watch.changed(plugged));
        assert!(may_start(Facts {
            plugged_in: watch.plugged_in(),
            ..GO
        }));
        // Unplugging, and a charger that cannot be read, change it back.
        assert!(watch.changed(unplugged));
        assert!(watch.changed(plugged));
        assert!(watch.changed(reading(None)));
        assert!(!watch.plugged_in());
    }
}
