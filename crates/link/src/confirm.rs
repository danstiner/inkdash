//! What the firmware does about the add-on: keep a freshly updated app, wait, or reboot.
//!
//! One rule, whether or not an update is pending. A device with the settings to reach the add-on
//! that has failed to reach it for an hour reboots. Each reboot in a row doubles the wait, up to
//! a day, and a contact resets it. A reboot of a pending app makes the bootloader go back to the
//! previous one; `Rollback` is the same reboot with the slot marked invalid first, and it starts
//! the backoff over for the app it returns to.
//!
//! A device that has been out of reach for long enough says so (`offline`): after 30 minutes of
//! failed attempts, or from the start of a boot that follows a reboot without contact.
//!
//! The clock counts failed attempts, not silence: a device that reaches the add-on rarely
//! and keeps its radio off in between is not failing.

use std::time::Duration;

/// How long failed attempts must last before the first reboot.
pub const FIRST_WAIT: Duration = Duration::from_secs(60 * 60);
/// The longest wait between reboots.
pub const MAX_WAIT: Duration = Duration::from_secs(24 * 60 * 60);
/// How long failed attempts must last before the device says it is offline.
pub const OFFLINE_AFTER: Duration = Duration::from_secs(30 * 60);
const _: () = assert!(OFFLINE_AFTER.as_secs() < FIRST_WAIT.as_secs());

/// What the firmware has seen since it started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seen {
    /// The running slot awaits confirmation.
    pub pending: bool,
    /// The device has the settings to reach the add-on.
    pub networked: bool,
    /// The first frame is drawn.
    pub first_frame: bool,
    /// The add-on has made contact since boot: its first state or any frame.
    pub contact: bool,
    /// When, counted from boot, attempts to reach the add-on began failing; `None` while the
    /// last attempt succeeded or none has been made.
    pub failing_since: Option<Duration>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    /// Not yet.
    Wait,
    /// Keep this app: it has proved itself.
    Confirm,
    /// Reset; the bootloader starts the same app, or the previous one if this is pending.
    Reboot,
    /// Mark this pending app invalid and reset, so the bootloader starts the previous one.
    Rollback,
}

/// How long failed attempts last before the reboot after `step` reboots in a row without
/// contact: `first`, doubling, up to `max`.
pub fn wait(step: u32, first: Duration, max: Duration) -> Duration {
    first
        .checked_mul(1u32.checked_shl(step).unwrap_or(u32::MAX))
        .map_or(max, |w| w.min(max))
}

/// `now` is counted from boot, like `failing_since`.
pub fn decide(seen: Seen, now: Duration, step: u32, first: Duration, max: Duration) -> Decision {
    let proved = if seen.networked {
        seen.first_frame && seen.contact
    } else {
        seen.first_frame
    };
    if seen.pending && proved {
        return Decision::Confirm;
    }
    // A device that cannot reach the add-on has nothing to fail at.
    let Some(since) = seen.failing_since.filter(|_| seen.networked) else {
        return Decision::Wait;
    };
    if now.saturating_sub(since) < wait(step, first, max) {
        Decision::Wait
    } else if seen.pending {
        Decision::Rollback
    } else {
        Decision::Reboot
    }
}

/// Whether to show that the add-on is out of reach: attempts have failed for `after`, or the
/// device has rebooted `step` times in a row without contact, which is out of contact for at
/// least an hour. Contact ends both. A device without settings has no add-on to miss.
/// `now` is counted from boot, like `failing_since`.
pub fn offline(seen: Seen, now: Duration, step: u32, after: Duration) -> bool {
    seen.networked
        && (step >= 1
            || seen
                .failing_since
                .is_some_and(|since| now.saturating_sub(since) >= after))
}

#[cfg(test)]
mod tests {
    use super::*;

    const H: Duration = Duration::from_secs(3600);
    const OK: Seen = Seen {
        pending: false,
        networked: true,
        first_frame: true,
        contact: true,
        failing_since: None,
    };
    const FAILING: Seen = Seen {
        failing_since: Some(Duration::ZERO),
        contact: false,
        ..OK
    };
    const PENDING: Seen = Seen {
        pending: true,
        contact: false,
        failing_since: None,
        ..OK
    };

    fn at(seen: Seen, now: Duration, step: u32) -> Decision {
        decide(seen, now, step, FIRST_WAIT, MAX_WAIT)
    }

    #[test]
    fn the_first_hour_waits() {
        assert_eq!(at(FAILING, H - Duration::from_millis(1), 0), Decision::Wait);
        assert_eq!(at(FAILING, H, 0), Decision::Reboot);
    }

    #[test]
    fn each_reboot_in_a_row_doubles_the_wait() {
        assert_eq!(wait(0, FIRST_WAIT, MAX_WAIT), H);
        assert_eq!(wait(1, FIRST_WAIT, MAX_WAIT), 2 * H);
        assert_eq!(wait(2, FIRST_WAIT, MAX_WAIT), 4 * H);
        assert_eq!(
            at(FAILING, 2 * H - Duration::from_secs(1), 1),
            Decision::Wait
        );
        assert_eq!(at(FAILING, 2 * H, 1), Decision::Reboot);
        assert_eq!(at(FAILING, 4 * H, 2), Decision::Reboot);
    }

