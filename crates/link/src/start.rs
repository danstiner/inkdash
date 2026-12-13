//! When the device takes an offered image. The add-on decides what the device should have;
//! the device decides when, from facts only it knows.
//!
//! A standing offer waits until [`may_start`] says yes; then the device calls [`pull`](crate::pull),
//! whose first `Want` starts the transfer. Waiting is not a refusal and sends nothing.
//!
//! The firmware gathers [`Facts`] and asks again when one changes.
//! A new reason to wait, such as a low battery, is a new field here and a new test.

/// What the firmware knows that bears on starting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Facts {
    /// The running app awaits confirmation. This holds back every image, language packs
    /// included, on purpose: a pack update restarts the device, which must not get in the way
    /// of confirming the app, and an app update would erase the slot a rollback needs.
    pub pending: bool,
}

/// Whether the device may start pulling the offer it holds. A pending app holds back both
/// kinds of image: an app, and a language pack whose update restarts the device.
pub fn may_start(facts: Facts) -> bool {
    !facts.pending
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pending_app_waits() {
        assert!(!may_start(Facts { pending: true }));
    }

    #[test]
    fn a_confirmed_app_starts() {
        assert!(may_start(Facts { pending: false }));
    }
}
