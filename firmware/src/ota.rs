//! The running slot and its version, the confirmation that lets the bootloader keep it, the
//! reboot when the add-on stays out of reach, and the word to the UI that it is.
//!
//! The bootloader replaces a pending slot only at a reset, so a start-up that fails calls
//! `fail`, and a device that cannot reach the add-on for an hour resets, which rolls back a
//! pending slot too (see `link::confirm`). No task watchdog panics for this: a long render or
//! flash write could trip it in the product.
//!
//! ESP-IDF's `EspOta` is one handle for the whole program: a second `EspOta::new()` fails while
//! it lives. Here it is made once, behind a mutex, and every use goes through `ota()`, so any
//! thread may confirm, fail or ask without racing.
//!
//! The report to the add-on reads a snapshot of the running slot taken at boot and never the
//! bootloader: `running`. `confirm` updates it.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use esp_idf_svc::ota::{EspOta, Slot, SlotState};
use esp_idf_svc::partition::EspPartition;
use esp_idf_svc::sys::{self, EspError};
use link::confirm::{Decision, Seen, decide, offline, wait};
use link::report::{Boot, Running, Unreported};
use link::{Facts, Fault, Handoff, Parts, Routed, SlotTarget, Spare, Tray};
use protocol::{Held, SlotState as Reported};

use crate::heap;
use crate::io::Handle;

/// The wait before the first reboot, the longest wait, and the time a pending app has to be
/// confirmed. The `short-backoff` feature, for
/// the bench, shortens them to watch the backoff in under three minutes; no product build has it.
#[cfg(not(feature = "short-backoff"))]
const FIRST: Duration = link::confirm::FIRST_WAIT;
#[cfg(not(feature = "short-backoff"))]
const MAX: Duration = link::confirm::MAX_WAIT;
#[cfg(not(feature = "short-backoff"))]
const OFFLINE_AFTER: Duration = link::confirm::OFFLINE_AFTER;
#[cfg(not(feature = "short-backoff"))]
const CONFIRM_WITHIN: Duration = link::confirm::CONFIRM_WITHIN;
#[cfg(feature = "short-backoff")]
const CONFIRM_WITHIN: Duration = Duration::from_secs(30);
#[cfg(feature = "short-backoff")]
const OFFLINE_AFTER: Duration = Duration::from_secs(10);
#[cfg(feature = "short-backoff")]
const FIRST: Duration = Duration::from_secs(20);
#[cfg(feature = "short-backoff")]
const MAX: Duration = Duration::from_secs(80);
/// How often `watch` looks.
const POLL: Duration = Duration::from_millis(500);
const WATCH_STACK: usize = 8 * 1024;

static FIRST_FRAME: AtomicBool = AtomicBool::new(false);
static CONTACT: AtomicBool = AtomicBool::new(false);
/// A fact the report carries may have changed since the link last looked.
static FACTS_CHANGED: AtomicBool = AtomicBool::new(false);

/// Says a reported fact may have changed: the slot is confirmed, the fonts are settled, or the
/// device was plugged in or unplugged.
pub fn facts_changed() {
    FACTS_CHANGED.store(true, Ordering::Release);
}

/// Whether a fact may have changed since the last call.
pub fn take_facts_changed() -> bool {
    FACTS_CHANGED.swap(false, Ordering::AcqRel)
}

/// A page is open over the dashboard, as the UI loop last said: an update waits for it to close.
static PAGE_OPEN: AtomicBool = AtomicBool::new(false);

pub fn set_page_open(open: bool) {
    PAGE_OPEN.store(open, Ordering::Release);
}

/// Seconds after boot, plus one, when attempts to reach the add-on began failing; 0 for none.
static FAILING_SINCE: AtomicU32 = AtomicU32::new(0);

/// Set while the radio is off by request: failed attempts then count for nothing.
static NOT_TRYING: AtomicBool = AtomicBool::new(false);

/// The reboots in a row without contact, kept in RTC memory that a software reset leaves
/// alone and flash never sees. The top 24 bits are `RTC_MAGIC` and the low 8 the count; a
/// power-on leaves anything there, so a word without the magic reads as 0. Only plain loads and
/// stores touch it, and the initial value is never loaded.
#[unsafe(link_section = ".rtc_noinit")]
static RTC_STEP: AtomicU32 = AtomicU32::new(0);
const RTC_MAGIC: u32 = 0x00C0_FFEE;

