//! The running slot and its version, and the confirmation that lets the bootloader keep it.
//!
//! The bootloader replaces a pending slot only at a reset, so a start-up that fails calls
//! `fail`, and one that hangs is caught by `watch`. No task watchdog panics for this: a long
//! render or flash write could trip it in the product, and the window below bounds a hang.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use esp_idf_svc::hal::reset;
use esp_idf_svc::ota::{EspOta, SlotState};
use esp_idf_svc::systime::EspSystemTime;
use link::confirm::{Decision, Seen, decide};

/// How long after boot a pending app has to show its first frame and, if the device can reach
/// the add-on, receive the add-on's first state. Past it the slot is marked invalid and the
/// device resets into the previous one. Five minutes covers a slow Wi-Fi join and the add-on's
/// restart; shorter risks rolling back a good update, longer leaves a bad one running.
const WINDOW: Duration = Duration::from_secs(5 * 60);
/// How often `watch` looks.
const POLL: Duration = Duration::from_millis(500);
const WATCH_STACK: usize = 8 * 1024;

static FIRST_FRAME: AtomicBool = AtomicBool::new(false);
static ADD_ON_STATE: AtomicBool = AtomicBool::new(false);

/// Logs the running slot's label and the app's version, and the slot a rollback left behind.
/// Each query is logged on its own, so one failure does not hide the others.
pub fn log_running() {
    let ota = match EspOta::new() {
        Ok(ota) => ota,
        Err(e) => return log::error!("ota: {e:?}"),
    };
    match ota.get_running_slot() {
        Ok(slot) => {
            log::info!(
                "app: {}",
                slot.firmware
                    .as_ref()
                    .map_or("unknown", |f| f.version.as_str())
            );
            log::info!("ota: running from {}", slot.label);
        }
        Err(e) => log::error!("ota: running slot: {e:?}"),
    }
    match ota.get_last_invalid_slot() {
        Ok(Some(invalid)) => {
            log::warn!("ota: {} was rolled back or never confirmed", invalid.label);
        }
        Ok(None) => {}
        Err(e) => log::error!("ota: last invalid slot: {e:?}"),
    }
}

/// The first frame is drawn.
pub fn first_frame() {
    FIRST_FRAME.store(true, Ordering::Release);
}

/// The first state arrived from the add-on.
pub fn add_on_state() {
    ADD_ON_STATE.store(true, Ordering::Release);
}

/// Whether the running slot awaits confirmation.
fn pending() -> Result<bool, esp_idf_svc::sys::EspError> {
    Ok(EspOta::new()?.get_running_slot()?.state == SlotState::Unverified)
}

/// Confirms or rolls back once `decide` says so. `networked`: the device has the settings to
/// reach the add-on. Ends when the slot is decided; a slot that is not pending ends it at once.
pub fn watch(networked: bool) -> std::io::Result<()> {
    let pending = pending().unwrap_or_else(|e| {
        log::error!("ota: {e:?}");
        false
    });
    std::thread::Builder::new()
        .name("ota".into())
        .stack_size(WATCH_STACK)
        .spawn(move || {
            loop {
                let seen = Seen {
                    first_frame: FIRST_FRAME.load(Ordering::Acquire),
                    add_on_state: ADD_ON_STATE.load(Ordering::Acquire),
                };
                match decide(pending, networked, seen, EspSystemTime.now(), WINDOW) {
                    Decision::Wait => std::thread::sleep(POLL),
                    Decision::Confirm => return confirm(),
                    Decision::Rollback => {
                        return fail(&format!(
                            "no {} within {} s of boot",
                            if seen.first_frame {
                                "state from the add-on"
                            } else {
                                "first frame"
                            },
                            WINDOW.as_secs()
                        ));
                    }
                }
            }
        })?;
    Ok(())
}

/// Tells the bootloader this start is healthy. A slot that was written by an update and is
/// not confirmed before the next reset is replaced by the previous one.
pub fn confirm() {
    let result = EspOta::new().and_then(|mut ota| {
        Ok(match ota.get_running_slot()?.state {
            SlotState::Unverified => {
                ota.mark_running_slot_valid()?;
                "marked valid"
            }
            SlotState::Valid => "valid already",
            // A USB flash erases otadata: nothing is tracked, so nothing can roll back.
            _ => "no rollback state",
        })
    });
    match result {
        Ok(what) => log::info!("ota: {what}"),
        Err(e) => log::error!("ota: {e:?}"),
    }
}

/// A start-up failure: if the running slot is pending, marks it invalid and resets into the
/// previous one. Otherwise only logs, and the caller carries on as before.
pub fn fail(why: &str) {
    match pending() {
        Ok(true) => {
            log::error!("ota: {why}; rolling back");
            // Returns only when ESP-IDF finds no confirmed slot to go back to, as after a USB
            // flash, which leaves the other slot with no state. The bootloader still replaces
            // a pending slot at any reset, so reset.
            match EspOta::new().map(|mut ota| ota.mark_running_slot_invalid_and_reboot()) {
                Ok(e) | Err(e) => log::error!("ota: marking the slot invalid: {e}; resetting"),
            }
            reset::restart()
        }
        Ok(false) => log::error!("ota: {why}; nothing pending to roll back"),
        Err(e) => log::error!("ota: {why}; slot state: {e:?}"),
    }
}
