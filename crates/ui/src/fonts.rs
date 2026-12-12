use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use slint::fontique_012::{self, fontique};

/// The roles the styles ask for, and the names the fonts are registered under: the name of a
/// pack entry, whatever typeface the pack puts there.
pub const SANS: &str = "sans";
pub const SERIF: &str = "serif";
/// The emoji role: the last fallback for Latin text, and the generic emoji family.
/// U+FE0F after an emoji sends its cluster here from any script; the add-on puts it there.
pub const EMOJI: &str = "emoji";

/// The families the fonts make up, sorted: the set Slint must know and nothing else.
pub const FAMILIES: [&str; 3] = [EMOJI, SANS, SERIF];

/// The scripts our families are the fallback for: Latin only, as the fonts cover Latin and
/// emoji. Fontique falls back per script, and a symbol beside Latin letters takes Latin, so each
/// family lists it.
const SCRIPTS: [[u8; 4]; 1] = [*b"Latn"];

/// The fonts the styles need, in fallback order, from files.in: a pack must hold every one.
pub const REQUIRED: [(&str, u16); 6] = {
    macro_rules! files {
        ($(($role:expr, $weight:expr, $file:literal, $advances:tt, $kern:expr, $copies:tt)),* $(,)?) => {
            [$(($role, $weight as u16)),*]
        };
    }
    include!("../files.in")
};

/// One font to register: a role at a weight, from the bytes of a font file.
pub struct Font<'a> {
    pub role: &'a str,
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
    pub role: &'static str,
    pub weight: u16,
    pub bytes: &'static [u8],
}

#[cfg(feature = "embedded-fonts")]
macro_rules! latin {
    ($role:expr, $weight:expr, $file:literal) => {
        FontFile {
            file: $file,
            role: $role,
            weight: $weight,
            // The patched file build.rs wrote.
            bytes: include_bytes!(concat!(env!("OUT_DIR"), "/", $file)),
        }
    };
}

#[cfg(feature = "embedded-fonts")]
macro_rules! files {
    ($(($role:expr, $weight:expr, $file:literal, $advances:tt, $kern:expr, $copies:tt)),* $(,)?) => {
        [$(latin!($role, $weight, $file)),*]
    };
}

/// In fallback order, from files.in. A font for another script is one more entry there.
#[cfg(feature = "embedded-fonts")]
pub static FILES: [FontFile; 6] = include!("../files.in");

/// The English locale pack `build.rs` made of FILES, which the firmware's `locale` partition
/// holds.
#[cfg(feature = "embedded-fonts")]
pub static PACK: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/locale-en.pack"));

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
        role: f.role,
        weight: f.weight,
        bytes: f.bytes,
    }))
    .expect("the compiled-in fonts register")
}

/// Why the fonts in a partition cannot be used.
#[derive(Debug, PartialEq, Eq)]
pub enum LoadError {
    /// Not a pack, or damaged, or of a format this program does not read.
    Pack(localepack::Error),
    /// A pack without a font the styles need.
    Missing { role: &'static str, weight: u16 },
    /// A font entry that is not one font of that family and weight.
    BadFont { role: String, weight: u16 },
    /// A font whose table the reader cannot read: one text drawing relies on.
    BadTable {
        role: &'static str,
        weight: u16,
        table: &'static str,
        why: String,
    },
}

impl LoadError {
    /// A short name for the report: `invalid`, `format`, `missing font` or `bad font`.
    pub fn kind(&self) -> &'static str {
        match self {
            LoadError::Pack(localepack::Error::Format(_)) => "format",
            LoadError::Pack(_) => "invalid",
            LoadError::Missing { .. } => "missing font",
            LoadError::BadFont { .. } => "bad font",
            LoadError::BadTable { .. } => "bad table",
        }
    }
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LoadError::Pack(e) => e.fmt(f),
            LoadError::Missing { role, weight } => write!(f, "no font {role} {weight}"),
            LoadError::BadFont { role, weight } => {
                write!(f, "{role} {weight} is not one font of that weight")
            }
            LoadError::BadTable {
                role,
                weight,
                table,
                why,
            } => write!(f, "{role} {weight}: table {table}: {why}"),
        }
    }
}

