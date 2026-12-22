//! The bench build's boots: a check-in with the radio, and a run without it.
//!
//! The rules (which boot this is, when a check-in ends, when a run ends) are in
//! `link::bench_boot`, and the two words that tell the boots apart are in `rtc`. This is the
//! wiring. A check-in boot starts Wi-Fi and the link as the product does, so the report goes out,
//! contact confirms a pending app, the kept log reaches the add-on and an offer is taken. A run
//! boot never starts the radio; [`watch_run`] restarts it when the cases end or take too long. A
//! check-in after a cold reset leaves the add-on's offers standing, see [`defers_offers`].

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use esp_idf_svc::hal::cpu::Core;
use esp_idf_svc::hal::delay::FreeRtos;
use esp_idf_svc::hal::peripherals::Peripherals;
use esp_idf_svc::hal::reset;
use esp_idf_svc::hal::task::thread::ThreadSpawnConfiguration;
use link::Pulled;
use link::bench_boot::{self as rules, Boot, CheckIn, Decision, Run, Why};
use protocol::Verdict;
use protocol::{Act, Action};

use crate::{board, fonts, heap, io, ota, rtc, settings};

/// How often a boot looks at what the link or the cases did.
const POLL: Duration = Duration::from_millis(250);
/// The restart watcher of a run boot reads whether the cases ended, whether a sweep is in
/// progress and the uptime, and logs two lines before it restarts.
const WATCH_STACK: usize = 4 * 1024;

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
    announce(boot);
    ota::log_running();
    // Held, not used: dropping them would release the buses.
    let (_rails, _panel, _i2c, modem) = board::split(Peripherals::take()?)?;
    // The link thread posts to the UI's mailbox whatever the boot; nothing reads it here.
    let (io, _worker) = io::pair();
    let waker = io.waker();
    // The report says which pack the partition holds, so the check runs here, on the main task.
    // The check arms the pack's crash guard and a first frame clears it; this boot draws none, so
    // the frame is declared here, which also lets contact confirm the app.
    fonts::check();
    ota::first_frame();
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
    let actions = io.actions();
    let mut taps: u8 = 0;
    loop {
        // A tap a second, from two seconds after the report: each is timed to the wire.
        if taps < TAPS
            && since(&REPORTED).is_some_and(|s| s >= Duration::from_secs(2 + u64::from(taps)))
        {
            taps += 1;
            let act = Act {
                seq: taps.into(),
                action: Action::Cookbook { held: None },
            };
            if let Err(e) = actions.put(act, Instant::now() + Duration::from_secs(5)) {
                log::error!("act: not put: {e:?}");
            }
        }
        let seen = CheckIn {
            boot,
            provisioned,
            // An unreadable slot is not one the watcher could roll back, so it is not waited for.
            pending: ota::pending().unwrap_or(false),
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

/// Whether this check-in leaves the add-on's offers standing: after a cold reset it does, so a
/// device flashed over USB runs first. A restart by software, as after a Wi-Fi update or a run,
/// takes them.
pub fn defers_offers() -> bool {
    !rules::takes_offers(rtc::reset())
}

/// Sets the words the next boot reads, logs why, and restarts. The restart is deliberate, so the
/// locale pack's crash guard comes down first: the next boot must not refuse the pack.
fn restart(why: Why) -> ! {
    let what = match why {
        Why::Run => "checked in; restarting into a run",
        Why::Offer => "the offer is written; restarting into it",
        Why::Done => "the cases ended; restarting to send the results",
        Why::TimedOut => "the run took too long; restarting to send the results",
    };
    log::info!("bench boot: {what}");
    fonts::settled();
    rtc::set_bench_words(why.words());
    reset::restart()
}

/// Uptime in milliseconds, plus one, of an event; 0 for none yet. (A 32-bit word: the chip has no
/// 64-bit atomics.)
type Stamp = AtomicU32;

/// How many actions a check-in boot puts in the outbox, to time each to the wire.
const TAPS: u8 = 3;

/// When the last action was put, as a [`Stamp`].
static TAPPED: Stamp = Stamp::new(0);

/// An action is about to be put in the outbox.
pub fn tapped() {
    let now = ota::uptime().as_millis().min(u128::from(u32::MAX - 1)) as u32;
    TAPPED.store(now + 1, Ordering::Release);
}

/// The put was refused: no tap to time.
pub fn untapped() {
    TAPPED.store(0, Ordering::Release);
}

/// The link wrote to the socket: the first write after a tap is its action. (A log batch or a
/// pong in the same 200 ms would take the stamp early and show a shorter time.)
pub fn written() {
    let at = TAPPED.swap(0, Ordering::AcqRel);
    if at != 0 {
        let waited = ota::uptime().saturating_sub(Duration::from_millis(u64::from(at - 1)));
        log::info!("act: tap to wire {} ms", waited.as_millis());
    }
}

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

/// A connection to the add-on opened, and the link sends its report at once. Only the first
/// counts.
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
/// This run boot is a threshold of a sweep.
static SWEEPING: AtomicBool = AtomicBool::new(false);

/// This run boot is a threshold of a sweep: it goes on to the next threshold whatever happens,
/// so the run flag is set in place of the done flag, and a timeout leads to the next run.
#[cfg(feature = "sweep")]
pub fn sweep_began() {
    SWEEPING.store(true, Ordering::Release);
    rtc::set_bench_words(rules::entry_words(Boot::Run, true));
}

/// The cases of this run boot have ended.
pub fn run_ended() {
    ENDED.store(true, Ordering::Release);
}

/// Logs the most of the run watcher's stack used so far; called on that thread.
fn log_stack() {
    let free = heap::stack_left();
    log::info!(
        "stack: bench run watcher, {WATCH_STACK} bytes, high-water {} bytes used, {free} free",
        WATCH_STACK.saturating_sub(free)
    );
}

/// Starts the thread that restarts a run boot when its cases end or it reaches its limit. The
/// main task is the touch loop and the UI thread runs the cases, so neither can watch.
pub fn watch_run() -> std::io::Result<()> {
    // On core 0 with the other I/O threads: core 1 is the UI's alone while the cases measure it.
    ThreadSpawnConfiguration {
        pin_to_core: Some(Core::Core0),
        ..Default::default()
    }
    .set()
    .map_err(std::io::Error::other)?;
    let watcher = std::thread::Builder::new()
        .name("bench-run".into())
        .stack_size(WATCH_STACK)
        .spawn(|| {
            loop {
                let seen = Run {
                    since_boot: ota::uptime(),
                    ended: ENDED.load(Ordering::Acquire),
                    sweeping: SWEEPING.load(Ordering::Acquire),
                };
                match rules::run(seen) {
                    Decision::Wait => FreeRtos::delay_ms(POLL.as_millis() as u32),
                    Decision::Restart(why) => {
                        log_stack();
                        restart(why)
                    }
                }
            }
        });
    // Threads made later are not pinned.
    ThreadSpawnConfiguration::default()
        .set()
        .map_err(std::io::Error::other)?;
    watcher?;
    Ok(())
}
