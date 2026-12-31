//! The bench's boots: a check-in boot with the radio, and a run boot without it.
//!
//! The bench cannot run its cases with Wi-Fi up, so a bench build checks in first and then
//! restarts into a boot that starts no radio. Two words in RTC memory tell the boots apart, as
//! the flag of the [update boot](crate::update_boot) does. A flag counts only after a
//! [`Reset::Warm`]; RTC memory is not zeroed at power-on, so a power cycle leaves words that
//! [`boot`] ignores, and the device checks in and runs again.
//!
//! The flags are consumed. Every boot reads both words with [`boot`] and then clears both,
//! whatever the reset, and writes [`entry_words`] for its kind. A decision that needs a flag on
//! the next boot sets it again just before its restart, see [`Why::words`]. So a flag never
//! outlives the one boot it was meant for, and a leftover from a power cycle cannot reach a
//! later boot.
//!
//! - The check-in boot is the default. It starts Wi-Fi and the link and sends the report; contact
//!   confirms a pending app. An offer is pulled and the device restarts into it. It restarts
//!   into a run when [`CONFIRMED_WAIT`] passes after the later of the report and the
//!   confirmation with a confirmed app and no offer, at once with no settings and an app that is
//!   not pending, or when [`SILENT_WAIT`] passes after the boot with settings, no contact and
//!   an app that is not pending. A pending app never runs, with or without settings or contact:
//!   restarting before it is confirmed would make the rollback start the previous app, so it
//!   waits for the watcher's rollback.
//! - The run boot sets the done flag on entry, before its cases start, and starts no radio. A
//!   panic or a watchdog reset during or after the run is then a warm reset with the done flag,
//!   so the next boot is a check-in boot that reports instead of running the same cases again.
//!   The run sets the done flag again and restarts when the cases end, or when [`RUN_LIMIT`]
//!   passes first.
//! - A sweep of thresholds is a run boot that goes on to the next threshold whatever happens in
//!   the one it runs, a crash and a timeout included. While a sweep is in progress the run boot
//!   writes the run flag on entry instead of the done flag, and a timeout restarts into the next
//!   run. The boot after the last threshold runs the cases, so it writes the done flag, and the
//!   sweep ends in a check-in after a run.
//! - The check-in boot with the done flag found stays up instead of running again: the link
//!   drains the store so the results reach the add-on, and the next offer is taken. With no
//!   settings it waits, too: its results are on the serial console for a USB bench, and a power
//!   cycle starts another run. It writes the done flag again on entry, so a reset that writes no
//!   words (the watcher's reboot after an hour without contact, a panic) leads to another
//!   check-in after a run, never to the cases again. Only the restart for an offer clears it, by
//!   writing both words, so the new build checks in plainly.
//! - A check-in after a cold reset (a power-on, or the reset after a flash over USB) takes no
//!   offers, see [`takes_offers`] and [`facts`]: the device is new, and the run it was flashed
//!   for comes first. Check-ins after a software restart, which a Wi-Fi update and a run both
//!   end in, take them.

use std::time::Duration;

pub use crate::guard::Reset;
use crate::start::Facts;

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

/// How long a run boot may take before it restarts so that the results so far are sent. The
/// longest run measured, the clock build's, takes about 16 minutes; the limit only catches a hang.
pub const RUN_LIMIT: Duration = Duration::from_secs(30 * 60);

/// Which boot this is, from the two words as they were found. The run flag wins if both are set.
/// The caller then clears both words and writes [`entry_words`] for the boot it got.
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

/// The words, `(run, done)`, a boot writes right after it has read and cleared both. A run boot
/// sets the done flag so that a reset before the run ends leads to a report, not another run;
/// one that is a threshold of a sweep (`sweeping`) sets the run flag, so that a reset before it
/// ends leads to the next threshold's run. A check-in after a run keeps the done flag, so that
/// any reset before it ends leads to another such check-in.
pub fn entry_words(boot: Boot, sweeping: bool) -> (u32, u32) {
    match (boot, sweeping) {
        (Boot::Run, true) => (RUN_FLAG, 0),
        (Boot::Run, false) => (0, DONE_FLAG),
        (Boot::CheckIn, _) => (0, 0),
        (Boot::CheckInDone, _) => (0, DONE_FLAG),
    }
}