fn step() -> u32 {
    let word = RTC_STEP.load(Ordering::Relaxed);
    if word >> 8 == RTC_MAGIC {
        word & 0xff
    } else {
        0
    }
}

fn set_step(step: u32) {
    RTC_STEP.store(RTC_MAGIC << 8 | step.min(0xff), Ordering::Relaxed);
}

/// Time since boot, from the chip's timer. The wall clock is no use for the rules in
/// `link::confirm`: once it is set, it keeps its value across a restart, so a pending app would
/// read as long overdue.
pub fn uptime() -> Duration {
    // SAFETY: `esp_timer_get_time` has no preconditions; the timer runs from the first
    // instructions of the app.
    Duration::from_micros(unsafe { sys::esp_timer_get_time() }.max(0) as u64)
}

/// Whole milliseconds, as every duration in a log line.
fn show(d: Duration) -> String {
    format!("{} ms", d.as_millis())
}

/// The one `EspOta`, made on first use, which is at boot. Its error, if it failed, is kept: a
/// retry could only collide with whatever holds the handle.
static OTA: OnceLock<Result<Mutex<EspOta>, EspError>> = OnceLock::new();

/// The handle, locked. Every `EspOta` use in the firmware goes through here, so uses are
/// serialised. The caller holds nothing else that these functions lock.
fn ota() -> Result<MutexGuard<'static, EspOta>, EspError> {
    match OTA.get_or_init(|| EspOta::new().map(Mutex::new)) {
        Ok(ota) => Ok(ota.lock().unwrap_or_else(PoisonError::into_inner)),
        Err(e) => Err(*e),
    }
}

/// The running slot as the report knows it, read once. A confirmation changes its state.
static RUNNING: OnceLock<Result<Mutex<Running>, Unreported>> = OnceLock::new();

fn boot(state: SlotState) -> Boot {
    match state {
        SlotState::Valid => Boot::Valid,
        SlotState::Unverified => Boot::Unverified,
        SlotState::Unknown => Boot::Unknown,
        SlotState::Invalid => Boot::Invalid,
        SlotState::Factory => Boot::Factory,
    }
}

/// Reads the running slot from the bootloader. The error is logged here, once, as the snapshot
/// keeps only that there is none.
fn read_running() -> Result<Mutex<Running>, Unreported> {
    let slot = ota().and_then(|ota| ota.get_running_slot()).map_err(|e| {
        log::error!("reading the running slot for the report: {e:?}");
        Unreported::Unreadable
    })?;
    let hash = slot
        .firmware
        .as_ref()
        .and_then(|f| f.signature.as_ref())
        .map_or(&[][..], |h| h.as_slice());
    Running::new(slot.label.as_str(), boot(slot.state), hash)
        .inspect_err(|e| log::error!("no report will be made, {e}"))
        .map(Mutex::new)
}

/// The running slot as of boot, with a confirmation since. Does not touch the bootloader after
/// the first call, which `log_running` makes at boot.
pub fn running() -> Result<Running, Unreported> {
    match RUNNING.get_or_init(read_running) {
        Ok(running) => Ok(*running.lock().unwrap_or_else(PoisonError::into_inner)),
        Err(e) => Err(*e),
    }
}

/// A slot as `ota_0 (0.1.0, valid)`: its label, app version and state.
struct Described<'a>(&'a Slot);

impl std::fmt::Display for Described<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let slot = self.0;
        let version = slot.firmware.as_ref().map(|f| f.version.as_str());
        let state = match (slot.state, version) {
            (SlotState::Valid, _) => "valid",
            (SlotState::Unverified, _) => "pending",
            (SlotState::Invalid, _) => "invalid",
            (_, None) => "empty",
            _ => "unknown",
        };
        write!(
            f,
            "{} ({}, {state})",
            slot.label,
            version.unwrap_or("no app")
        )
    }
}

