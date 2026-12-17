//! The bench's boots: a check-in boot with the radio, and a run boot without it.
//!
//! The bench cannot run its cases with Wi-Fi up, so a bench build checks in first and then
//! restarts into a boot that starts no radio. Two flags in RTC memory tell the boots apart, as
//! the flag of the [update boot](crate::update_boot) does. A flag counts only after a
//! [`Reset::Warm`]; a power cycle clears both, so the device checks in and runs again.
//!
//! - The check-in boot is the default. It starts Wi-Fi and the link and sends the report; contact
//!   confirms a pending app. An offer is pulled and the device restarts into it. It restarts
//!   into a run when [`CONFIRMED_WAIT`] passes after the report with a confirmed app and no
//!   offer, at once with no settings, or when [`SILENT_WAIT`] passes after the boot with settings,
//!   no contact and an app that is not pending. A pending app with no contact never runs: it
//!   waits for the watcher's rollback.
//! - The run boot reads and clears the run flag at once, starts no radio and runs the cases. It
//!   sets the done flag and restarts when they end, or when [`RUN_LIMIT`] passes first.
//! - The check-in boot with the done flag set stays up instead of running again: the link drains
//!   the store so the results reach the add-on, and the next offer is taken. The done flag is
//!   cleared when the results are acknowledged or when an offer is taken, see [`done_clears`].

use std::time::Duration;

pub use crate::guard::Reset;

/// What the run word holds while the next boot is to be a run boot.
pub const RUN_FLAG: u32 = 0x6265_6E63;

/// What the done word holds while the results of a run are still to be sent.
pub const DONE_FLAG: u32 = 0x646F_6E65;

/// How long after its report a check-in boot with a confirmed app waits for an offer before it
/// restarts into a run.
pub const CONFIRMED_WAIT: Duration = Duration::from_secs(10);

/// How long after the boot a check-in boot with settings, no contact and an app that is not
/// pending waits before it restarts into a run.
pub const SILENT_WAIT: Duration = Duration::from_secs(30);

/// How long a run boot may take before it restarts so that the results so far are sent.
pub const RUN_LIMIT: Duration = Duration::from_secs(20 * 60);

/// Which boot this is, from the two words as they were found. The run flag wins if both are set.
pub fn boot(run: u32, done: u32, reset: Reset) -> Boot {
    match (reset, run, done) {
        (Reset::Warm, RUN_FLAG, _) => Boot::Run,
        (Reset::Warm, _, DONE_FLAG) => Boot::CheckInDone,
        _ => Boot::CheckIn,
    }
}

/// The kinds of boot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Boot {
    /// Wi-Fi, the link and the report; ends in a run, an update or a wait.
    CheckIn,
    /// No radio; the cases run.
    Run,
    /// A check-in boot that stays up to send the results of a run and take the next offer.
    CheckInDone,
}

/// Whether the done flag is cleared: the results are acknowledged, or an offer is taken, which
/// replaces the build that produced them. Only a [`Boot::CheckInDone`] has the flag to clear.
pub fn done_clears(boot: Boot, acknowledged: bool, offer_taken: bool) -> bool {
    boot == Boot::CheckInDone && (acknowledged || offer_taken)
}

/// What a check-in boot has seen so far.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CheckIn {
    /// The boot is a [`Boot::CheckIn`] or a [`Boot::CheckInDone`].
    pub boot: Boot,
    /// The device has Wi-Fi and add-on settings.
    pub provisioned: bool,
    /// The running app is still on trial: contact has not confirmed it.
    pub pending: bool,
    /// Time since the boot began.
    pub since_boot: Duration,
    /// Time since the report was sent, once contact is made.
    pub since_report: Option<Duration>,
    /// An offer is being pulled.
    pub pulling: bool,
    /// The offer has been pulled and written.
    pub pulled: bool,
}

/// Why the device restarts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The next boot is a run boot: the run flag is set first.
    Run,
    /// The offer is written; the restart loads it.
    Offer,
    /// The cases ended: the done flag is set first.
    Done,
    /// The run reached [`RUN_LIMIT`]: the done flag is set first.
    TimedOut,
}

/// What a boot does next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Wait,
    Restart(Why),
}

