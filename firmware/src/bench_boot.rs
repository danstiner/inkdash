//! The bench build's boots: a check-in with the radio, and a run without it.
//!
//! The rules (which boot this is, when a check-in ends, when a run ends) are in
//! `link::bench_boot`, and the two words that tell the boots apart are in `rtc`. This is the
//! wiring. A check-in boot starts Wi-Fi and the link as the product does, so the report goes out,
//! contact confirms a pending app, the kept log reaches the add-on and an offer is taken. A run
//! boot never starts the radio; [`watch_run`] restarts it when the cases end or take too long.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;

use esp_idf_svc::hal::delay::FreeRtos;
use esp_idf_svc::hal::peripherals::Peripherals;
use esp_idf_svc::hal::reset;
use link::Pulled;
use link::bench_boot::{self as rules, Boot, CheckIn, Decision, Run, Why};
use protocol::SlotState;
use protocol::Verdict;

use crate::{board, io, ota, rtc, settings};

/// How often a boot looks at what the link or the cases did.
const POLL: Duration = Duration::from_millis(250);
/// The restart watcher of a run boot only reads two flags and logs one line.
const WATCH_STACK: usize = 6 * 1024;

/// Logs which boot this is, once.
pub fn announce(boot: Boot) {
    match boot {
        Boot::CheckIn => log::info!("bench boot: check-in"),
        Boot::CheckInDone => log::info!("bench boot: check-in after a run, staying up"),
        Boot::Run => log::info!("bench boot: run, no radio"),
    }
}

/// Runs a check-in boot: Wi-Fi, the link and the watcher as in a product boot, and no panel work.
/// Ends in a restart, never by returning, unless the board or the settings cannot be had.
pub fn check_in(boot: Boot) -> anyhow::Result<()> {
    ota::log_running();
    // Held, not used: dropping them would release the buses.
    let (_rails, _panel, _i2c, modem) = board::split(Peripherals::take()?)?;
    // The link thread posts to the UI's mailbox whatever the boot; nothing reads it here.
    let (io, _worker) = io::pair();
    let waker = io.waker();
    let provisioned = match settings::load() {
        Ok(stored) => {
            log::info!("settings: {}", settings::describe(&stored));
            crate::start_net(stored, modem, waker.clone())
        }
        Err(e) => {
            log::error!("settings: {e:?}");
            false
        }
    };
    ota::watch(provisioned, waker)?;
    loop {
        let seen = CheckIn {
            boot,
            provisioned,
            pending: ota::running().map_or(true, |r| r.state() == SlotState::Pending),
            since_boot: ota::uptime(),
            since_report: since(&REPORTED),
            since_confirmed: since(&CONFIRMED),
            pulling: PULLING.load(Ordering::Acquire),
            pulled: PULLED.load(Ordering::Acquire),
        };
        match rules::check_in(seen) {
            Decision::Wait => FreeRtos::delay_ms(POLL.as_millis() as u32),
            Decision::Restart(why) => restart(why),
        }
    }
}

/// Sets the words the next boot reads, logs why, and restarts.
fn restart(why: Why) -> ! {
    let what = match why {
        Why::Run => "checked in; restarting into a run",
        Why::Offer => "the offer is written; restarting into it",
        Why::Done => "the cases ended; restarting to send the results",
        Why::TimedOut => "the run took too long; restarting to send the results",
    };
    log::info!("bench boot: {what}");
    rtc::set_bench_words(why.words());
    reset::restart()
}

/// Uptime in milliseconds, plus one, of an event; 0 for none yet. (A 32-bit word: the chip has no
/// 64-bit atomics.)
type Stamp = AtomicU32;

/// When the first report was made, and when contact confirmed the app.
static REPORTED: Stamp = Stamp::new(0);
static CONFIRMED: Stamp = Stamp::new(0);
/// An offer is being pulled, and it has been written.
static PULLING: AtomicBool = AtomicBool::new(false);
static PULLED: AtomicBool = AtomicBool::new(false);

fn stamp(at: &Stamp) {
    let now = ota::uptime().as_millis().min(u128::from(u32::MAX - 1)) as u32;
    let _ = at.compare_exchange(0, now + 1, Ordering::AcqRel, Ordering::Acquire);
}

fn since(at: &Stamp) -> Option<Duration> {
    match at.load(Ordering::Acquire) {
        0 => None,
        ms => Some(ota::uptime().saturating_sub(Duration::from_millis(u64::from(ms - 1)))),
    }
}

/// The link made its report for a connection that opened. Only the first counts.
pub fn reported() {
    stamp(&REPORTED);
}

/// Contact confirmed the app that was pending.
pub fn confirmed() {
    stamp(&CONFIRMED);
}

/// A pull of an offer began.
pub fn pull_began() {
    PULLING.store(true, Ordering::Release);
}

/// A pull ended. One that wrote an image keeps counting as pulling until [`pull_written`].
pub fn pull_ended(pulled: &Pulled) {
    match pulled {
        Pulled::Ended(Verdict::Written) | Pulled::Restart => {}
        _ => PULLING.store(false, Ordering::Release),
    }
}

/// An image is written and its outcome has left. The check-in loop restarts into it; this gives
/// that loop time to, and returns so the caller restarts if it did not.
pub fn pull_written() {
    PULLED.store(true, Ordering::Release);
    FreeRtos::delay_ms(2 * POLL.as_millis() as u32);
}

/// Set when the cases of a run have ended, whether they passed or not.
static ENDED: AtomicBool = AtomicBool::new(false);

/// The cases of this run boot have ended.
pub fn run_ended() {
    ENDED.store(true, Ordering::Release);
}

/// Starts the thread that restarts a run boot when its cases end or it reaches its limit. The
/// main task is the touch loop and the UI thread runs the cases, so neither can watch.
pub fn watch_run() -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("bench-run".into())
        .stack_size(WATCH_STACK)
        .spawn(|| {
            loop {
                let seen = Run {
                    since_boot: ota::uptime(),
                    ended: ENDED.load(Ordering::Acquire),
                };
                match rules::run(seen) {
                    Decision::Wait => FreeRtos::delay_ms(POLL.as_millis() as u32),
                    Decision::Restart(why) => restart(why),
                }
            }
        })?;
    Ok(())
}