/// Logs the running slot's label and the app's version, and the slot a rollback left behind.
/// Each query is logged on its own, so one failure does not hide the others.
pub fn log_running() {
    // The snapshot first, before any thread but this one exists to ask.
    let _ = running();
    let ota = match ota() {
        Ok(ota) => ota,
        Err(e) => return log::error!("opening the slot state: {e:?}"),
    };
    let running = match ota.get_running_slot() {
        Ok(slot) => format!("running {}", Described(&slot)),
        Err(e) => {
            log::error!("running slot: {e:?}");
            "running slot unreadable".into()
        }
    };
    // The slot the next update would go to is the one not running.
    let other = match ota.get_update_slot() {
        Ok(slot) => Described(&slot).to_string(),
        Err(e) => {
            log::error!("other slot: {e:?}");
            "other slot unreadable".into()
        }
    };
    log::info!(
        "{running}; {other}; {} reboot(s) in a row without contact; the next after {} of failed attempts",
        step(),
        show(wait(step(), FIRST, MAX))
    );
    match ota.get_last_invalid_slot() {
        Ok(Some(invalid)) => {
            log::warn!("{} was rolled back or never confirmed", invalid.label);
        }
        Ok(None) => {}
        Err(e) => log::error!("last invalid slot: {e:?}"),
    }
}

/// The first frame is shown. The fonts did no harm, so the pack's crash guard comes down.
pub fn first_frame() {
    FIRST_FRAME.store(true, Ordering::Release);
    crate::fonts::settled();
}

/// The add-on made contact: a state or a frame. Ends the failing and the backoff.
pub fn contact() {
    CONTACT.store(true, Ordering::Release);
    FAILING_SINCE.store(0, Ordering::Release);
    if step() != 0 {
        set_step(0);
    }
}

/// A connection to the add-on opened: the attempts are not failing.
pub fn connected() {
    FAILING_SINCE.store(0, Ordering::Release);
}

/// The radio is off by request: holds the out-of-reach clock. Until `trying`, a late failure
/// from an attempt already under way counts nothing either.
pub fn not_trying() {
    NOT_TRYING.store(true, Ordering::SeqCst);
    FAILING_SINCE.store(0, Ordering::SeqCst);
}

/// The radio is wanted again: attempts count from here.
pub fn trying() {
    NOT_TRYING.store(false, Ordering::SeqCst);
}

/// An attempt to reach the add-on failed (a Wi-Fi join, a connect or a lost link). Starts the
/// clock if it is not running; time without attempts, or with the radio off, never counts.
pub fn attempt_failed() {
    let at = uptime().as_secs() as u32 + 1;
    let _ = FAILING_SINCE.compare_exchange(0, at, Ordering::SeqCst, Ordering::SeqCst);
    // `not_trying` may have run between the start and here; it sets the flag before it clears.
    if NOT_TRYING.load(Ordering::SeqCst) {
        FAILING_SINCE.store(0, Ordering::SeqCst);
    }
}

/// Whether `watch` may still roll this app back: it runs a pending slot and has not yet tried
/// to confirm it.
static AWAITS_CONFIRMATION: AtomicBool = AtomicBool::new(false);

/// Whether the app may still be rolled back for want of contact, so the radio must stay on.
pub fn awaits_confirmation() -> bool {
    AWAITS_CONFIRMATION.load(Ordering::Acquire)
}

/// Whether the running slot awaits confirmation, as the bootloader has it.
pub fn pending() -> Result<bool, EspError> {
    Ok(ota()?.get_running_slot()?.state == SlotState::Unverified)
}

