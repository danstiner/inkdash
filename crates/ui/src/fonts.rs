use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use slint::fontique_012::{self, fontique};

pub const SANS: &str = "Zen Kaku Gothic Antique";
pub const SERIF: &str = "Shippori Mincho B1";
/// The emoji family: the last fallback for Latin text, and the generic emoji family.
/// U+FE0F after an emoji sends its cluster here from any script; the add-on puts it there.
pub const EMOJI: &str = "Noto Emoji";

include!(concat!(env!("OUT_DIR"), "/fonts_hash.rs"));

/// The families the fonts make up, sorted: the set Slint must know and nothing else.
pub const FAMILIES: [&str; 3] = [EMOJI, SERIF, SANS];

/// The scripts our families are the fallback for: Latin only, as the fonts cover Latin and
/// emoji. Fontique falls back per script, and a symbol beside Latin letters takes Latin, so each
/// family lists it.
const SCRIPTS: [[u8; 4]; 1] = [*b"Latn"];

/// One font to register: a family at a weight, from the bytes of a font file.
pub struct Font<'a> {
    pub family: &'a str,
    pub weight: u16,
    pub bytes: &'static [u8],
}

/// The built-in fallback: the patched Zen Kaku Gothic Antique Medium, which is already cut to
/// Latin. It is registered under every family, so every style draws in it.
static FALLBACK: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/ZenKakuGothicAntique-Medium.ttf"));

/// One font file compiled into the program.
#[cfg(feature = "embedded-fonts")]
pub struct FontFile {
    pub file: &'static str,
    pub family: &'static str,
    pub weight: u16,
    pub bytes: &'static [u8],
}

#[cfg(feature = "embedded-fonts")]
macro_rules! latin {
    ($family:expr, $weight:expr, $file:literal) => {
        FontFile {
            file: $file,
            family: $family,
            weight: $weight,
            // The patched file build.rs wrote.
            bytes: include_bytes!(concat!(env!("OUT_DIR"), "/", $file)),
        }
    };
}

#[cfg(feature = "embedded-fonts")]
macro_rules! files {
    ($(($family:expr, $weight:expr, $file:literal, $advances:tt, $kern:expr, $copies:tt)),* $(,)?) => {
        [$(latin!($family, $weight, $file)),*]
    };
}

/// In fallback order, from files.in. A font for another script is one more entry there.
#[cfg(feature = "embedded-fonts")]
pub static FILES: [FontFile; 6] = include!("../files.in");

/// The image `build.rs` made of FILES, which the firmware's fonts partition holds.
#[cfg(feature = "embedded-fonts")]
pub static IMAGE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/fonts.img"));

static BUILDS: AtomicUsize = AtomicUsize::new(0);

/// How many collections `build` has made, for tests.
#[doc(hidden)]
pub fn builds() -> usize {
    BUILDS.load(Ordering::Relaxed)
}

/// The collection Slint draws text from: system fonts off, the compiled-in files registered
/// where they lie.
#[cfg(feature = "embedded-fonts")]
pub fn collection() -> fontique::Collection {
    collection_of(FILES.iter().map(|f| Font {
        family: f.family,
        weight: f.weight,
        bytes: f.bytes,
    }))
}

/// Why the fonts in a partition cannot be used.
#[derive(Debug)]
pub enum LoadError {
    /// Not an image, or damaged.
    Image(fontimage::Error),
    /// A whole image, but not the one this program was built with.
    Other { found: u64 },
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LoadError::Image(e) => e.fmt(f),
            LoadError::Other { found } => write!(
                f,
                "image {found:016x} is not the one this firmware needs, {IMAGE_HASH:016x}"
            ),
        }
    }
}

impl std::error::Error for LoadError {}

/// The fonts of an image in a partition (it may be longer than the image), if it is the one
/// this program was built with: the same hash, over the whole content.
pub fn load(
    bytes: &'static [u8],
) -> Result<(fontique::Collection, fontimage::Image<'static>), LoadError> {
    let image = fontimage::parse(bytes).map_err(LoadError::Image)?;
    if image.hash() != IMAGE_HASH {
        return Err(LoadError::Other {
            found: image.hash(),
        });
    }
    let collection = collection_of(image.entries().map(|e| Font {
        family: e.family,
        weight: e.weight,
        bytes: e.bytes,
    }));
    Ok((collection, image))
}

/// The collection of the built-in font alone, for when the fonts partition cannot be used.
pub fn fallback_collection() -> fontique::Collection {
    collection_of(FAMILIES.map(|family| Font {
        family,
        weight: 500,
        bytes: FALLBACK,
    }))
}

