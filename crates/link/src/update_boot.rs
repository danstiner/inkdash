//! The update boot: a restart that takes a locale pack and nothing else.
//!
//! A normal boot that is offered a pack it can take sets a flag in RTC memory and restarts
//! (see [`Handoff`](crate::Handoff)). The boot that finds the flag reads and clears it at once,
//! so a crash on the way leads to a normal boot. It maps no `locale`, makes no dashboard, shows
//! only the update icon, connects, reports that it draws with the built-in font because it is
//! updating, and takes the add-on's offer. It ends with a restart: when the pack is written,
//! when a transfer fails, or when no offer comes in [`GIVE_UP`].
//!
//! RTC memory is not zeroed at power-on, so a flag counts only after a [`Reset::Warm`]; a
//! stale one after a power cycle would cost one boot that gives up after a minute.

use std::time::Duration;

pub use crate::guard::Reset;

/// What the flag word holds while the next boot is to be an update boot.
pub const FLAG: u32 = 0x7570_6B6C;

/// How long an update boot waits for the add-on to offer before it restarts into a normal boot.
pub const GIVE_UP: Duration = Duration::from_secs(60);

/// Whether this boot is an update boot, given the flag word as it was found.
pub fn requested(flag: u32, reset: Reset) -> bool {
    reset == Reset::Warm && flag == FLAG
}

/// How many update boots in a row may end with no offer before a normal boot stops handing off.
/// The add-on counts a try only when an offer reaches an update boot, so a device whose update
/// boots never hear an offer would otherwise restart for ever.
pub const BARREN_MAX: u8 = 3;

/// What the high bits of the barren-run word hold while it is a count.
const BARREN_MAGIC: u32 = 0x00BA_77E0;

/// The run's word for `count`.
pub fn barren_word(count: u8) -> u32 {
    BARREN_MAGIC << 8 | u32::from(count)
}

/// The update boots in a row that ended with no offer, from the word as it was found. A cold
/// start, which leaves RTC memory as it was or garbled, begins again at 0, and so does a word
/// that is not a count.
pub fn barren(word: u32, reset: Reset) -> u8 {
    if reset == Reset::Cold || word >> 8 != BARREN_MAGIC {
        0
    } else {
        (word & 0xff) as u8
    }
}

/// Whether the normal boot refuses to hand off: the run of barren update boots is as long as it
/// may be. The offer is refused as `Unsupported`, which the add-on skips for the connection
/// without holding it against the pack.
pub fn barred(count: u8) -> bool {
    count >= BARREN_MAX
}

/// What an update boot has seen so far.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seen {
    /// Time since the boot began.
    pub waited: Duration,
    /// A pull is in progress.
    pub pulling: bool,
    /// The last pull has ended: with the pack written, or not.
    pub ended: Option<bool>,
}

/// Why the update boot restarts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The pack is written; the restart loads it.
    Written,
    /// The transfer was refused or failed: the partition holds what it held, or nothing valid.
    Failed,
    /// No offer within [`GIVE_UP`].
    NoOffer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Wait,
    Restart(Why),
}

/// What an update boot does next. A pull that is under way is left to its own timeouts: a chunk
/// not heard in 30 s ends it, and then `ended` says so.
pub fn decide(seen: Seen) -> Decision {
    match seen {
        Seen {
            ended: Some(true), ..
        } => Decision::Restart(Why::Written),
        Seen {
            ended: Some(false), ..
        } => Decision::Restart(Why::Failed),
        Seen { pulling: true, .. } => Decision::Wait,
        Seen { waited, .. } if waited >= GIVE_UP => Decision::Restart(Why::NoOffer),
        Seen { .. } => Decision::Wait,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_warm_restart_with_the_flag_is_an_update_boot() {
        assert!(requested(FLAG, Reset::Warm));
        assert!(!requested(FLAG, Reset::Cold));
        assert!(!requested(0, Reset::Warm));
        assert!(!requested(FLAG ^ 1, Reset::Warm));
    }

    #[test]
    fn a_run_of_boots_with_no_offer_bars_the_handoff_until_a_cold_start() {
        use Reset::{Cold, Warm};
        for n in 0..BARREN_MAX {
            assert!(!barred(barren(barren_word(n), Warm)), "{n}");
        }
        assert!(barred(barren(barren_word(BARREN_MAX), Warm)));
        assert!(barred(barren(barren_word(200), Warm)));
        // A cold start, or a word that is no count, begins again.
        assert_eq!(barren(barren_word(BARREN_MAX), Cold), 0);
        assert_eq!(barren(0, Warm), 0);
        assert_eq!(barren(0xDEAD_BEEF, Warm), 0);
    }

    #[test]
    fn the_update_boot_as_a_table() {
        let seen = |secs: u64, pulling: bool, ended: Option<bool>| Seen {
            waited: Duration::from_secs(secs),
            pulling,
            ended,
        };
        use Decision::{Restart, Wait};
        let cases = [
            ("just started", seen(0, false, None), Wait),
            ("59 s and no offer", seen(59, false, None), Wait),
            (
                "60 s and no offer",
                seen(60, false, None),
                Restart(Why::NoOffer),
            ),
            ("a pull begun in time goes on", seen(61, true, None), Wait),
            (
                "a long pull is the pull's own to end",
                seen(600, true, None),
                Wait,
            ),
            (
                "written",
                seen(20, false, Some(true)),
                Restart(Why::Written),
            ),
            ("failed", seen(20, false, Some(false)), Restart(Why::Failed)),
            (
                "written, late",
                seen(90, false, Some(true)),
                Restart(Why::Written),
            ),
            (
                "failed, early",
                seen(1, false, Some(false)),
                Restart(Why::Failed),
            ),
        ];
        for (name, seen, want) in cases {
            assert_eq!(decide(seen), want, "{name}");
        }
    }
}
