//! The fonts, from the `fonts` partition; the built-in ASCII font when it cannot be used.

use std::time::Instant;

use esp_idf_svc::partition::{EspMemMapType, EspPartition};

const LABEL: &str = "fonts";

/// The partition's content as memory, mapped for good.
fn map() -> Result<&'static [u8], String> {
    // SAFETY: only this function opens the partition, once, at start-up.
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

/// Gives Slint the fonts of the partition if they are the set this firmware was built for;
/// otherwise says so loudly and gives it the built-in font for every style, never a mixed or
/// mismatched set.
pub fn install() -> Result<(), slint::PlatformError> {
    let t = Instant::now();
    let loaded = map().and_then(|bytes| ui::fonts::load(bytes).map_err(|e| e.to_string()));
    match loaded {
        Ok((collection, image)) => {
            log::info!(
                "fonts: partition {LABEL}: {} fonts, {} bytes, image {:016x}, checked and installed in {} ms",
                image.len(),
                image.size(),
                image.hash(),
                t.elapsed().as_millis()
            );
            for e in image.entries() {
                log::info!("fonts: {} {}: {} bytes", e.family, e.weight, e.bytes.len());
            }
            ui::fonts::install_collection(collection)
        }
        Err(why) => {
            log::error!(
                "fonts: PARTITION UNUSABLE ({why}); drawing every style in the built-in ASCII font. \
                 Flash the fonts with scripts/flash.sh."
            );
            ui::fonts::install_collection(ui::fonts::fallback_collection())
        }
    }
}
