use std::sync::Arc;

use slint::fontique_012::{self, fontique};

pub const SANS: &str = "Zen Kaku Gothic Antique";
pub const SERIF: &str = "Shippori Mincho B1";

/// One font file compiled into the image.
pub struct FontFile {
    pub file: &'static str,
    pub family: &'static str,
    pub weight: u16,
    /// ISO 15924 tags of the scripts this file's family is a fallback for.
    pub scripts: &'static [[u8; 4]],
    pub bytes: &'static [u8],
}

macro_rules! latin {
    ($family:expr, $weight:expr, $file:literal) => {
        FontFile {
            file: $file,
            family: $family,
            weight: $weight,
            scripts: &[*b"Latn"],
            bytes: include_bytes!(concat!("../fonts/", $file)),
        }
    };
}

/// In fallback order. A font for another script is one more entry: no component changes.
pub static FILES: [FontFile; 6] = [
    latin!(SANS, 400, "ZenKakuGothicAntique-Regular.ttf"),
    latin!(SANS, 500, "ZenKakuGothicAntique-Medium.ttf"),
    latin!(SANS, 700, "ZenKakuGothicAntique-Bold.ttf"),
    latin!(SERIF, 500, "ShipporiMinchoB1-Medium.ttf"),
    latin!(SERIF, 700, "ShipporiMinchoB1-Bold.ttf"),
    latin!(SERIF, 800, "ShipporiMinchoB1-ExtraBold.ttf"),
];

/// The collection Slint draws text from: system fonts off, FILES registered where they lie.
pub fn collection() -> fontique::Collection {
    let mut collection = fontique::Collection::new(fontique::CollectionOptions {
        shared: false,
        system_fonts: false,
    });
    // Each family once, in FILES order.
    let mut families: Vec<(&FontFile, fontique::FamilyId)> = Vec::new();
    for file in &FILES {
        // The Arc holds the `&'static [u8]` itself: the blob points at the bytes, uncopied.
        let blob = fontique::Blob::new(Arc::new(file.bytes));
        let named = fontique::FontInfoOverride {
            family_name: Some(file.family),
            ..Default::default()
        };
        let added = collection.register_fonts(blob, Some(named));
        let id = match added.as_slice() {
            [(id, fonts)] if weights(fonts) == [file.weight] => *id,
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
    collection
}

fn weights(fonts: &[fontique::FontInfo]) -> Vec<u16> {
    fonts.iter().map(|f| f.weight().value() as u16).collect()
}

/// Gives `collection()` to Slint on this thread. Errors once Slint's platform is set.
pub fn install() -> Result<(), slint::PlatformError> {
    fontique_012::set_shared_collection(collection())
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