/// Whether a check-in boot takes the offers of the add-on. After a cold reset it does not: a
/// device flashed over USB would take the add-on's app in its first check-in and never run.
pub fn takes_offers(reset: Reset) -> bool {
    reset == Reset::Warm
}

/// What a check-in boot tells the update gate, given whether the running app is `pending`. The
/// boot reads no battery, so it asks for no power: a device on a bench build has to be able to
/// take the next build. A check-in that takes no offers holds them back as a pending app does.
pub fn facts(reset: Reset, pending: bool) -> Facts {
    Facts {
        pending: pending || !takes_offers(reset),
        plugged_in: true,
        page_open: false,
    }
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
    /// Time since contact confirmed the app, if it was pending and now is not.
    pub since_confirmed: Option<Duration>,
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
    /// The offer is written; the restart loads it. Both flags are cleared.
    Offer,
    /// The cases ended: the done flag is set first.
    Done,
    /// The run reached [`RUN_LIMIT`]: the done flag is set first.
    TimedOut,
}

impl Why {
    /// The words, `(run, done)`, to write just before the restart. They replace both words.
    pub fn words(self) -> (u32, u32) {
        match self {
            Why::Run => (RUN_FLAG, 0),
            Why::Offer => (0, 0),
            Why::Done | Why::TimedOut => (0, DONE_FLAG),
        }
    }
}

/// What a boot does next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Wait,
    Restart(Why),
}

