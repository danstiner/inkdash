//! The fonts, from the `fonts` partition; the built-in ASCII font when it cannot be used.

use std::sync::OnceLock;
use std::time::{Duration, Instant};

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

/// Which fonts Slint was given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fonts {
    /// The partition's image, by its hash.
    Partition { hash: u64 },
    /// The built-in font for every style, and why the partition was not used. `found` is the
    /// hash of a whole image the partition holds, when it holds one.
    Fallback { why: String, found: Option<u64> },
}

impl std::fmt::Display for Fonts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Fonts::Partition { hash } => write!(f, "partition image {hash:016x}"),
            Fonts::Fallback { why, .. } => write!(f, "built-in fallback ({why})"),
        }
    }
}

/// What `install` found, for the report to the add-on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seen {
    /// The hash of the image the partition holds, if it holds a whole one.
    pub found: Option<u64>,
    /// Whether that image is the one in use.
    pub in_use: bool,
}

/// What this firmware was built to draw with.
pub const WANTED: u64 = ui::fonts::IMAGE_HASH;

static SEEN: OnceLock<Seen> = OnceLock::new();

/// What `install` found, waiting up to `wait` for it: the link may connect first.
pub fn seen(wait: Duration) -> Option<Seen> {
    let until = Instant::now() + wait;
    loop {
        if let Some(seen) = SEEN.get() {
            return Some(*seen);
        }
        if Instant::now() >= until {
            return None;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Gives Slint the fonts of the partition if they are the set this firmware was built for;
/// otherwise says so loudly and gives it the built-in font for every style, never a mixed or
/// mismatched set. Returns which of the two it did.
pub fn install() -> Result<Fonts, slint::PlatformError> {
    let t = Instant::now();
    let loaded = map().map_err(|why| (why, None)).and_then(|bytes| {
        ui::fonts::load(bytes).map_err(|e| {
            let found = match e {
                ui::fonts::LoadError::Other { found } => Some(found),
                ui::fonts::LoadError::Image(_) => None,
            };
            (e.to_string(), found)
        })
    });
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
            ui::fonts::install_collection(collection)?;
            let _ = SEEN.set(Seen {
                found: Some(image.hash()),
                in_use: true,
            });
            Ok(Fonts::Partition { hash: image.hash() })
        }
        Err((why, found)) => {
            log::error!(
                "fonts: PARTITION UNUSABLE ({why}); drawing every style in the built-in ASCII font. \
                 Flash the fonts with scripts/flash.sh."
            );
            ui::fonts::install_collection(ui::fonts::fallback_collection())?;
            let _ = SEEN.set(Seen {
                found,
                in_use: false,
            });
            Ok(Fonts::Fallback { why, found })
        }
    }
}
