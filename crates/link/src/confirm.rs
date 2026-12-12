//! Whether a freshly updated app is kept, waited for or given up on.
//!
//! The bootloader replaces an unconfirmed app at the next reset, so the firmware confirms only
//! once the update has proved it can still be updated: the add-on's first state has arrived.

use std::time::Duration;

/// What the firmware has seen since it started.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    /// The first frame is drawn.
    pub first_frame: bool,
    /// The first state came from the add-on over the link.
    pub add_on_state: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    /// Not yet, and not too late.
    Wait,
    /// Keep this app: nothing is pending, or it has proved itself.
    Confirm,
    /// Mark this app invalid and reset, so the bootloader starts the previous one.
    Rollback,
}

/// `pending`: the running slot awaits confirmation. `networked`: the device has the settings to
/// reach the add-on; one without them cannot be updated over the network, so the first frame
/// is proof enough. `since_boot` is counted from the reset, and `window` bounds the wait.
pub fn decide(
    pending: bool,
    networked: bool,
    seen: Seen,
    since_boot: Duration,
    window: Duration,
) -> Decision {
    let proved = if networked {
        seen.first_frame && seen.add_on_state
    } else {
        seen.first_frame
    };
    if !pending || proved {
        Decision::Confirm
    } else if since_boot >= window {
        Decision::Rollback
    } else {
        Decision::Wait
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: Duration = Duration::from_secs(300);
    const SOON: Duration = Duration::from_secs(10);
    const NONE: Seen = Seen {
        first_frame: false,
        add_on_state: false,
    };
    const FRAME: Seen = Seen {
        first_frame: true,
        add_on_state: false,
    };
    const BOTH: Seen = Seen {
        first_frame: true,
        add_on_state: true,
    };

    #[test]
    fn nothing_pending_is_kept() {
        assert_eq!(
            decide(false, true, NONE, WINDOW * 2, WINDOW),
            Decision::Confirm
        );
    }

    #[test]
    fn without_settings_the_first_frame_confirms() {
        assert_eq!(decide(true, false, NONE, SOON, WINDOW), Decision::Wait);
        assert_eq!(decide(true, false, FRAME, SOON, WINDOW), Decision::Confirm);
    }

    #[test]
    fn with_settings_the_add_on_must_answer() {
        assert_eq!(decide(true, true, FRAME, SOON, WINDOW), Decision::Wait);
        assert_eq!(decide(true, true, BOTH, SOON, WINDOW), Decision::Confirm);
    }

    #[test]
    fn the_window_ends_the_wait() {
        assert_eq!(
            decide(true, true, FRAME, WINDOW - Duration::from_millis(1), WINDOW),
            Decision::Wait
        );
        assert_eq!(
            decide(true, true, FRAME, WINDOW, WINDOW),
            Decision::Rollback
        );
        assert_eq!(
            decide(true, false, NONE, WINDOW, WINDOW),
            Decision::Rollback
        );
    }

    #[test]
    fn a_state_before_the_first_frame_still_waits_for_the_frame() {
        let early = Seen {
            first_frame: false,
            add_on_state: true,
        };
        assert_eq!(decide(true, true, early, SOON, WINDOW), Decision::Wait);
    }

    #[test]
    fn proof_at_the_deadline_beats_the_deadline() {
        assert_eq!(
            decide(true, true, BOTH, WINDOW * 2, WINDOW),
            Decision::Confirm
        );
    }
}