/// What a check-in boot does next. A pull that is under way is left to its own timeouts, a boot
/// that found the done flag never restarts into a run, and an app that is pending never does.
/// The wait for an offer counts from the later of the report and the confirmation.
pub fn check_in(seen: CheckIn) -> Decision {
    let CheckIn {
        boot,
        provisioned,
        pending,
        since_boot,
        since_report,
        since_confirmed,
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
        _ if pending => false,
        _ if !provisioned => true,
        Some(reported) => since_confirmed.map_or(reported, |c| c.min(reported)) >= CONFIRMED_WAIT,
        None => since_boot >= SILENT_WAIT,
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
    /// The boot is one threshold of a sweep.
    pub sweeping: bool,
}

/// What a run boot does next. A threshold of a sweep that reaches the limit goes on to the next.
pub fn run(seen: Run) -> Decision {
    match seen {
        Run { ended: true, .. } => Decision::Restart(Why::Done),
        Run {
            since_boot,
            sweeping: true,
            ..
        } if since_boot >= RUN_LIMIT => Decision::Restart(Why::Run),
        Run { since_boot, .. } if since_boot >= RUN_LIMIT => Decision::Restart(Why::TimedOut),
        Run { .. } => Decision::Wait,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::start::may_start;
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
    fn a_decision_names_the_words_its_restart_needs() {
        assert_eq!(Why::Run.words(), (RUN_FLAG, 0));
        assert_eq!(Why::Offer.words(), (0, 0));
        assert_eq!(Why::Done.words(), (0, DONE_FLAG));
        assert_eq!(Why::TimedOut.words(), (0, DONE_FLAG));
    }

    #[test]
    fn a_restart_hands_its_flag_to_the_next_boot_only() {
        // The words a restart leaves, read by the next boot after a warm reset.
        let next = |why: Why| {
            let (run, done) = why.words();
            boot(run, done, Warm)
        };
        assert_eq!(next(Why::Run), Running);
        assert_eq!(next(Why::Done), Done);
        assert_eq!(next(Why::TimedOut), Done);
        assert_eq!(next(Why::Offer), Plain);
        // A plain check-in writes no flag on entry, so a warm reset in it gives a plain check-in.
        assert_eq!(entry_words(Plain, false), (0, 0));
        assert_eq!(boot(0, 0, Warm), Plain);
    }

    #[test]
    fn a_check_in_after_a_run_stays_one_across_any_warm_reset() {
        // Its entry words keep the done flag, so a reset that writes none (the watcher's reboot
        // after an hour without contact, a panic) leads to the same kind of check-in again.
        let (run, done) = entry_words(Done, false);
        assert_eq!((run, done), (0, DONE_FLAG));
        assert_eq!(boot(run, done, Warm), Done);
        // A power cycle ignores it.
        assert_eq!(boot(run, done, Cold), Plain);
        // The restart for an offer replaces both words, so the new build checks in plainly.
        let (run, done) = Why::Offer.words();
        assert_eq!(boot(run, done, Warm), Plain);
    }

    #[test]
    fn a_crashing_run_reports_instead_of_running_again() {
        // The run boot writes its entry words, then the cases panic or the watchdog fires: a warm
        // reset with the done flag set and the run flag clear.
        let (run, done) = entry_words(Running, false);
        assert_eq!((run, done), (0, DONE_FLAG));
        assert_eq!(boot(run, done, Warm), Done);
        // The check-in that follows stays up to send the results.
        let seen = CheckIn {
            boot: Done,
            provisioned: true,
            pending: false,
            since_boot: secs(3600),
            since_report: Some(secs(3000)),
            since_confirmed: None,
            pulling: false,
            pulled: false,
        };
        assert_eq!(check_in(seen), Wait);
    }

    #[test]
    fn a_threshold_of_a_sweep_that_goes_down_leads_to_the_next_run() {
        // The threshold's run boot writes the run flag on entry: a panic, a watchdog reset or a
        // restart at the limit is a warm reset with it set.
        let (run, done) = entry_words(Running, true);
        assert_eq!((run, done), (RUN_FLAG, 0));
        assert_eq!(boot(run, done, Warm), Running);
        // After a power cycle the flag is not believed, as for any run.
        assert_eq!(boot(run, done, Cold), Plain);
        // The boot after the last threshold is no sweep: it writes the done flag, and a crash in
        // its cases gives the check-in after a run.
        let (run, done) = entry_words(Running, false);
        assert_eq!(boot(run, done, Warm), Done);
    }

    #[test]
    fn only_a_warm_check_in_takes_offers() {
        assert!(takes_offers(Warm));
        assert!(!takes_offers(Cold));
    }

    #[test]
    fn a_check_in_starts_an_offer_when_warm_and_confirmed_with_no_battery_reading() {
        let cases = [
            ("warm, confirmed", Warm, false, true),
            ("warm, pending", Warm, true, false),
            ("cold, confirmed", Cold, false, false),
            ("cold, pending", Cold, true, false),
        ];
        for (name, reset, pending, starts) in cases {
            assert_eq!(may_start(facts(reset, pending)), starts, "{name}");
        }
    }

    #[test]
    fn the_wait_for_an_offer_counts_from_the_later_of_report_and_confirmation() {
        let cases = [
            ("confirmed 2 s ago, reported 20 s ago", 20, Some(2), Wait),
            ("confirmed 9 s ago", 30, Some(9), Wait),
            ("confirmed 10 s ago", 30, Some(10), Restart(Why::Run)),
            (
                "confirmed before the report",
                12,
                Some(15),
                Restart(Why::Run),
            ),
            (
                "never pending, 10 s after the report",
                10,
                None,
                Restart(Why::Run),
            ),
            ("never pending, 9 s after the report", 9, None, Wait),
        ];
        for (name, reported, confirmed, want) in cases {
            let seen = CheckIn {
                boot: Plain,
                provisioned: true,
                pending: false,
                since_boot: secs(60),
                since_report: Some(secs(reported)),
                since_confirmed: confirmed.map(secs),
                pulling: false,
                pulled: false,
            };
            assert_eq!(check_in(seen), want, "{name}");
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
                "not provisioned and pending waits",
                Plain,
                false,
                true,
                0,
                None,
                false,
                false,
                Wait,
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
                since_confirmed: None,
                pulling,
                pulled,
            };
            assert_eq!(check_in(seen), want, "{name}");
        }
    }

    #[test]
    fn a_run_as_a_table() {
        let cases = [
            ("started", 0, false, false, Wait),
            ("running", 600, false, false, Wait),
            ("one second short", 30 * 60 - 1, false, false, Wait),
            ("the limit", 30 * 60, false, false, Restart(Why::TimedOut)),
            (
                "past the limit",
                31 * 60,
                false,
                false,
                Restart(Why::TimedOut),
            ),
            ("ended early", 60, true, false, Restart(Why::Done)),
            (
                "ended at the limit",
                30 * 60,
                true,
                false,
                Restart(Why::Done),
            ),
            ("sweep, running", 600, false, true, Wait),
            ("sweep, the limit", 30 * 60, false, true, Restart(Why::Run)),
        ];
        for (name, s, ended, sweeping, want) in cases {
            let seen = Run {
                since_boot: secs(s),
                ended,
                sweeping,
            };
            assert_eq!(run(seen), want, "{name}");
        }
    }
}