impl std::error::Error for LoadError {}

/// The fonts of a locale pack in a partition (it may be longer than the pack), whichever pack
/// it is, if it is valid, of a format read here and has every font the styles need. All or
/// nothing: on any error nothing is registered and the caller draws with the built-in font.
pub fn load(
    bytes: &'static [u8],
) -> Result<(fontique::Collection, localepack::Pack<'static>), LoadError> {
    let pack = localepack::parse::<sha2::Sha256>(bytes).map_err(LoadError::Pack)?;
    Ok((collection_from(&pack)?, pack))
}

/// The collection of an already checked `pack`: the fonts the styles need, or an error.
pub fn collection_from(
    pack: &localepack::Pack<'static>,
) -> Result<fontique::Collection, LoadError> {
    let mut fonts = Vec::new();
    for (role, weight) in REQUIRED {
        let bytes = pack
            .font(role, weight)
            .ok_or(LoadError::Missing { role, weight })?;
        check_tables(bytes).map_err(|(table, why)| LoadError::BadTable {
            role,
            weight,
            table,
            why,
        })?;
        fonts.push(Font {
            role,
            weight,
            bytes,
        });
    }
    collection_of(fonts)
}

/// Reads, with the font library's checked reader, the tables shaping and rendering rely on: the
/// directory, then `head`, `maxp`, `hhea`, `hmtx` and `cmap` (with each of its subtables), and the
/// outlines, `glyf` with `loca` or else `CFF`. Errors name the table; nothing is allocated but the
/// message of an error, and no input panics.
fn check_tables(bytes: &[u8]) -> Result<(), (&'static str, String)> {
    use font_tables::{FontRef, TableProvider};
    let e = |table| move |e: font_tables::ReadError| (table, e.to_string());
    let font = FontRef::new(bytes).map_err(e("directory"))?;
    let head = font.head().map_err(e("head"))?;
    let maxp = font.maxp().map_err(e("maxp"))?;
    font.hhea().map_err(e("hhea"))?;
    let hmtx = font.hmtx().map_err(e("hmtx"))?;
    // Every glyph has an advance: the last long metric covers the rest.
    if hmtx.h_metrics().is_empty() && maxp.num_glyphs() > 0 {
        return Err(("hmtx", "no horizontal metrics".to_string()));
    }
    let cmap = font.cmap().map_err(e("cmap"))?;
    for record in cmap.encoding_records() {
        record.subtable(cmap.offset_data()).map_err(e("cmap"))?;
    }
    if font
        .table_data(font_tables::types::Tag::new(b"glyf"))
        .is_some()
    {
        font.glyf().map_err(e("glyf"))?;
        let loca = font
            .loca(Some(head.index_to_loc_format() != 0))
            .map_err(e("loca"))?;
        // One offset past the last glyph, or the outlines cannot be bounded.
        if loca.get_raw(maxp.num_glyphs() as usize).is_none() {
            return Err(("loca", "shorter than the glyph count".to_string()));
        }
    } else if font
        .table_data(font_tables::types::Tag::new(b"CFF "))
        .is_some()
    {
        font.cff().map_err(e("CFF"))?;
    } else if font
        .table_data(font_tables::types::Tag::new(b"CFF2"))
        .is_some()
    {
        font.cff2().map_err(e("CFF2"))?;
    } else {
        return Err((
            "glyf",
            "no outlines: no glyf, CFF or CFF2 table".to_string(),
        ));
    }
    Ok(())
}

/// The collection of the built-in font alone, for when the locale pack cannot be used.
pub fn fallback_collection() -> fontique::Collection {
    collection_of(FAMILIES.map(|role| Font {
        role,
        weight: 500,
        bytes: FALLBACK,
    }))
    .expect("the built-in font registers")
}

