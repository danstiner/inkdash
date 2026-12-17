//! What the device keeps in RTC memory across a restart: the update flag, the crash guard and,
//! in the bench build, the bench boot's two flags.
//!
//! RTC memory survives a software restart, a panic and a watchdog reset, not a power cycle, and
//! is not zeroed at power-on. Only plain loads and stores touch it, the initial values are never
//! loaded, and each word is read as `link` says (the rules and the layout are in
//! `link::update_boot` and `link::guard`; this module is the memory and the chip's reset reason).

use std::sync::atomic::{AtomicU32, Ordering};

use esp_idf_svc::sys;
#[cfg(feature = "bench")]
use link::bench_boot::{self, Boot};
use link::guard::{self, Reset, WORDS};
use link::update_boot::{self, FLAG};
use protocol::Id;

/// The next boot is an update boot.
#[unsafe(link_section = ".rtc_noinit")]
static UPDATE: AtomicU32 = AtomicU32::new(0);

/// The update boots in a row that ended with no offer (see `link::update_boot::barren`).
#[unsafe(link_section = ".rtc_noinit")]
static BARREN: AtomicU32 = AtomicU32::new(0);

/// The bench build's run flag: the next boot is a run boot (see `link::bench_boot`).
#[cfg(feature = "bench")]
#[unsafe(link_section = ".rtc_noinit")]
static BENCH_RUN: AtomicU32 = AtomicU32::new(0);

/// The bench build's done flag: the results of a run are still to be sent.
#[cfg(feature = "bench")]
#[unsafe(link_section = ".rtc_noinit")]
static BENCH_DONE: AtomicU32 = AtomicU32::new(0);

/// The guard's record: the id of the pack whose fonts were being loaded.
#[unsafe(link_section = ".rtc_noinit")]
static GUARD: [AtomicU32; WORDS] = [const { AtomicU32::new(0) }; WORDS];

/// How the chip came up this time.
pub fn reset() -> Reset {
    // SAFETY: `esp_reset_reason` has no preconditions.
    let reason = unsafe { sys::esp_reset_reason() };
    match reason {
        sys::esp_reset_reason_t_ESP_RST_SW
        | sys::esp_reset_reason_t_ESP_RST_PANIC
        | sys::esp_reset_reason_t_ESP_RST_INT_WDT
        | sys::esp_reset_reason_t_ESP_RST_TASK_WDT
        | sys::esp_reset_reason_t_ESP_RST_WDT
        | sys::esp_reset_reason_t_ESP_RST_DEEPSLEEP => Reset::Warm,
        // A power-on, a pin, a brown-out, a reset by USB or JTAG, or one not known.
        _ => Reset::Cold,
    }
}

/// Why the chip restarted, as one word for the log.
pub fn reset_reason() -> &'static str {
    // SAFETY: `esp_reset_reason` has no preconditions.
    match unsafe { sys::esp_reset_reason() } {
        sys::esp_reset_reason_t_ESP_RST_POWERON => "power-on",
        sys::esp_reset_reason_t_ESP_RST_EXT => "pin",
        sys::esp_reset_reason_t_ESP_RST_SW => "software",
        sys::esp_reset_reason_t_ESP_RST_PANIC => "panic",
        sys::esp_reset_reason_t_ESP_RST_INT_WDT
        | sys::esp_reset_reason_t_ESP_RST_TASK_WDT
        | sys::esp_reset_reason_t_ESP_RST_WDT => "watchdog",
        sys::esp_reset_reason_t_ESP_RST_DEEPSLEEP => "deep-sleep",
        sys::esp_reset_reason_t_ESP_RST_BROWNOUT => "brownout",
        sys::esp_reset_reason_t_ESP_RST_USB => "usb",
        sys::esp_reset_reason_t_ESP_RST_JTAG => "jtag",
        _ => "other",
    }
}

/// Reads and clears the update flag, at once, so a crash on the way to the update boot leads to a
/// normal boot. Whether this boot is an update boot.
pub fn take_update_flag(reset: Reset) -> bool {
    // A plain load and store, not a swap: RTC memory is not promised atomic read-modify-write,
    // and only the main task touches the word this early.
    let word = UPDATE.load(Ordering::Relaxed);
    UPDATE.store(0, Ordering::Relaxed);
    update_boot::requested(word, reset)
}

/// Makes the next boot an update boot.
pub fn request_update() {
    UPDATE.store(FLAG, Ordering::Relaxed);
}

/// The guard's record as it stands.
pub fn guard_words() -> [u32; WORDS] {
    std::array::from_fn(|i| GUARD[i].load(Ordering::Relaxed))
}

/// Records that the fonts of the pack `id` are about to be read. The magic goes last, so a
/// crash while the record is written leaves none.
pub fn set_guard(id: Id) {
    let words = guard::record(id);
    for (slot, word) in GUARD.iter().zip(words).skip(1) {
        slot.store(word, Ordering::Relaxed);
    }
    GUARD[0].store(words[0], Ordering::Release);
}

/// Takes the record away: the pack was loaded, or is being replaced.
pub fn clear_guard() {
    GUARD[0].store(0, Ordering::Release);
}

/// How many update boots in a row ended with no offer, as of this boot.
pub fn barren(reset: Reset) -> u8 {
    update_boot::barren(BARREN.load(Ordering::Relaxed), reset)
}

pub fn set_barren(count: u8) {
    BARREN.store(update_boot::barren_word(count), Ordering::Relaxed);
}

/// Reads both bench flags and clears them, whatever the reset, then writes the words of the boot
/// they name, for one that is no threshold of a sweep. Plain loads and stores, as with the update
/// flag. Returns which boot this is.
#[cfg(feature = "bench")]
pub fn take_bench_boot(reset: Reset) -> Boot {
    let boot = bench_boot::boot(
        BENCH_RUN.load(Ordering::Relaxed),
        BENCH_DONE.load(Ordering::Relaxed),
        reset,
    );
    set_bench_words(bench_boot::entry_words(boot, false));
    boot
}

/// Writes the run and done words, `(run, done)`: the entry words of a boot, or those a restart
/// needs for the next one.
#[cfg(feature = "bench")]
pub fn set_bench_words((run, done): (u32, u32)) {
    BENCH_RUN.store(run, Ordering::Relaxed);
    BENCH_DONE.store(done, Ordering::Relaxed);
}
