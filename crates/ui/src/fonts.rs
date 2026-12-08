use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use slint::fontique_012::{self, fontique};

pub const SANS: &str = "Zen Kaku Gothic Antique";
pub const SERIF: &str = "Shippori Mincho B1";
/// The emoji family: the last fallback in every script, and the generic emoji family.
pub const EMOJI: &str = "Noto Emoji";

/// One font file compiled into the image.
pub struct FontFile {
    pub file: &'static str,
    pub family: &'static str,
    pub weight: u16,
    /// ISO 15924 tags of the scripts this file's family is a fallback for.
    pub scripts: &'static [[u8; 4]],
    pub bytes: &'static [u8],
}

/// The scripts our families are the fallback for. Fontique falls back per script, and a symbol
/// beside Greek or Cyrillic takes that script, so each lists every family.
const SCRIPTS: &[[u8; 4]] = &[*b"Latn", *b"Grek", *b"Cyrl"];

macro_rules! latin {
    ($family:expr, $weight:expr, $file:literal) => {
        FontFile {
            file: $file,
            family: $family,
            weight: $weight,
            scripts: SCRIPTS,
            // The patched file build.rs wrote.
            bytes: include_bytes!(concat!(env!("OUT_DIR"), "/", $file)),
        }
    };
}

macro_rules! files {
    ($(($family:expr, $weight:expr, $file:literal, $advances:tt, $kern:expr, $copies:tt)),* $(,)?) => {
        [$(latin!($family, $weight, $file)),*]
    };
}

/// In fallback order, from files.in. A font for another script is one more entry there.
pub static FILES: [FontFile; 6] = include!("../files.in");

impl FontFile {
    /// Whether this file has a glyph for `c`.
    pub fn covers(&self, c: char) -> bool {
        let at = FILES.iter().position(|f| std::ptr::eq(f, self));
        at.and_then(|k| first().maps[k].charmap(self.bytes))
            .is_some_and(|map| map.map(c).is_some())
    }
}

/// Whether any file in FILES has a glyph for `c`.
pub fn covers(c: char) -> bool {
    FILES.iter().any(|f| f.covers(c))
}

/// Whether `c` is only in the emoji font: a text font's glyph for it wins, so it is not emoji.
pub fn is_emoji(c: char) -> bool {
    let owners: Vec<&str> = FILES
        .iter()
        .filter(|f| f.covers(c))
        .map(|f| f.family)
        .collect();
    !owners.is_empty() && owners.iter().all(|&family| family == EMOJI)
}

/// The collection Slint draws text from: system fonts off, FILES registered where they lie.
pub fn collection() -> fontique::Collection {
    build().0
}

/// The first build: its character maps stay for `covers`, its collection waits for `install`.
struct First {
    maps: Vec<fontique::CharmapIndex>,
    spare: Mutex<Option<fontique::Collection>>,
}

static FIRST: OnceLock<First> = OnceLock::new();
static BUILDS: AtomicUsize = AtomicUsize::new(0);

fn first() -> &'static First {
    FIRST.get_or_init(|| {
        let (collection, maps) = build();
        First {
            maps,
            spare: Mutex::new(Some(collection)),
        }
    })
}

/// How many collections `build` has made, for tests.
#[doc(hidden)]
pub fn builds() -> usize {
    BUILDS.load(Ordering::Relaxed)
}