/// What a check-in boot does next. A pull that is under way is left to its own timeouts, and a
/// boot that has the done flag never restarts into a run.
pub fn check_in(seen: CheckIn) -> Decision {
    let CheckIn {
        boot,
        provisioned,
        pending,
        since_boot,
        since_report,
        pulling,
        pulled,
    } = seen;
    if pulled {
        return Decision::Restart(Why::Offer);
    }
    if pulling || boot != Boot::CheckIn {
        return Decision::Wait;
    }
    let run = match since_report {
        _ if !provisioned => true,
        Some(waited) => !pending && waited >= CONFIRMED_WAIT,
        None => !pending && since_boot >= SILENT_WAIT,
    };
    if run {
        Decision::Restart(Why::Run)
    } else {
        Decision::Wait
    }
}

/// What a run boot has seen so far.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run {
    /// Time since the boot began.
    pub since_boot: Duration,
    /// The cases have ended.
    pub ended: bool,
}

/// What a run boot does next.
pub fn run(seen: Run) -> Decision {
    match seen {
        Run { ended: true, .. } => Decision::Restart(Why::Done),
        Run { since_boot, .. } if since_boot >= RUN_LIMIT => Decision::Restart(Why::TimedOut),
        Run { .. } => Decision::Wait,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Boot::{CheckIn as Plain, CheckInDone as Done, Run as Running};
    use Decision::{Restart, Wait};
    use Reset::{Cold, Warm};

    fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    #[test]
    fn the_boot_is_told_by_the_flags_after_a_warm_restart() {
        let cases = [
            ("no flags", 0, 0, Warm, Plain),
            ("run flag", RUN_FLAG, 0, Warm, Running),
            ("done flag", 0, DONE_FLAG, Warm, Done),
            ("both: the run wins", RUN_FLAG, DONE_FLAG, Warm, Running),
            ("run flag, power cycle", RUN_FLAG, 0, Cold, Plain),
            ("done flag, power cycle", 0, DONE_FLAG, Cold, Plain),
            ("both, power cycle", RUN_FLAG, DONE_FLAG, Cold, Plain),
            ("garbage", RUN_FLAG ^ 1, DONE_FLAG ^ 1, Warm, Plain),
        ];
        for (name, run, done, reset, want) in cases {
            assert_eq!(boot(run, done, reset), want, "{name}");
        }
    }

    #[test]
    fn the_done_flag_clears_on_an_acknowledgement_or_an_offer_taken() {
        let cases = [
            ("nothing yet", Done, false, false, false),
            ("acknowledged", Done, true, false, true),
            ("offer taken", Done, false, true, true),
            ("both", Done, true, true, true),
            ("a plain check-in has no flag", Plain, true, true, false),
            ("a run has no flag to clear", Running, true, true, false),
        ];
        for (name, boot, ack, taken, want) in cases {
            assert_eq!(done_clears(boot, ack, taken), want, "{name}");
        }
    }

    #[test]
    fn a_check_in_as_a_table() {
        // (name, boot, provisioned, pending, since boot, since report, pulling, pulled, want)
        #[allow(clippy::type_complexity)]
        let cases: [(
            &str,
            Boot,
            bool,
            bool,
            u64,
            Option<u64>,
            bool,
            bool,
            Decision,
        ); 24] = [
            (
                "just booted",
                Plain,
                true,
                false,
                0,
                None,
                false,
                false,
                Wait,
            ),
            (
                "no contact, 29 s",
                Plain,
                true,
                false,
                29,
                None,
                false,
                false,
                Wait,
            ),
            (
                "no contact, 30 s",
                Plain,
                true,
                false,
                30,
                None,
                false,
                false,
                Restart(Why::Run),
            ),
            (
                "no contact, long",
                Plain,
                true,
                false,
                600,
                None,
                false,
                false,
                Restart(Why::Run),
            ),
            (
                "pending, no contact, 30 s",
                Plain,
                true,
                true,
                30,
                None,
                false,
                false,
                Wait,
            ),
            (
                "pending, no contact, an hour",
                Plain,
                true,
                true,
                3600,
                None,
                false,
                false,
                Wait,
            ),
            (
                "not provisioned, at once",
                Plain,
                false,
                false,
                0,
                None,
                false,
                false,
                Restart(Why::Run),
            ),
            (
                "not provisioned and pending",
                Plain,
                false,
                true,
                0,
                None,
                false,
                false,
                Restart(Why::Run),
            ),
            (
                "confirmed, report just sent",
                Plain,
                true,
                false,
                5,
                Some(0),
                false,
                false,
                Wait,
            ),
            (
                "confirmed, 9 s after the report",
                Plain,
                true,
                false,
                20,
                Some(9),
                false,
                false,
                Wait,
            ),
            (
                "confirmed, 10 s after the report",
                Plain,
                true,
                false,
                21,
                Some(10),
                false,
                false,
                Restart(Why::Run),
            ),
            (
                "pending after contact waits",
                Plain,
                true,
                true,
                60,
                Some(60),
                false,
                false,
                Wait,
            ),
            (
                "contact lifts the 30 s wait",
                Plain,
                true,
                false,
                40,
                Some(1),
                false,
                false,
                Wait,
            ),
            (
                "pulling at 10 s",
                Plain,
                true,
                false,
                30,
                Some(10),
                true,
                false,
                Wait,
            ),
            (
                "pulling, no contact timeout",
                Plain,
                true,
                false,
                90,
                None,
                true,
                false,
                Wait,
            ),
            (
                "pulled",
                Plain,
                true,
                false,
                30,
                Some(12),
                false,
                true,
                Restart(Why::Offer),
            ),
            (
                "pulled while pending",
                Plain,
                true,
                true,
                30,
                Some(12),
                false,
                true,
                Restart(Why::Offer),
            ),
            (
                "done boot, 10 s after the report",
                Done,
                true,
                false,
                30,
                Some(10),
                false,
                false,
                Wait,
            ),
            (
                "done boot, no contact, 30 s",
                Done,
                true,
                false,
                30,
                None,
                false,
                false,
                Wait,
            ),
            (
                "done boot, not provisioned",
                Done,
                false,
                false,
                0,
                None,
                false,
                false,
                Wait,
            ),
            (
                "done boot, long",
                Done,
                true,
                false,
                3600,
                Some(3000),
                false,
                false,
                Wait,
            ),
            (
                "done boot takes the offer",
                Done,
                true,
                false,
                30,
                Some(12),
                false,
                true,
                Restart(Why::Offer),
            ),
            (
                "done boot pulling",
                Done,
                true,
                false,
                30,
                Some(12),
                true,
                false,
                Wait,
            ),
            (
                "done boot pending",
                Done,
                true,
                true,
                30,
                None,
                false,
                false,
                Wait,
            ),
        ];
        for (name, boot, provisioned, pending, boot_s, report_s, pulling, pulled, want) in cases {
            let seen = CheckIn {
                boot,
                provisioned,
                pending,
                since_boot: secs(boot_s),
                since_report: report_s.map(secs),
                pulling,
                pulled,
            };
            assert_eq!(check_in(seen), want, "{name}");
        }
    }

    #[test]
    fn a_pending_app_without_contact_never_runs() {
        for s in [0, 29, 30, 31, 600, 86_400] {
            let seen = CheckIn {
                boot: Plain,
                provisioned: true,
                pending: true,
                since_boot: secs(s),
                since_report: None,
                pulling: false,
                pulled: false,
            };
            assert_eq!(check_in(seen), Wait, "{s} s");
        }
    }

    #[test]
    fn a_run_as_a_table() {
        let cases = [
            ("started", 0, false, Wait),
            ("running", 600, false, Wait),
            ("one second short", 20 * 60 - 1, false, Wait),
            ("the limit", 20 * 60, false, Restart(Why::TimedOut)),
            ("past the limit", 21 * 60, false, Restart(Why::TimedOut)),
            ("ended early", 60, true, Restart(Why::Done)),
            ("ended at the limit", 20 * 60, true, Restart(Why::Done)),
        ];
        for (name, s, ended, want) in cases {
            let seen = Run {
                since_boot: secs(s),
                ended,
            };
            assert_eq!(run(seen), want, "{name}");
        }
    }
}