    #[test]
    fn the_wait_stops_at_a_day() {
        assert_eq!(wait(5, FIRST_WAIT, MAX_WAIT), MAX_WAIT);
        assert_eq!(wait(1000, FIRST_WAIT, MAX_WAIT), MAX_WAIT);
        assert_eq!(wait(u32::MAX, FIRST_WAIT, MAX_WAIT), MAX_WAIT);
        assert_eq!(
            at(FAILING, 24 * H - Duration::from_secs(1), 9),
            Decision::Wait
        );
        assert_eq!(at(FAILING, 24 * H, 9), Decision::Reboot);
    }

    #[test]
    fn contact_ends_the_failing_and_the_backoff_starts_over() {
        // Contact clears `failing_since`; the firmware also zeroes the step.
        assert_eq!(at(OK, 100 * H, 0), Decision::Wait);
        let later = Seen {
            failing_since: Some(50 * H),
            ..FAILING
        };
        assert_eq!(
            at(later, 50 * H + H - Duration::from_secs(1), 0),
            Decision::Wait
        );
        assert_eq!(at(later, 51 * H, 0), Decision::Reboot);
    }

    #[test]
    fn without_settings_it_never_reboots() {
        let bare = Seen {
            networked: false,
            ..FAILING
        };
        assert_eq!(at(bare, 1000 * H, 0), Decision::Wait);
        let bare_pending = Seen {
            pending: true,
            first_frame: false,
            ..bare
        };
        assert_eq!(at(bare_pending, 1000 * H, 0), Decision::Wait);
    }

    #[test]
    fn long_silence_without_failed_attempts_waits() {
        let quiet = Seen {
            contact: true,
            failing_since: None,
            ..OK
        };
        assert_eq!(at(quiet, 1000 * H, 0), Decision::Wait);
        assert_eq!(at(FAILING, 1000 * H, 0), Decision::Reboot);
    }

    #[test]
    fn a_pending_update_confirms_on_contact() {
        assert_eq!(at(PENDING, Duration::from_secs(10), 0), Decision::Wait);
        let framed = Seen {
            first_frame: false,
            contact: true,
            ..PENDING
        };
        assert_eq!(at(framed, Duration::from_secs(10), 0), Decision::Wait);
        let proved = Seen {
            contact: true,
            ..PENDING
        };
        assert_eq!(at(proved, Duration::from_secs(10), 0), Decision::Confirm);
        // Proof beats an overdue reboot.
        let both = Seen {
            failing_since: Some(Duration::ZERO),
            ..proved
        };
        assert_eq!(at(both, 100 * H, 0), Decision::Confirm);
    }

    #[test]
    fn without_settings_the_first_frame_confirms() {
        let bare = Seen {
            networked: false,
            first_frame: false,
            ..PENDING
        };
        assert_eq!(at(bare, Duration::from_secs(10), 0), Decision::Wait);
        let framed = Seen {
            first_frame: true,
            ..bare
        };
        assert_eq!(at(framed, Duration::from_secs(10), 0), Decision::Confirm);
    }

    #[test]
    fn a_pending_app_that_fails_for_an_hour_rolls_back() {
        let seen = Seen {
            failing_since: Some(Duration::ZERO),
            ..PENDING
        };
        assert_eq!(at(seen, H - Duration::from_secs(1), 0), Decision::Wait);
        assert_eq!(at(seen, H, 0), Decision::Rollback);
    }

    #[test]
    fn offline_comes_after_half_an_hour_of_failing() {
        let m = Duration::from_secs(60);
        let off = |now, step| offline(FAILING, now, step, OFFLINE_AFTER);
        assert!(!off(30 * m - Duration::from_millis(1), 0));
        assert!(off(30 * m, 0));
        assert!(off(H, 0));
        // Not before the attempts started failing.
        let later = Seen {
            failing_since: Some(10 * H),
            ..FAILING
        };
        assert!(!offline(later, 10 * H + 29 * m, 0, OFFLINE_AFTER));
        assert!(offline(later, 10 * H + 30 * m, 0, OFFLINE_AFTER));
    }

    #[test]
    fn contact_ends_offline() {
        // Contact clears the failing and the step.
        assert!(!offline(OK, 100 * H, 0, OFFLINE_AFTER));
        let quiet = Seen {
            contact: true,
            failing_since: None,
            ..OK
        };
        assert!(!offline(quiet, 1000 * H, 0, OFFLINE_AFTER));
    }

    #[test]
    fn a_boot_after_a_reboot_without_contact_is_offline_at_once() {
        for step in [1, 2, 200] {
            assert!(offline(OK, Duration::ZERO, step, OFFLINE_AFTER));
            assert!(offline(PENDING, Duration::ZERO, step, OFFLINE_AFTER));
        }
        assert!(!offline(OK, Duration::ZERO, 0, OFFLINE_AFTER));
    }

    #[test]
    fn without_settings_it_is_never_offline() {
        let bare = Seen {
            networked: false,
            ..FAILING
        };
        assert!(!offline(bare, 1000 * H, 0, OFFLINE_AFTER));
        assert!(!offline(bare, Duration::ZERO, 3, OFFLINE_AFTER));
    }
}