/// The collection, and each file's character map, in FILES order.
fn build() -> (fontique::Collection, Vec<fontique::CharmapIndex>) {
    BUILDS.fetch_add(1, Ordering::Relaxed);
    let mut collection = fontique::Collection::new(fontique::CollectionOptions {
        shared: false,
        system_fonts: false,
    });
    // Each family once, in FILES order.
    let mut families: Vec<(&FontFile, fontique::FamilyId)> = Vec::new();
    let mut maps = Vec::new();
    for file in &FILES {
        // The Arc holds the `&'static [u8]` itself: the blob points at the bytes, uncopied.
        let blob = fontique::Blob::new(Arc::new(file.bytes));
        let named = fontique::FontInfoOverride {
            family_name: Some(file.family),
            ..Default::default()
        };
        let added = collection.register_fonts(blob, Some(named));
        let id = match added.as_slice() {
            [(id, fonts)] if weights(fonts) == [file.weight] => {
                maps.push(fonts[0].charmap_index());
                *id
            }
            _ => panic!("{}: not one font of weight {}", file.file, file.weight),
        };
        match families.iter().find(|(_, known)| *known == id) {
            None => families.push((file, id)),
            Some((first, _)) => debug_assert!(
                first.scripts == file.scripts,
                "{}: scripts differ within {}",
                file.file,
                file.family
            ),
        }
    }

    let mut scripts: Vec<[u8; 4]> = Vec::new();
    for tag in families.iter().flat_map(|(file, _)| file.scripts) {
        if !scripts.contains(tag) {
            scripts.push(*tag);
        }
    }
    for tag in scripts {
        let covering = families
            .iter()
            .filter(|(file, _)| file.scripts.contains(&tag));
        collection.append_fallbacks(
            fontique::FallbackKey::new(fontique::Script::from_bytes(tag), None),
            covering.map(|(_, id)| *id),
        );
    }

    // Text that names no family is still ours.
    let family = |name| families.iter().filter(move |(file, _)| file.family == name);
    for (generic, name) in [
        (fontique::GenericFamily::SansSerif, SANS),
        (fontique::GenericFamily::SystemUi, SANS),
        (fontique::GenericFamily::Serif, SERIF),
    ] {
        collection.set_generic_families(generic, family(name).map(|(_, id)| *id));
    }
    // Parley sends only clusters with emoji presentation here; the rest go by script.
    collection.set_generic_families(
        fontique::GenericFamily::Emoji,
        family(EMOJI).map(|(_, id)| *id),
    );
    (collection, maps)
}

fn weights(fonts: &[fontique::FontInfo]) -> Vec<u16> {
    fonts.iter().map(|f| f.weight().value() as u16).collect()
}

/// Gives `collection()` to Slint on this thread. Errors once Slint's platform is set.
pub fn install() -> Result<(), slint::PlatformError> {
    let spare = first().spare.lock().unwrap().take();
    fontique_012::set_shared_collection(spare.unwrap_or_else(collection))
}

/// The families Slint can draw from on this thread, sorted. Needs the platform set.
pub fn families() -> Vec<String> {
    let mut names: Vec<String> = fontique_012::shared_collection()
        .family_names()
        .map(str::to_string)
        .collect();
    names.sort_unstable();
    names
}

/// (family, weights) of `collection()`, sorted.
pub fn registered() -> Vec<(String, Vec<u16>)> {
    let mut collection = collection();
    let mut names: Vec<String> = collection.family_names().map(str::to_string).collect();
    names.sort_unstable();
    names
        .into_iter()
        .map(|name| {
            let mut weights = collection
                .family_by_name(&name)
                .map_or_else(Vec::new, |family| weights(family.fonts()));
            weights.sort_unstable();
            (name, weights)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{FILES, builds, covers};

    /// What the patched fonts may add up to, in bytes: the size with the emoji font (1,371,060),
    /// rounded up to the next 100 kB. They are embedded in the app image, which has a 7 MB slot.
    const CEILING: usize = 1_400_000;

    #[test]
    fn the_patched_fonts_fit_their_byte_budget() {
        let total: usize = FILES.iter().map(|f| f.bytes.len()).sum();
        assert!(total <= CEILING, "{total} bytes of fonts, over {CEILING}");
    }

    // Nothing else in this unit binary builds a collection, so the count is exactly 1.
    #[test]
    fn covers_needs_no_install() {
        assert!(covers('e') && !covers('\u{e000}'));
        assert!(covers('\u{e9}'));
        assert_eq!(builds(), 1);
    }
}