/// A collection of `fonts`, system fonts off, in the order given; an error if a file is not
/// one font of its family and weight.
pub fn collection_of<'a>(
    fonts: impl IntoIterator<Item = Font<'a>>,
) -> Result<fontique::Collection, LoadError> {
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
            family_name: Some(font.role),
            ..Default::default()
        };
        let added = collection.register_fonts(blob, Some(named));
        let id = match added.as_slice() {
            [(id, fonts)] if weights(fonts) == [font.weight] => *id,
            _ => {
                return Err(LoadError::BadFont {
                    role: font.role.to_string(),
                    weight: font.weight,
                });
            }
        };
        if !families.iter().any(|(_, known)| *known == id) {
            families.push((font.role.to_string(), id));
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
    Ok(collection)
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
    /// rounded up to the next 100 kB. They are packed into the locale partition, which is 3.5 MB.
    const CEILING: usize = 1_200_000;

    #[test]
    fn the_patched_fonts_fit_their_byte_budget() {
        let total: usize = FILES.iter().map(|f| f.bytes.len()).sum();
        assert!(total <= CEILING, "{total} bytes of fonts, over {CEILING}");
    }

    fn failed<T>(result: Result<T, LoadError>) -> LoadError {
        match result {
            Err(e) => e,
            Ok(_) => panic!("loaded"),
        }
    }

    fn leaked(bytes: Vec<u8>) -> &'static [u8] {
        Box::leak(bytes.into_boxed_slice())
    }

    fn pack_of(fonts: &[localepack::Font<'_>]) -> &'static [u8] {
        leaked(localepack::pack("xx", "test", fonts, &[]).unwrap())
    }

    #[test]
    fn the_pack_loads_to_the_same_collection_as_the_files() {
        let (collection, pack) = load(PACK).expect("the pack this build made");
        assert_eq!(pack.entries().count(), FILES.len());
        assert_eq!(pack.header().tag.as_str(), "en");
        assert_eq!(registered_in(collection), registered());
    }

    #[test]
    fn any_valid_pack_with_the_fonts_loads() {
        // Another tag and build, a strings table, an entry of a kind not known here.
        let fonts: Vec<_> = FILES
            .iter()
            .map(|f| localepack::Font {
                role: f.role,
                weight: f.weight,
                bytes: f.bytes,
            })
            .collect();
        let other = leaked(localepack::pack("pt-BR", "other", &fonts, &[Some("x")]).unwrap());
        let (collection, pack) = load(other).unwrap();
        assert_eq!(pack.header().tag.as_str(), "pt-BR");
        assert_eq!(registered_in(collection), registered());
    }

    #[test]
    fn a_pack_that_cannot_be_used_is_an_error_and_never_a_panic() {
        // Nothing, erased, damaged.
        assert!(matches!(load(&[0xff; 64]), Err(LoadError::Pack(_))));
        assert!(matches!(load(&[]), Err(LoadError::Pack(_))));
        let mut bad = PACK.to_vec();
        bad[5000] ^= 1;
        let err = failed(load(leaked(bad)));
        assert_eq!(err, LoadError::Pack(localepack::Error::Hash));
        assert_eq!(err.kind(), "invalid");
        // Another format, whole.
        let mut format2 = PACK.to_vec();
        format2[40] = 2;
        let mut sha = <sha2::Sha256 as sha2::Digest>::new();
        sha2::Digest::update(&mut sha, &format2[localepack::BODY..]);
        format2[4..localepack::BODY].copy_from_slice(&sha2::Digest::finalize(sha));
        let err = failed(load(leaked(format2)));
        assert_eq!(err.kind(), "format");
        // A required font missing.
        let one = [localepack::Font {
            role: SANS,
            weight: 500,
            bytes: FALLBACK,
        }];
        let err = failed(load(pack_of(&one)));
        assert!(matches!(err, LoadError::Missing { .. }), "{err}");
        assert_eq!(err.kind(), "missing font");
    }

    #[test]
    fn a_file_that_is_not_a_font_is_an_error() {
        let fonts: Vec<_> = FILES
            .iter()
            .enumerate()
            .map(|(i, f)| localepack::Font {
                role: f.role,
                weight: f.weight,
                bytes: if i == 2 { b"not a font" } else { f.bytes },
            })
            .collect();
        // The table check meets it first.
        let err = failed(load(pack_of(&fonts)));
        assert!(
            matches!(
                &err,
                LoadError::BadTable {
                    table: "directory",
                    ..
                }
            ),
            "{err}"
        );
        // And one that is a font, but of another weight than the entry says.
        let fonts: Vec<_> = FILES
            .iter()
            .enumerate()
            .map(|(i, f)| localepack::Font {
                role: f.role,
                weight: f.weight,
                bytes: if i == 2 { FILES[3].bytes } else { f.bytes },
            })
            .collect();
        assert!(matches!(
            load(pack_of(&fonts)),
            Err(LoadError::BadFont { .. })
        ));
    }

    /// `FILES[i]`'s font with its `tag` table cut to `keep` bytes, in a pack.
    fn pack_with_cut(i: usize, tag: &[u8; 4], keep: u32) -> &'static [u8] {
        let mut bytes = FILES[i].bytes.to_vec();
        let n = u16::from_be_bytes([bytes[4], bytes[5]]) as usize;
        let rec = (0..n)
            .map(|r| 12 + 16 * r)
            .find(|&at| &bytes[at..at + 4] == tag)
            .expect("the font has the table");
        bytes[rec + 12..rec + 16].copy_from_slice(&keep.to_be_bytes());
        let fonts: Vec<_> = FILES
            .iter()
            .enumerate()
            .map(|(j, f)| localepack::Font {
                role: f.role,
                weight: f.weight,
                bytes: if j == i { &bytes } else { f.bytes },
            })
            .collect();
        pack_of(&fonts)
    }

    #[test]
    fn a_font_with_a_table_that_cannot_be_read_is_named() {
        for file in &FILES {
            check_tables(file.bytes).expect(file.file);
        }
        for tag in [b"head", b"maxp", b"hhea", b"hmtx", b"cmap"] {
            let err = failed(load(pack_with_cut(2, tag, 2)));
            let name = std::str::from_utf8(tag).unwrap();
            match &err {
                LoadError::BadTable {
                    role,
                    weight,
                    table,
                    ..
                } => assert_eq!(
                    (*role, *weight, *table),
                    (FILES[2].role, FILES[2].weight, name)
                ),
                other => panic!("{name}: {other}"),
            }
            assert_eq!(err.kind(), "bad table");
            assert!(err.to_string().contains(FILES[2].role), "{err}");
            assert!(err.to_string().contains(name), "{err}");
        }
        assert_eq!(check_tables(b"not a font").unwrap_err().0, "directory");
        assert_eq!(
            check_tables(&FILES[0].bytes[..10]).unwrap_err().0,
            "directory"
        );
    }

    #[test]
    fn the_required_fonts_are_the_files() {
        let files: Vec<(&str, u16)> = FILES.iter().map(|f| (f.role, f.weight)).collect();
        assert_eq!(files, REQUIRED);
    }

    #[test]
    fn the_fallback_has_every_family_and_the_families_list_is_right() {
        let fallback = registered_in(fallback_collection());
        let names: Vec<&str> = fallback.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, FAMILIES);
        assert!(fallback.iter().all(|(_, w)| *w == [500]));
        let mut ours: Vec<&str> = FILES.iter().map(|f| f.role).collect();
        ours.sort_unstable();
        ours.dedup();
        assert_eq!(ours, FAMILIES);
    }
}