/// Confirms a pending slot on proof, and resets when the add-on stays out of reach, as
/// `link::confirm::decide` says. Tells the UI through `handle` when `link::confirm::offline`
/// changes. `networked`: the device has the settings to reach the add-on. A device without them
/// has no use for the thread once the slot is confirmed.
pub fn watch(networked: bool, handle: Handle) -> std::io::Result<()> {
    let mut pending = pending().unwrap_or_else(|e| {
        log::error!("reading the slot state: {e:?}");
        false
    });
    AWAITS_CONFIRMATION.store(pending, Ordering::Release);
    if !pending && !networked {
        return Ok(());
    }
    std::thread::Builder::new()
        .name("ota".into())
        .stack_size(WATCH_STACK)
        .spawn(move || {
            loop {
                let failing_since = match FAILING_SINCE.load(Ordering::Acquire) {
                    0 => None,
                    s => Some(Duration::from_secs(u64::from(s - 1))),
                };
                let seen = Seen {
                    pending,
                    networked,
                    first_frame: FIRST_FRAME.load(Ordering::Acquire),
                    contact: CONTACT.load(Ordering::Acquire),
                    failing_since,
                };
                let now = uptime();
                let step = step();
                handle.set_offline(offline(seen, now, step, OFFLINE_AFTER));
                match decide(seen, now, step, FIRST, MAX, CONFIRM_WITHIN) {
                    Decision::Wait => std::thread::sleep(POLL),
                    Decision::Confirm => {
                        confirm();
                        pending = false;
                        AWAITS_CONFIRMATION.store(false, Ordering::Release);
                        if !networked {
                            return;
                        }
                    }
                    Decision::Reboot | Decision::Rollback => {
                        let rollback = pending;
                        // A rollback hands the device to another app, which starts over.
                        let next = if rollback { 0 } else { step + 1 };
                        set_step(next);
                        let why = if rollback {
                            format!("not confirmed within {}", show(CONFIRM_WITHIN))
                        } else {
                            format!(
                                "no contact with the add-on for {}",
                                show(wait(step, FIRST, MAX))
                            )
                        };
                        if rollback {
                            // `fail` logs the reason, once.
                            fail(&why);
                        } else {
                            // A reboot the device chose: handled, not failed.
                            log::warn!(
                                "{why}; rebooting (next wait {})",
                                show(wait(next, FIRST, MAX))
                            );
                        }
                        crate::net::restart()
                    }
                }
            }
        })?;
    Ok(())
}

/// Tells the bootloader this start is healthy. A slot that was written by an update and is
/// not confirmed before the next reset is replaced by the previous one.
pub fn confirm() {
    // The lock is held for the bootloader's calls only: `running` takes its own.
    let result = ota().and_then(|mut ota| {
        Ok(match ota.get_running_slot()?.state {
            SlotState::Unverified => {
                ota.mark_running_slot_valid()?;
                #[cfg(feature = "bench")]
                crate::bench_boot::confirmed();
                "marked valid"
            }
            SlotState::Valid => "valid already",
            // A USB flash erases otadata: nothing is tracked, so nothing can roll back.
            _ => "no rollback state",
        })
    });
    match result {
        Ok(what) => {
            log::info!("running slot: {what}");
            // The slot is the bootloader's now; the report says so from here on.
            if let Some(Ok(running)) = RUNNING.get() {
                running
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .confirmed();
            }
            // The report's state changed: the link sends it again.
            facts_changed();
        }
        Err(e) => log::error!("confirming the slot: {e:?}"),
    }
}

/// A start-up failure: if the running slot is pending, marks it invalid and resets into the
/// previous one. Otherwise only logs, and the caller carries on as before.
pub fn fail(why: &str) {
    match pending() {
        Ok(true) => {
            log::error!("{why}; rolling back");
            // Returns only when ESP-IDF finds no confirmed slot to go back to, as after a USB
            // flash, which leaves the other slot with no state. The bootloader still replaces
            // a pending slot at any reset, so reset.
            match ota().map(|mut ota| ota.mark_running_slot_invalid_and_reboot()) {
                Ok(e) | Err(e) => {
                    log::error!("marking the slot invalid: {e}; resetting")
                }
            }
            crate::net::restart()
        }
        Ok(false) => log::error!("{why}; nothing pending to roll back"),
        Err(e) => log::error!("{why}; slot state: {e:?}"),
    }
}

/// What the link session needs to take an offered image in a normal boot: an app goes to the
/// spare slot, and a pack makes the device restart into an update boot. The facts come from the
/// snapshot of the running slot, which `confirm` updates, so a pending app holds an offer back
/// until it is confirmed.
pub struct Updates {
    tray: UpdateIcon,
    /// For whether the device is plugged in.
    handle: Handle,
    target: Routed<SlotTarget<EspSpare>, Handoff>,
}

