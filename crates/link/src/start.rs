//! When the device takes an offered image. The add-on decides what the device should have;
//! the device decides when, from facts only it knows.
//!
//! A standing offer waits until [`may_start`] says yes; then the device calls [`pull`](crate::pull),
//! whose first `Want` starts the transfer. Waiting is not a refusal and sends nothing.
//!
//! The firmware gathers [`Facts`] and asks again when one changes (live session, plan PR 15).
//! A new reason to wait, such as a low battery, is a new field here and a new test.

/// What the firmware knows that bears on starting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Facts {
    /// The running app awaits confirmation.
    pub pending: bool,
}

/// Whether the device may start pulling the offer it holds.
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