/// A collection of `fonts`, system fonts off, in the order given.
pub fn collection_of<'a>(fonts: impl IntoIterator<Item = Font<'a>>) -> fontique::Collection {
    BUILDS.fetch_add(1, Ordering::Relaxed);
    let mut collection = fontique::Collection::new(fontique::CollectionOptions {
        shared: false,
        system_fonts: false,
    });
    // Each family once, in the order given.
    let mut families: Vec<(String, fontique::FamilyId)> = Vec::new();
    for font in fonts {
        // The Arc holds the `&'static [u8]` itself: the blob points at the bytes, uncopied.
        let blob = fontique::Blob::new(Arc::new(font.bytes));
        let named = fontique::FontInfoOverride {
            family_name: Some(font.family),
            ..Default::default()
        };
        let added = collection.register_fonts(blob, Some(named));
        let id = match added.as_slice() {
            [(id, fonts)] if weights(fonts) == [font.weight] => *id,
            _ => panic!("{}: not one font of weight {}", font.family, font.weight),
        };
        if !families.iter().any(|(_, known)| *known == id) {
            families.push((font.family.to_string(), id));
        }
    }

    for tag in SCRIPTS {
        collection.append_fallbacks(
            fontique::FallbackKey::new(fontique::Script::from_bytes(tag), None),
            families.iter().map(|(_, id)| *id),
        );
    }

    // Text that names no family is still ours.
    let family = |name| families.iter().filter(move |(f, _)| f == name);
    for (generic, name) in [
        (fontique::GenericFamily::SansSerif, SANS),
        (fontique::GenericFamily::SystemUi, SANS),
        (fontique::GenericFamily::Serif, SERIF),
    ] {
        collection.set_generic_families(generic, family(name).map(|(_, id)| *id));
    }
    // Parley sends a cluster with emoji presentation (U+FE0F) here from any script.
    collection.set_generic_families(
        fontique::GenericFamily::Emoji,
        family(EMOJI).map(|(_, id)| *id),
    );
    collection
}

fn weights(fonts: &[fontique::FontInfo]) -> Vec<u16> {
    fonts.iter().map(|f| f.weight().value() as u16).collect()
}

/// Gives `collection()` to Slint on this thread. Errors once Slint's platform is set.
#[cfg(feature = "embedded-fonts")]
pub fn install() -> Result<(), slint::PlatformError> {
    install_collection(collection())
}

/// Gives `collection` to Slint on this thread. Errors once Slint's platform is set.
pub fn install_collection(collection: fontique::Collection) -> Result<(), slint::PlatformError> {
    fontique_012::set_shared_collection(collection)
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
#[cfg(feature = "embedded-fonts")]
pub fn registered() -> Vec<(String, Vec<u16>)> {
    registered_in(collection())
}

/// (family, weights) of `collection`, sorted.
pub fn registered_in(mut collection: fontique::Collection) -> Vec<(String, Vec<u16>)> {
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

#[cfg(all(test, feature = "embedded-fonts"))]
mod tests {
    use super::*;

    /// What the patched fonts may add up to, in bytes: the size with the emoji font (1,176,224),
    /// rounded up to the next 100 kB. They are packed into the fonts partition, which is 3.5 MB.
    const CEILING: usize = 1_200_000;

    #[test]
    fn the_patched_fonts_fit_their_byte_budget() {
        let total: usize = FILES.iter().map(|f| f.bytes.len()).sum();
        assert!(total <= CEILING, "{total} bytes of fonts, over {CEILING}");
    }

    #[test]
    fn the_image_loads_to_the_same_collection_as_the_files() {
        let (collection, image) = load(IMAGE).expect("the image this build made");
        assert_eq!(image.len(), FILES.len());
        assert_eq!(registered_in(collection), registered());
    }

    #[test]
    fn another_image_is_refused() {
        let other: &'static [u8] = Box::leak(
            fontimage::pack(&[fontimage::Font {
                family: SANS,
                weight: 500,
                bytes: FALLBACK,
            }])
            .into_boxed_slice(),
        );
        assert!(matches!(load(other), Err(LoadError::Other { .. })));
        assert!(matches!(load(&[0xff; 64]), Err(LoadError::Image(_))));
    }

    #[test]
    fn the_fallback_has_every_family_and_the_families_list_is_right() {
        let fallback = registered_in(fallback_collection());
        let names: Vec<&str> = fallback.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, FAMILIES);
        assert!(fallback.iter().all(|(_, w)| *w == [500]));
        let mut ours: Vec<&str> = FILES.iter().map(|f| f.family).collect();
        ours.sort_unstable();
        ours.dedup();
        assert_eq!(ours, FAMILIES);
    }
}