impl Updates {
    pub fn new(handle: Handle) -> Updates {
        let held = match crate::fonts::facts().0 {
            Held::Header { id, .. } => Some(id),
            _ => None,
        };
        // A partition that cannot be found takes no pack: the size is 0, so every offer is too
        // large.
        let capacity = crate::locale::capacity().unwrap_or_else(|| {
            log::error!("no locale partition in the table; refusing packs");
            0
        });
        // After a few update boots in a row that got no offer, the handoff stops until a cold
        // start: a loop of restarts is not an update.
        let barred = link::update_boot::barred(crate::rtc::barren(crate::rtc::reset()));
        Updates {
            tray: UpdateIcon(handle.clone()),
            handle,
            target: Routed::new(
                SlotTarget::new(
                    EspSpare { partition: None },
                    running().ok().map(|r| r.app()),
                ),
                Handoff::new(capacity, held, barred),
            ),
        }
    }
}

impl link::Updates for Updates {
    type Target = Routed<SlotTarget<EspSpare>, Handoff>;

    fn facts(&mut self) -> Facts {
        // A slot that cannot be read counts as pending: nothing is written without knowing
        // what a rollback would return to.
        let pending = running().map_or(true, |r| r.state() == Reported::Pending);
        // Only a check-in boot of a bench build asks, and it has its own rule.
        #[cfg(feature = "bench")]
        return crate::bench_boot::facts(pending);
        // An update starts only while the device is plugged in and shows the dashboard.
        #[cfg(not(feature = "bench"))]
        Facts {
            pending,
            plugged_in: self.handle.plugged_in(),
            page_open: PAGE_OPEN.load(Ordering::Acquire),
        }
    }

    fn parts(&mut self) -> Parts<'_, Self::Target> {
        #[cfg(feature = "bench")]
        crate::bench_boot::pull_began();
        Parts {
            target: &mut self.target,
            tray: Some(&mut self.tray),
        }
    }

    #[cfg(feature = "bench")]
    fn ended(&mut self, pulled: &link::Pulled) {
        crate::bench_boot::pull_ended(pulled);
    }

    /// A pack is taken in an update boot: the flag is set and the device restarts, with nothing
    /// sent, so the add-on sees the link close and offers again to the update boot.
    fn restart(&mut self) {
        log::info!("restarting into an update boot for a locale pack");
        // Before the guard comes down and the flag is set: a crash while the pop-up draws is
        // still a crash, and leads to a normal boot.
        announce(&self.handle);
        // The restart is deliberate: the guard this boot may hold for the pack it loaded, if the
        // first frame is not drawn yet, is not a crash's.
        crate::fonts::settled();
        crate::rtc::request_update();
        crate::net::restart()
    }

    /// The `Outcome` has been flushed, or the flush failed and the add-on sees the link close.
    fn written(&mut self) {
        if let Some(p) = self.target.app.phases() {
            log::info!(
                "update written: erase {} ({} blocks, {} sectors, the longest {}), download {}, verify {}; restarting",
                show(p.erase),
                p.blocks,
                p.sectors,
                show(p.longest_erase),
                show(p.download),
                show(p.verify)
            );
        }
        log::info!(
            "link stack: {} bytes never used, to the end of a pull",
            heap::stack_left()
        );
        // The check-in loop restarts into the offer; this gives it time to, and returns if it did
        // not.
        #[cfg(feature = "bench")]
        crate::bench_boot::pull_written();
        announce(&self.handle);
        crate::net::restart()
    }
}

/// How long the UI loop has to draw the update pop-up before the restart: a page's draw may
/// be under way when it is asked for.
const RESTART_NOTICE: Duration = Duration::from_secs(3);

/// Has the UI loop say that the device restarts for an update, and gives it `RESTART_NOTICE`
/// to: the panel keeps its image through a restart, and would look alive.
fn announce(handle: &Handle) {
    // The bench's loops draw their own pages.
    if cfg!(feature = "bench") {
        return;
    }
    handle.set_restarting();
    std::thread::sleep(RESTART_NOTICE);
}

/// The tray shows the icon from the start of a download. After an image is written the icon
/// stays until the restart's first draw.
struct UpdateIcon(Handle);

impl Tray for UpdateIcon {
    fn updating(&mut self, on: bool) {
        self.0.set_updating(on);
    }
}

/// The spare app slot, through its partition: erased and written directly, each call under the
/// `ota()` lock so none races a confirmation or rollback on another thread.
///
/// `link::SlotTarget` erases a block or a sector just ahead of its writes, so the long stall of
/// erasing the whole image first is gone and no sector is erased twice. That is why this does
/// not use `esp_ota_begin` and `esp_ota_write`: they erase on their own, up front or per sector.
/// What they checked is kept (`open`), and `esp_ota_set_boot_partition` verifies the image and
/// sets the boot slot.
pub struct EspSpare {
    partition: Option<EspPartition>,
}

