//! The fonts, from the `locale` partition; the built-in Latin font when it cannot be used.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use esp_idf_svc::partition::{EspMemMapType, EspPartition};
use localepack::{Pack, Strings};
use protocol::{Held, Id, Using, Why};
use ui::fonts::{Chosen, LoadError};

use crate::rtc;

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

/// What the pack check found, made once: by the main task's `check`, or by whichever thread
/// needs it first. A thread that asks while another is checking waits for its verdict.
static VERDICT: OnceLock<Result<Pack<'static>, LoadError>> = OnceLock::new();

/// The strings of the pack the fonts came from, if they did; set by `install`.
static STRINGS: OnceLock<Option<Strings<'static>>> = OnceLock::new();

/// The device's strings for `ui::app_with`: the pack's, when `install` took its fonts, else none
/// (all English).
pub fn strings() -> Option<Strings<'static>> {
    STRINGS.get().copied().flatten()
}

/// What the partition holds, set with the verdict, and what the UI thread then drew with, set
/// when it installs the fonts: the facts the report to the add-on carries.
static HELD: OnceLock<Held> = OnceLock::new();
static USING: OnceLock<Using> = OnceLock::new();

/// This boot is an update boot.
static UPDATING: AtomicBool = AtomicBool::new(false);

/// Says this boot is an update boot: the report says `built-in(updating)` from here.
pub fn set_updating() {
    UPDATING.store(true, Ordering::Release);
}

/// The guard is up: this boot recorded a pack's id before its fonts were read, and has not yet
/// cleared it.
static GUARDING: AtomicBool = AtomicBool::new(false);

/// The first frame is drawn, or the pack was refused without a crash: the fonts did no harm, so
/// the guard comes down. It stays up for a boot that did not take it (a guarded one, which loaded
/// nothing).
pub fn settled() {
    if GUARDING.swap(false, Ordering::AcqRel) {
        rtc::clear_guard();
        log::debug!("locale pack guard cleared");
    }
}

/// What the report says of the fonts, from what is known now; it never waits. The pack check
/// runs on the main task while the panel sets up and the UI thread installs the fonts early, and
/// the link may beat either: the partition is then `Held::Checking` and the fonts
/// `Using::BuiltIn(Why::NotSettled)`.
pub fn facts() -> (Held, Using) {
    // An update boot reads nothing of the partition, and says what it is there for.
    if UPDATING.load(Ordering::Acquire) {
        return (Held::Checking, Using::BuiltIn(Why::Updating));
    }
    (
        HELD.get().copied().unwrap_or(Held::Checking),
        USING
            .get()
            .copied()
            .unwrap_or(Using::BuiltIn(Why::NotSettled)),
    )
}

fn verdict() -> &'static Result<Pack<'static>, LoadError> {
    VERDICT.get_or_init(|| {
        let bytes = match map() {
            Ok(bytes) => bytes,
            Err(why) => {
                let _ = HELD.set(Held::Empty);
                return Err(LoadError::Unmapped(why));
            }
        };
        let t = Instant::now();
        let peeked = localepack::peek(bytes);
        let checked = guarded_check(bytes, &peeked);
        let _ = HELD.set(ui::fonts::held(&peeked, &checked));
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
                    log::debug!("{}: {} bytes", e.name, e.bytes.len());
                }
            }
            Err(e) => log::debug!("locale pack refused after {ms} ms: {e}"),
        }
        checked
    })
}

/// The check of `ui::fonts`, behind the crash guard. A pack the device went down loading is not
/// read again. Any other readable header goes into the guard before the font code sees the pack,
/// and comes out when the first frame is drawn, or at once if the pack was refused, which no
/// crash can have done.
fn guarded_check(
    bytes: &'static [u8],
    peeked: &Result<localepack::Header, localepack::Error>,
) -> Result<Pack<'static>, LoadError> {
    let Ok(header) = peeked else {
        return ui::fonts::check(bytes);
    };
    let id = Id::new(header.id());
    if link::guard::guarded(rtc::guard_words(), id, rtc::reset()) {
        return Err(LoadError::Guarded);
    }
    rtc::set_guard(id);
    GUARDING.store(true, Ordering::Release);
    let checked = ui::fonts::check(bytes);
    if checked.is_err() {
        settled();
    }
    checked
}

/// Checks the pack on the calling thread, which the UI thread's later request then finds
/// done. The main task calls it while the UI thread sets up the panel on core 1, so the
/// fonts do not wait, and before Wi-Fi starts, so the check does not share core 0 with it.
pub fn check() {
    verdict();
}

/// Gives Slint the fonts of the partition's locale pack, whichever valid pack of a format read
/// here it is; if there is none, or it cannot be used, says so loudly and gives it the built-in
/// font for every style, never a mixed set. Returns which of the two it did.
pub fn install() -> Result<Chosen, slint::PlatformError> {
    let (collection, chosen) = ui::fonts::choose(verdict());
    if let Chosen::Fallback { kind, why, .. } = &chosen {
        log::error!(
            "LOCALE PACK UNUSABLE ({kind}: {why}); drawing every style in the built-in Latin \
             font. Flash the locale pack with scripts/flash.sh."
        );
    }
    ui::fonts::install_collection(collection)?;
    // Taken with the fonts or not at all.
    let taken = ui::fonts::strings_of(verdict(), &chosen);
    match taken {
        Some(strings) => log::debug!("strings: {} keys from the pack", strings.len()),
        None => log::debug!("strings: built-in English"),
    }
    let _ = STRINGS.set(taken);
    let _ = USING.set(chosen.using());
    crate::ota::facts_changed();
    Ok(chosen)
}
