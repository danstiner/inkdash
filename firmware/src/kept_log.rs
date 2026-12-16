//! The log's store, kept in PSRAM across a restart.
//!
//! The logger copies each line it prints into a [`logstore::Store`] over 64 KiB of PSRAM that a
//! restart does not clear. [`open`] starts it, early in `main`, and [`push`] adds a line. A line
//! printed before `open` is not in the store, which is why `open` is the first thing `main` does
//! after installing the logger. Nothing reads the store yet except `open`'s own start-up line.
//!
//! The bytes are in ESP-IDF's PSRAM no-init segment (`SPIRAM_ALLOW_NOINIT_SEG_EXTERNAL_MEMORY`
//! in `sdkconfig.defaults`), which start-up neither zeroes nor loads. So the store is where it
//! was after a software restart, a panic or a watchdog reset. A power cycle leaves random bytes,
//! which `Store::open` finds unreadable and replaces; whether a brown-out keeps it is not
//! counted on. The segment's address is the app's flash footprint rounded up to 64 KiB (the
//! PSRAM window shares its addresses with the flash mappings), so a build whose text and read-only
//! data come to another number of such pages finds the store somewhere else and starts a new one.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};

use esp_idf_svc::sys;
use logstore::{Opened, Store};

use crate::rtc;

/// The store's size in bytes.
const SIZE: usize = 64 * 1024;

const _: () = assert!(SIZE >= logstore::MIN_BYTES && SIZE <= logstore::MAX_BYTES);

/// Opens the store over the kept bytes and logs one line saying what was found. Call it once,
/// right after the logger is installed.
///
/// # Panics
///
/// Panics if called a second time.
pub fn open() {
    // A new store's id comes from the hardware RNG, which is random enough without the radio
    // up; a kept store keeps its own id.
    // SAFETY: `esp_random` has no preconditions.
    let id = unsafe { sys::esp_random() };
    let (store, opened) = Store::open(take_bytes(), id);
    let (id, boot) = (store.id(), store.boot());
    *lock() = Some(store);
    let reason = rtc::reset_reason();
    match opened {
        Opened::Kept {
            records,
            damaged: 0,
        } => {
            log::info!(
                "log: kept {records} lines of the store {id:08x}, boot {boot}, restart: {reason}"
            );
        }
        Opened::Kept { records, damaged } => {
            log::warn!(
                "log: kept {records} lines of the store {id:08x}, dropped {damaged} damaged, boot {boot}, restart: {reason}"
            );
        }
        Opened::Fresh => {
            log::info!("log: new store {id:08x}, nothing readable was kept, restart: {reason}");
        }
    }
}

/// Adds a line to the store, at the level's number. It does nothing until [`open`] has run. The
/// lock is held only for the push, which copies the text and does not allocate.
pub fn push(level: log::Level, text: &str) {
    if let Some(store) = lock().as_mut() {
        store.push(level as u8, text);
    }
}

/// The store, once opened.
static STORE: Mutex<Option<Store<'static>>> = Mutex::new(None);

/// The store's lock. A panic while it was held leaves the store as `logstore` keeps it, always
/// readable, so the lock is taken over rather than refused: the panic's own message goes
/// through here.
fn lock() -> MutexGuard<'static, Option<Store<'static>>> {
    STORE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The store's bytes, in the PSRAM no-init segment. Nothing initialises them, and only
/// [`take_bytes`] touches them.
#[unsafe(link_section = ".ext_ram_noinit")]
static mut BYTES: [u8; SIZE] = [0; SIZE];

/// Set once the bytes are lent out.
static TAKEN: AtomicBool = AtomicBool::new(false);

/// Lends the bytes out, once.
fn take_bytes() -> &'static mut [u8] {
    assert!(
        !TAKEN.swap(true, Ordering::AcqRel),
        "the log's bytes are lent out once"
    );
    // SAFETY: `TAKEN` was clear, so this is the only reference ever made to `BYTES`, and it is
    // `'static`. The bytes hold whatever the last run or the power-on left; every `u8` pattern
    // is valid and `Store::open` reads them as untrusted. The section is NOLOAD, so the
    // initialiser above is never copied in and does not overwrite what a restart kept.
    unsafe { std::slice::from_raw_parts_mut((&raw mut BYTES).cast::<u8>(), SIZE) }
}