/// The slot an update goes to, which is the one not running.
fn spare_partition() -> *const sys::esp_partition_t {
    // SAFETY: a null argument asks for the partition after the running one. The result is
    // null or a pointer into the partition table, which lives for the whole program.
    unsafe { sys::esp_ota_get_next_update_partition(std::ptr::null()) }
}

/// What a failed OTA call means for the pull: only the image's own checks are `Verify`.
fn fault(e: &EspError) -> Fault {
    if e.code() == sys::ESP_ERR_OTA_VALIDATE_FAILED {
        Fault::Verify
    } else {
        Fault::Flash
    }
}

/// The `ota()` lock, as a `Fault` when it cannot be had.
fn locked() -> Result<MutexGuard<'static, EspOta>, Fault> {
    ota().map_err(|e| {
        log::error!("the slot's lock: {e:?}");
        Fault::Flash
    })
}

impl Spare for EspSpare {
    fn capacity(&mut self) -> Result<u32, Fault> {
        // SAFETY: the result is null or a pointer into the partition table, which is never
        // written; null is checked by `as_ref`.
        match unsafe { spare_partition().as_ref() } {
            Some(p) => Ok(p.size),
            None => {
                log::error!("no slot to update");
                Err(Fault::Flash)
            }
        }
    }

    fn open(&mut self) -> Result<(), Fault> {
        let ota = locked()?;
        // What `esp_ota_begin` refuses: an update while the running app is unconfirmed, which
        // would erase the slot it rolls back to. `link::may_start` holds the pull back already.
        match ota.get_running_slot() {
            Ok(slot) if slot.state != SlotState::Unverified => {}
            _ => {
                log::error!("the running slot is unconfirmed or unreadable; not updating");
                return Err(Fault::Flash);
            }
        }
        let label = ota.get_update_slot().map_err(|e| {
            log::error!("no slot to update: {e:?}");
            Fault::Flash
        })?;
        // SAFETY: this is the only `EspPartition` for the spare slot's label, kept in `self`
        // until `complete` or `abort`; the firmware makes none elsewhere.
        let partition = unsafe { EspPartition::new(label.label.as_str()) };
        self.partition = match partition {
            Ok(Some(p)) => Some(p),
            _ => {
                log::error!("the slot's partition is not found");
                return Err(Fault::Flash);
            }
        };
        // SAFETY: no preconditions. It clears the bootloader's record of the other slot before
        // the slot is overwritten, as `esp_ota_begin` does with rollback on.
        unsafe { sys::esp_ota_invalidate_inactive_ota_data_slot() };
        Ok(())
    }

    fn erase(&mut self, offset: u32, len: u32) -> Result<(), Fault> {
        let _lock = locked()?;
        let partition = self.partition.as_mut().ok_or(Fault::Flash)?;
        partition.erase(offset as usize, len as usize).map_err(|e| {
            log::error!("erasing the slot: {e:?}");
            Fault::Flash
        })
    }

    fn write(&mut self, offset: u32, data: &[u8]) -> Result<(), Fault> {
        let _lock = locked()?;
        let partition = self.partition.as_mut().ok_or(Fault::Flash)?;
        partition.write(offset as usize, data).map_err(|e| {
            log::error!("writing the slot: {e:?}");
            Fault::Flash
        })
    }

    fn complete(&mut self) -> Result<(), Fault> {
        let _lock = locked()?;
        // The slot is closed whether this passes or not.
        self.partition.take().ok_or(Fault::Flash)?;
        // SAFETY: `spare_partition` is null or a table entry, and the call rejects null. It
        // checks the image's structure and its appended SHA-256, then sets the boot slot: only a
        // failure of the checks is the image's.
        let set = unsafe { sys::esp_ota_set_boot_partition(spare_partition()) };
        EspError::convert(set).map_err(|e| {
            log::error!("making the image the next boot's: {e:?}");
            fault(&e)
        })
    }

    fn abort(&mut self) {
        // Nothing is open in ESP-IDF's own list: dropping the partition is all.
        self.partition = None;
    }
}
