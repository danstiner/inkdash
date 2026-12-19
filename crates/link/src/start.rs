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
    /// The latest battery reading has a charger that says input power is good; see
    /// [`plugged_in`]. An unknown charger is not plugged in.
    pub plugged_in: bool,
}

/// Whether the device may start pulling the offer it holds. A pending app holds back both
/// kinds of image: an app, and a language pack whose update restarts the device. So does a device
/// that is not plugged in: an update restarts it and writes flash for a while, so it starts only
/// when the latest reading has a charger that says input power is good. A charger that has not
/// been read, or cannot be, waits too. Once a pull has started it runs to the end, even if
/// unplugged.
pub fn may_start(facts: Facts) -> bool {
    !facts.pending && facts.plugged_in
}

/// Watches whether the device is plugged in and says when that flips, which is when the device
/// asks [`may_start`] again and reports again.
///
/// Plugged in means the reading's charger says input power is good, whatever the charge state: a
/// full battery on USB is plugged in. Before the first reading, with no charger reading, or with
/// a charger that could not be read, the device is not plugged in.
#[derive(Clone, Copy, Debug, Default)]
pub struct PlugWatch {
    plugged_in: bool,
}

impl PlugWatch {
    /// Takes a reading and says whether plugged in flipped, either way.
    pub fn flipped(&mut self, reading: Option<Battery>) -> bool {
        let plugged_in = plugged_in(reading);
        std::mem::replace(&mut self.plugged_in, plugged_in) != plugged_in
    }

    /// Whether the device was plugged in at the last reading.
    pub fn plugged_in(&self) -> bool {
        self.plugged_in
    }
}

/// Whether `reading` says the device is plugged in: its charger says input power is good. False
/// before the first reading, and for a charger that could not be read.
pub fn plugged_in(reading: Option<Battery>) -> bool {
    reading
        .and_then(|r| r.charger)
        .is_some_and(|c| c.power_good)
}

#[cfg(test)]
mod tests {
    use battery::Charger;

    use super::*;

    const GO: Facts = Facts {
        pending: false,
        plugged_in: true,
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
    fn facts(watch: &mut PlugWatch, reading: Option<Battery>) -> Facts {
        watch.flipped(reading);
        Facts {
            pending: false,
            plugged_in: watch.plugged_in(),
        }
    }

    #[test]
    fn a_charger_with_power_good_starts_whatever_its_state() {
        for (charging, full) in [(true, false), (false, true), (false, false)] {
            let mut watch = PlugWatch::default();
            let facts = facts(&mut watch, reading(charger(charging, full, true)));
            assert!(may_start(facts), "charging {charging}, full {full}");
        }
    }

    #[test]
    fn a_charger_without_power_good_waits() {
        let mut watch = PlugWatch::default();
        assert!(!may_start(facts(
            &mut watch,
            reading(charger(false, false, false))
        )));
    }

    #[test]
    fn an_unknown_charger_waits() {
        // No reading yet, a reading with no charger, and a charger that went unreadable.
        let mut watch = PlugWatch::default();
        assert!(!may_start(facts(&mut watch, None)));
        assert!(!may_start(facts(&mut watch, reading(None))));
        facts(&mut watch, reading(charger(false, true, true)));
        assert!(watch.plugged_in());
        assert!(!may_start(facts(&mut watch, reading(None))));
    }

    #[test]
    fn a_flip_is_said_once_and_a_flip_to_plugged_in_starts() {
        let mut watch = PlugWatch::default();
        let unplugged = reading(charger(false, false, false));
        let plugged = reading(charger(true, false, true));
        // Not plugged in before the first reading, so an unplugged first reading is no flip.
        assert!(!watch.flipped(unplugged));
        assert!(!watch.flipped(unplugged));
        assert!(!may_start(Facts {
            pending: false,
            plugged_in: watch.plugged_in(),
        }));
        // Plugging in flips once; the device asks again and starts.
        assert!(watch.flipped(plugged));
        assert!(!watch.flipped(plugged));
        assert!(may_start(Facts {
            pending: false,
            plugged_in: watch.plugged_in(),
        }));
        // Unplugging, and a charger that cannot be read, flip back.
        assert!(watch.flipped(unplugged));
        assert!(watch.flipped(plugged));
        assert!(watch.flipped(reading(None)));
        assert!(!watch.plugged_in());
    }
}
