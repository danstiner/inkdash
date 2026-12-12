//! The fonts, from the `locale` partition; the built-in Latin font when it cannot be used.

use std::sync::OnceLock;
use std::time::Instant;

use esp_idf_svc::partition::{EspMemMapType, EspPartition};
use localepack::Pack;
use ui::fonts::LoadError;

const LABEL: &str = "locale";

/// The partition's content as memory, mapped for good.
fn map() -> Result<&'static [u8], String> {
    // SAFETY: only this function opens the partition, once, through `PACK`.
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
    /// The partition's locale pack, by its id (the first 16 bytes of its hash).
    Pack { id: [u8; 16] },
    /// The built-in font for every style, and why the partition was not used.
    Fallback { why: String },
}

impl std::fmt::Display for Fonts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Fonts::Pack { id } => write!(f, "locale pack {}", hex(id)),
            Fonts::Fallback { why } => write!(f, "built-in fallback ({why})"),
        }
    }
}

fn hex(id: &[u8; 16]) -> String {
    id.iter().map(|b| format!("{b:02x}")).collect()
}

/// The pack in the partition, checked once, the first time fonts are installed: the check hashes
/// the whole pack, and later threads that install fonts reuse its verdict.
static PACK: OnceLock<Result<Pack<'static>, (&'static str, String)>> = OnceLock::new();

fn checked() -> &'static Result<Pack<'static>, (&'static str, String)> {
    PACK.get_or_init(|| {
        let bytes = map().map_err(|e| ("unmapped", e))?;
        let t = Instant::now();
        let pack = localepack::parse::<sha2::Sha256>(bytes).map_err(LoadError::Pack);
        let ms = t.elapsed().as_millis();
        if let Ok(pack) = &pack {
            let header = pack.header();
            log::info!(
                target: "fonts",
                "locale pack {} {} (format {}), {} entries, {} bytes, id {}, checked in {ms} ms",
                header.tag.as_str(),
                header.build.as_str(),
                header.format,
                header.count,
                pack.size(),
                &hex(&header.id())[..16]
            );
            for e in pack.entries() {
                log::debug!(target: "fonts", "{} {}: {} bytes", e.name, e.weight, e.bytes.len());
            }
        }
        pack.map_err(|e| (e.kind(), e.to_string()))
    })
}

/// Gives Slint the fonts of the partition's locale pack, whichever valid pack of a format read
/// here it is; if there is none, or it lacks a font the styles need, says so loudly and gives
/// it the built-in font for every style, never a mixed set. Returns which of the two it did.
pub fn install() -> Result<Fonts, slint::PlatformError> {
    let loaded = match checked() {
        Ok(pack) => ui::fonts::collection_from(pack)
            .map(|collection| (collection, *pack))
            .map_err(|e| (e.kind(), e.to_string())),
        Err(e) => Err(e.clone()),
    };
    match loaded {
        Ok((collection, pack)) => {
            ui::fonts::install_collection(collection)?;
            Ok(Fonts::Pack {
                id: pack.header().id(),
            })
        }
        Err((kind, why)) => {
            log::warn!(
                target: "fonts",
                "LOCALE PACK UNUSABLE ({kind}: {why}); drawing every style in the built-in Latin \
                 font. Flash the locale pack with scripts/flash.sh."
            );
            ui::fonts::install_collection(ui::fonts::fallback_collection())?;
            Ok(Fonts::Fallback { why })
        }
    }
}
