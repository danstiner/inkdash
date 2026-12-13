//! The fonts, from the `locale` partition; the built-in Latin font when it cannot be used.

use std::sync::OnceLock;
use std::time::Instant;

use esp_idf_svc::hal::cpu::Core;
use esp_idf_svc::hal::task::thread::ThreadSpawnConfiguration;
use esp_idf_svc::partition::{EspMemMapType, EspPartition};
use esp_idf_svc::sys;
use localepack::{Pack, Strings};
use ui::fonts::{Chosen, LoadError};

const LABEL: &str = "locale";

/// The partition's content as memory, mapped for good.
fn map() -> Result<&'static [u8], String> {
    // SAFETY: only this function opens the partition, once, through `VERDICT`.
    let partition = unsafe { EspPartition::new(LABEL) }.map_err(|e| format!("{e:?}"))?;
    let Some(partition) = partition else {
        return Err(format!("no partition named {LABEL}"));
    };
    // The mapping borrows the partition and unmaps when dropped; both stay for the program's life.
    let partition = Box::leak(Box::new(partition));
    let size = partition.size();
    // SAFETY: the mapping is read-only flash, leaked below so it is never unmapped, and nothing
    // writes the partition while the program runs.
    let mapped = unsafe { partition.mmap(0, size, EspMemMapType::Data) }
        .map_err(|e| format!("mapping {size} bytes: {e:?}"))?;
    let start = mapped.start();
    std::mem::forget(mapped);
    // SAFETY: `size` bytes are mapped at `start` and stay mapped, as above.
    Ok(unsafe { std::slice::from_raw_parts(start as *const u8, size) })
}

/// What the pack check found, made once: by the thread `start_check` spawns, or by whichever
/// thread needs it first. A thread that asks while another is checking waits for its verdict.
static VERDICT: OnceLock<Result<Pack<'static>, LoadError>> = OnceLock::new();

/// The stack of the checking thread: the hash, the font reader and the error text.
const CHECK_STACK: usize = 6 * 1024;

/// The strings of the pack the fonts came from, if they did; set by `install`.
static STRINGS: OnceLock<Option<Strings<'static>>> = OnceLock::new();

/// The device's strings for `ui::app_with`: the pack's, when `install` took its fonts, else none
/// (all English).
pub fn strings() -> Option<Strings<'static>> {
    STRINGS.get().copied().flatten()
}

fn verdict() -> &'static Result<Pack<'static>, LoadError> {
    VERDICT.get_or_init(|| {
        let bytes = map().map_err(LoadError::Unmapped)?;
        let t = Instant::now();
        let checked = ui::fonts::check(bytes);
        let ms = t.elapsed().as_millis();
        match &checked {
            Ok(pack) => {
                let header = pack.header();
                log::info!(
                    "locale pack {} {} (format {}), {} entries, {} bytes, id {}, checked in {ms} ms",
                    header.tag.as_str(),
                    header.build.as_str(),
                    header.format,
                    header.count,
                    pack.size(),
                    header.id()[..8].iter().map(|b| format!("{b:02x}")).collect::<String>()
                );
                for e in pack.entries() {
                    log::debug!("{} {}: {} bytes", e.name, e.weight, e.bytes.len());
                }
            }
            Err(e) => log::debug!("locale pack refused after {ms} ms: {e}"),
        }
        checked
    })
}

/// Starts checking the pack on core 0, apart from the UI's core, so the panel's setup on core 1
/// does not wait for it.
///
/// The thread drops its own priority to 0, which it shares with only the idle task. Everything
/// else on core 0 is above it and preempts it at once: the main task (priority 1 before it
/// becomes the I/O thread at 24), the rails' timing, Wi-Fi and the touch and sensor reads. The
/// UI thread waits for its verdict only when it first needs fonts.
pub fn start_check() -> std::io::Result<()> {
    ThreadSpawnConfiguration {
        pin_to_core: Some(Core::Core0),
        ..Default::default()
    }
    .set()
    .map_err(std::io::Error::other)?;
    let spawned = std::thread::Builder::new()
        .name("locale-check".into())
        .stack_size(CHECK_STACK)
        .spawn(|| {
            // SAFETY: a null handle names the calling task, and 0 is a valid priority.
            unsafe { sys::vTaskPrioritySet(std::ptr::null_mut(), 0) };
            verdict();
            // SAFETY: a null handle names the calling task.
            let free = unsafe { sys::uxTaskGetStackHighWaterMark(std::ptr::null_mut()) } as usize;
            log::info!(
                "locale check stack: {} of {CHECK_STACK} bytes used",
                CHECK_STACK.saturating_sub(free)
            );
        });
    // Threads made later are not pinned.
    ThreadSpawnConfiguration::default()
        .set()
        .map_err(std::io::Error::other)?;
    spawned.map(drop)
}

/// Gives Slint the fonts of the partition's locale pack, whichever valid pack of a format read
/// here it is; if there is none, or it cannot be used, says so loudly and gives it the built-in
/// font for every style, never a mixed set. Returns which of the two it did.
pub fn install() -> Result<Chosen, slint::PlatformError> {
    let (collection, chosen) = ui::fonts::choose(verdict());
    if let Chosen::Fallback { kind, why } = &chosen {
        log::error!(
            "LOCALE PACK UNUSABLE ({kind}: {why}); drawing every style in the built-in Latin \
             font. Flash the locale pack with scripts/flash.sh."
        );
    }
    ui::fonts::install_collection(collection)?;
    // Taken with the fonts or not at all; set once, read when the app is made.
    let taken = ui::fonts::strings_of(verdict(), &chosen);
    match taken {
        Some(strings) => log::debug!("strings: {} keys from the pack", strings.len()),
        None => log::debug!("strings: built-in English"),
    }
    let _ = STRINGS.set(taken);
    Ok(chosen)
}
