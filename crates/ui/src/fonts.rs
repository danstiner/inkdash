use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use protocol::{Held, Id, Invalid, Tag, Using, Why};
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
/// Each is (the entry's name, `<role>-<weight>`; the family; the weight).
pub const REQUIRED: [(&str, &str, u16); 6] = {
    macro_rules! files {
        ($(($role:expr, $weight:expr, $file:literal, $advances:tt, $kern:expr, $copies:tt)),* $(,)?) => {
            [$((concat!($role, "-", $weight), $role, $weight as u16)),*]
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
    /// The pack entry's name, `<role>-<weight>`.
    pub name: &'static str,
    pub role: &'static str,
    pub weight: u16,
    pub bytes: &'static [u8],
}

#[cfg(feature = "embedded-fonts")]
macro_rules! latin {
    ($role:expr, $weight:expr, $file:literal) => {
        FontFile {
            file: $file,
            name: concat!($role, "-", $weight),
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
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoadError {
    /// The partition could not be read at all.
    Unmapped(String),
    /// Not a pack, or damaged, or of a format this program does not read.
    Pack(localepack::Error),
    /// A pack without a font the styles need, by its entry's name.
    Missing { name: &'static str },
    /// A font entry that is not one font file.
    BadFont { role: String, weight: u16 },
    /// A font whose table the reader cannot read: one text drawing relies on.
    BadTable {
        role: &'static str,
        weight: u16,
        table: &'static str,
        why: String,
    },
    /// The device went down while it was loading this pack's fonts, so it is not loaded again
    /// (see `link::guard`).
    Guarded,
}

impl LoadError {
    /// A short name for the report: `unmapped`, `invalid`, `format`, `missing font`, `bad font`,
    /// `bad table` or `guard`.
    pub fn kind(&self) -> &'static str {
        match self {
            LoadError::Unmapped(_) => "unmapped",
            LoadError::Pack(localepack::Error::Format(_)) => "format",
            LoadError::Pack(_) => "invalid",
            LoadError::Missing { .. } => "missing font",
            LoadError::BadFont { .. } => "bad font",
            LoadError::BadTable { .. } => "bad table",
            LoadError::Guarded => "guard",
        }
    }

    /// Why the built-in font is drawn instead, in the report's words. A partition that is not
    /// a pack, or is damaged, is "no pack": the report's `locale` says which.
    pub fn reason(&self) -> Why {
        match self {
            LoadError::Unmapped(_) => Why::NoPack,
            LoadError::Pack(localepack::Error::Format(_)) => Why::Format,
            LoadError::Pack(_) => Why::NoPack,
            LoadError::Missing { .. } => Why::MissingFont,
            LoadError::BadFont { .. } | LoadError::BadTable { .. } => Why::BadFont,
            LoadError::Guarded => Why::Guard,
        }
    }
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LoadError::Unmapped(why) => f.write_str(why),
            LoadError::Pack(e) => e.fmt(f),
            LoadError::Missing { name } => write!(f, "no font {name}"),
            LoadError::BadFont { role, weight } => {
                write!(f, "{role} {weight} is not one font")
            }
            LoadError::BadTable {
                role,
                weight,
                table,
                why,
            } => write!(f, "{role} {weight}: table {table}: {why}"),
            LoadError::Guarded => f.write_str("the device went down while loading this pack"),
        }
    }
}

impl std::error::Error for LoadError {}

/// The pack in a partition (it may be longer than the pack), whichever pack it is, if it is
/// valid, of a format read here and holds every font the styles need, each with tables the
/// reader can read. This is the slow part (it hashes the whole pack), so a caller may run it
/// on any thread, apart from the one that draws.
pub fn check(bytes: &'static [u8]) -> Result<localepack::Pack<'static>, LoadError> {
    let pack = localepack::parse(bytes).map_err(LoadError::Pack)?;
    for (name, role, weight) in REQUIRED {
        let bytes = pack.font(name).ok_or(LoadError::Missing { name })?;
        check_tables(bytes).map_err(|(table, why)| LoadError::BadTable {
            role,
            weight,
            table,
            why,
        })?;
    }
    Ok(pack)
}

/// The fonts of a locale pack in a partition: [`check`], then the collection.
pub fn load(
    bytes: &'static [u8],
) -> Result<(fontique::Collection, localepack::Pack<'static>), LoadError> {
    let pack = check(bytes)?;
    Ok((collection_from(&pack)?, pack))
}

/// The collection of a pack [`check`] accepted: the fonts the styles need, each registered at
/// its family and weight, the slot the styles ask for. Any other entry is skipped, so a later
/// pack of this format may add fonts.
pub fn collection_from(
    pack: &localepack::Pack<'static>,
) -> Result<fontique::Collection, LoadError> {
    let mut fonts = Vec::new();
    for (name, role, weight) in REQUIRED {
        let bytes = pack.font(name).ok_or(LoadError::Missing { name })?;
        fonts.push(Font {
            role,
            weight,
            bytes,
        });
    }
    collection_of(fonts)
}

/// Which fonts the program draws with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Chosen {
    /// The partition's locale pack, by its id (the first 16 bytes of its hash).
    Pack { id: [u8; 16] },
    /// The built-in font for every style, and why the partition was not used.
    Fallback {
        kind: &'static str,
        why: String,
        reason: Why,
    },
}

impl Chosen {
    /// What the device tells the add-on it draws with.
    pub fn using(&self) -> Using {
        match self {
            Chosen::Pack { .. } => Using::Pack,
            Chosen::Fallback { reason, .. } => Using::BuiltIn(*reason),
        }
    }
}

/// What the partition holds, as the check found it: nothing, why it is damaged, or the
/// header of a pack that may still be unusable (a format not read here, a missing font).
/// `peeked` is the header read from the partition's bytes before the check, and the header
/// reported is that one, so it is the same read the check began with. `peeked` is an error only
/// where the check could not have got past the header either.
pub fn held(
    peeked: &Result<localepack::Header, localepack::Error>,
    checked: &Result<localepack::Pack<'static>, LoadError>,
) -> Held {
    use localepack::Error;
    if let Err(LoadError::Unmapped(_)) = checked {
        return Held::Empty;
    }
    let header = match peeked {
        Ok(header) => header,
        Err(Error::Magic) => return Held::Empty,
        Err(Error::Short) => return Held::Invalid(Invalid::Short),
        // Any other refusal of a header: a length that is no whole number of pages or too
        // small for the directory, tag or build text that is not text.
        Err(_) => return Held::Invalid(Invalid::Entry),
    };
    match checked {
        Err(LoadError::Pack(Error::Magic)) => Held::Empty,
        Err(LoadError::Pack(Error::Short)) => Held::Invalid(Invalid::Short),
        Err(LoadError::Pack(Error::Hash)) => Held::Invalid(Invalid::Hash),
        Err(LoadError::Pack(
            Error::Length | Error::Text | Error::Entry(_) | Error::Strings | Error::Reserved,
        )) => Held::Invalid(Invalid::Entry),
        // The header read and the pack parsed, or it is of a format not read here, or a font
        // is missing or unreadable, or it is guarded: what is wrong is past the header.
        Ok(_)
        | Err(
            LoadError::Pack(Error::Format(_))
            | LoadError::Unmapped(_)
            | LoadError::Missing { .. }
            | LoadError::BadFont { .. }
            | LoadError::BadTable { .. }
            | LoadError::Guarded,
        ) => match Tag::new(header.tag.as_str()) {
            Some(tag) => Held::Header {
                format: header.format,
                tag,
                id: Id::new(header.id()),
            },
            // A tag that is not BCP-47 text is a malformed header.
            None => Held::Invalid(Invalid::Entry),
        },
    }
}

impl std::fmt::Display for Chosen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Chosen::Pack { id } => {
                f.write_str("locale pack ")?;
                id.iter().try_for_each(|b| write!(f, "{b:02x}"))
            }
            Chosen::Fallback { kind, why, .. } => write!(f, "built-in fallback ({kind}: {why})"),
        }
    }
}

/// The collection to draw with, given the verdict of [`check`]: the pack's fonts, all or
/// nothing, or on any error (the check's or the registering's) the built-in font for every
/// style, never a mixed set.
pub fn choose(
    checked: &Result<localepack::Pack<'static>, LoadError>,
) -> (fontique::Collection, Chosen) {
    let loaded = match checked {
        Ok(pack) => collection_from(pack).map(|collection| (collection, pack.header().id())),
        Err(e) => Err(e.clone()),
    };
    match loaded {
        Ok((collection, id)) => (collection, Chosen::Pack { id }),
        Err(e) => (
            fallback_collection(),
            Chosen::Fallback {
                kind: e.kind(),
                why: e.to_string(),
                reason: e.reason(),
            },
        ),
    }
}

/// The strings of the pack `choose` took, if it took one: none when it fell back, so a pack
/// whose fonts were refused gives no strings either, and the device is all English.
pub fn strings_of<'a>(
    checked: &Result<localepack::Pack<'a>, LoadError>,
    chosen: &Chosen,
) -> Option<localepack::Strings<'a>> {
    match (checked, chosen) {
        (Ok(pack), Chosen::Pack { .. }) => pack.strings(),
        _ => None,
    }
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
    // The renderer divides by it, and an infinite scale panics it.
    let upem = head.units_per_em();
    if !(16..=16384).contains(&upem) {
        return Err(("head", format!("unitsPerEm {upem} is outside 16..=16384")));
    }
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

/// A collection of `fonts`, system fonts off, in the order given, each at its weight (a slot,
/// not the file's own); an error if a file is not exactly one font.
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
        // The weight is the slot the styles ask for, whatever the file says of its own.
        let named = fontique::FontInfoOverride {
            family_name: Some(font.role),
            weight: Some(fontique::FontWeight::new(f32::from(font.weight))),
            ..Default::default()
        };
        let added = collection.register_fonts(blob, Some(named));
        let id = match added.as_slice() {
            [(id, fonts)] if fonts.len() == 1 => *id,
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

    /// What the patched fonts may add up to, in bytes: the size with superscripts and subscripts
    /// (1,210,536), rounded up to the next 100 kB. They are packed into the locale partition,
    /// which is 3.5 MB.
    const CEILING: usize = 1_300_000;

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
        // The fonts, and the strings entry.
        assert_eq!(pack.entries().count(), FILES.len() + 1);
        assert_eq!(pack.header().tag.as_str(), "en");
        assert_eq!(registered_in(collection), registered());
    }

    #[test]
    fn any_valid_pack_with_the_fonts_loads() {
        // Another tag and build, a strings table, an entry of a kind not known here.
        let fonts: Vec<_> = FILES
            .iter()
            .map(|f| localepack::Font {
                name: f.name,
                bytes: f.bytes,
            })
            .collect();
        let other = leaked(localepack::pack("pt-BR", "other", &fonts, &[Some("x")]).unwrap());
        let (collection, pack) = load(other).unwrap();
        assert_eq!(pack.header().tag.as_str(), "pt-BR");
        assert_eq!(registered_in(collection), registered());
    }

    #[test]
    fn a_font_entry_with_another_name_is_skipped() {
        let mut fonts: Vec<_> = FILES
            .iter()
            .map(|f| localepack::Font {
                name: f.name,
                bytes: f.bytes,
            })
            .collect();
        // A weight and a role this build does not ask for, one of them not even a font file.
        fonts.insert(
            1,
            localepack::Font {
                name: "sans-300",
                bytes: FILES[0].bytes,
            },
        );
        fonts.push(localepack::Font {
            name: "mono-400",
            bytes: b"not a font",
        });
        let (collection, pack) = load(pack_of(&fonts)).expect("extra entries are skipped");
        assert_eq!(pack.entries().count(), FILES.len() + 2);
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
            name: "sans-500",
            bytes: FALLBACK,
        }];
        let err = failed(load(pack_of(&one)));
        assert_eq!(err, LoadError::Missing { name: "sans-400" });
        assert_eq!(err.to_string(), "no font sans-400");
        assert_eq!(err.kind(), "missing font");
    }

    #[test]
    fn a_file_that_is_not_a_font_is_an_error() {
        let fonts: Vec<_> = FILES
            .iter()
            .enumerate()
            .map(|(i, f)| localepack::Font {
                name: f.name,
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
    }

    #[test]
    fn a_font_is_registered_at_its_slot_not_at_its_own_weight() {
        // The Medium file in the Bold slot: the weight is what the styles ask for.
        let fonts: Vec<_> = FILES
            .iter()
            .enumerate()
            .map(|(i, f)| localepack::Font {
                name: f.name,
                bytes: if i == 2 { FILES[1].bytes } else { f.bytes },
            })
            .collect();
        let (collection, _) = load(pack_of(&fonts)).unwrap();
        assert_eq!(registered_in(collection), registered());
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
                name: f.name,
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
        let files: Vec<_> = FILES.iter().map(|f| (f.name, f.role, f.weight)).collect();
        assert_eq!(files, REQUIRED);
        assert_eq!(REQUIRED[0].0, "sans-400");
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

    /// Where table `tag` is in `font`: (record's position, offset, length).
    fn table_of(font: &[u8], tag: &[u8; 4]) -> (usize, usize, usize) {
        let n = u16::from_be_bytes([font[4], font[5]]) as usize;
        let at = (0..n)
            .map(|r| 12 + 16 * r)
            .find(|&at| &font[at..at + 4] == tag)
            .expect("the font has the table");
        let be = |i: usize| u32::from_be_bytes(font[at + i..at + i + 4].try_into().unwrap());
        (at, be(8) as usize, be(12) as usize)
    }

    /// `FILES[2]`'s font, changed by `f`.
    fn edited(f: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
        let mut font = FILES[2].bytes.to_vec();
        f(&mut font);
        font
    }

    /// Renames a table, keeping the directory sorted as the reader's search needs.
    fn retag(font: &mut [u8], from: &[u8; 4], to: &[u8; 4]) {
        let n = u16::from_be_bytes([font[4], font[5]]) as usize;
        let (at, ..) = table_of(font, from);
        font[at..at + 4].copy_from_slice(to);
        let mut records: Vec<[u8; 16]> = (0..n)
            .map(|r| font[12 + 16 * r..28 + 16 * r].try_into().unwrap())
            .collect();
        records.sort_by_key(|r| [r[0], r[1], r[2], r[3]]);
        for (r, record) in records.iter().enumerate() {
            font[12 + 16 * r..28 + 16 * r].copy_from_slice(record);
        }
    }

    fn set_be16(font: &mut [u8], at: usize, v: u16) {
        font[at..at + 2].copy_from_slice(&v.to_be_bytes());
    }

    #[test]
    fn units_per_em_outside_its_range_is_refused() {
        for upem in [0, 15, 16385, u16::MAX] {
            let font = edited(|f| {
                let (_, head, _) = table_of(f, b"head");
                set_be16(f, head + 18, upem);
            });
            let (table, why) = check_tables(&font).unwrap_err();
            assert_eq!(table, "head", "{upem}");
            assert!(why.contains("unitsPerEm"), "{why}");
        }
        for upem in [16, 1000, 16384] {
            let font = edited(|f| {
                let (_, head, _) = table_of(f, b"head");
                set_be16(f, head + 18, upem);
            });
            check_tables(&font).expect("in range");
        }
    }

    #[test]
    fn a_font_without_readable_outlines_is_named() {
        // No glyf, CFF or CFF2 at all.
        let none = edited(|f| retag(f, b"glyf", b"glyg"));
        let (table, why) = check_tables(&none).unwrap_err();
        assert_eq!(table, "glyf");
        assert!(why.contains("no outlines"), "{why}");
        // A CFF or CFF2 table that is not one (the glyf's first bytes under another name).
        for tag in [b"CFF ", b"CFF2"] {
            let font = edited(|f| {
                retag(f, b"glyf", tag);
                let (at, ..) = table_of(f, tag);
                f[at + 12..at + 16].copy_from_slice(&2u32.to_be_bytes());
            });
            let (table, _) = check_tables(&font).unwrap_err();
            assert_eq!(table.as_bytes(), tag.trim_ascii_end());
        }
    }

    #[test]
    fn a_loca_shorter_than_the_glyph_count_is_refused() {
        let font = edited(|f| {
            let (at, ..) = table_of(f, b"loca");
            f[at + 12..at + 16].copy_from_slice(&4u32.to_be_bytes());
        });
        let (table, why) = check_tables(&font).unwrap_err();
        assert_eq!(table, "loca");
        assert!(why.contains("shorter"), "{why}");
    }

    #[test]
    fn no_horizontal_metrics_for_glyphs_that_exist_is_refused() {
        let font = edited(|f| {
            let (_, maxp, _) = table_of(f, b"maxp");
            let glyphs = u16::from_be_bytes([f[maxp + 4], f[maxp + 5]]) as usize;
            // No long metrics; the side bearings alone fill the table.
            let (_, hhea, _) = table_of(f, b"hhea");
            set_be16(f, hhea + 34, 0);
            let (at, ..) = table_of(f, b"hmtx");
            f[at + 12..at + 16].copy_from_slice(&((2 * glyphs) as u32).to_be_bytes());
        });
        let (table, why) = check_tables(&font).unwrap_err();
        assert_eq!(table, "hmtx");
        assert!(why.contains("no horizontal metrics"), "{why}");
    }

    fn checked_pack(bytes: &'static [u8]) -> Result<localepack::Pack<'static>, LoadError> {
        check(bytes)
    }

    #[test]
    fn choose_takes_the_pack_when_it_is_whole() {
        let (collection, chosen) = choose(&checked_pack(PACK));
        let Chosen::Pack { id } = chosen else {
            panic!("{chosen}");
        };
        assert_eq!(id, localepack::parse(PACK).unwrap().header().id());
        assert_eq!(registered_in(collection), registered());
    }

    #[test]
    fn strings_come_only_from_a_pack_whose_fonts_were_taken() {
        let checked = checked_pack(PACK);
        let (_, chosen) = choose(&checked);
        let taken = strings_of(&checked, &chosen).expect("the build's pack has strings");
        assert_eq!(taken.get(0), Some("Offline"));

        // A pack with strings of its own but no fonts: `choose` falls back, so no strings.
        let one = [localepack::Font {
            name: "sans-500",
            bytes: FALLBACK,
        }];
        let bytes = leaked(localepack::pack("xx", "t", &one, &[Some("Fora")]).unwrap());
        let unchecked = Ok(localepack::parse(bytes).unwrap());
        let (_, chosen) = choose(&unchecked);
        assert!(matches!(chosen, Chosen::Fallback { .. }));
        assert!(strings_of(&unchecked, &chosen).is_none());
        // No pack at all.
        let none = checked_pack(&[0xff; 4096]);
        let (_, chosen) = choose(&none);
        assert!(strings_of(&none, &chosen).is_none());
    }

    #[test]
    fn choose_falls_back_to_the_built_in_font_on_every_error() {
        let one = [localepack::Font {
            name: "sans-500",
            bytes: FALLBACK,
        }];
        let unchecked = localepack::parse(pack_of(&one)).unwrap();
        let mut damaged = PACK.to_vec();
        damaged[5000] ^= 1;
        let cases = [
            (Err(LoadError::Unmapped("no partition".into())), "unmapped"),
            (checked_pack(&[0xff; 4096]), "invalid"),
            (checked_pack(leaked(damaged)), "invalid"),
            (checked_pack(pack_of(&one)), "missing font"),
            // Checked, but the pack lacks fonts the collection needs.
            (Ok(unchecked), "missing font"),
            (
                Err(LoadError::BadTable {
                    role: SANS,
                    weight: 400,
                    table: "head",
                    why: "x".into(),
                }),
                "bad table",
            ),
            (
                Err(LoadError::BadFont {
                    role: SANS.into(),
                    weight: 400,
                }),
                "bad font",
            ),
        ];
        for (checked, kind) in cases {
            let (collection, chosen) = choose(&checked);
            let Chosen::Fallback { kind: got, why, .. } = chosen else {
                panic!("{kind}: took a pack");
            };
            assert_eq!(got, kind);
            assert!(!why.is_empty());
            let names = registered_in(collection);
            assert_eq!(
                names.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(),
                FAMILIES
            );
            assert!(names.iter().all(|(_, w)| *w == [500]));
        }
    }

    #[test]
    fn the_report_says_what_the_partition_holds_and_why_the_built_in_is_used() {
        let header = *localepack::parse(PACK).unwrap().header();
        let whole = Held::Header {
            format: 1,
            tag: Tag::new("en").unwrap(),
            id: Id::new(header.id()),
        };
        let one = [localepack::Font {
            name: "sans-500",
            bytes: FALLBACK,
        }];
        let missing = pack_of(&one);
        let mut damaged = PACK.to_vec();
        damaged[5000] ^= 1;
        let mut other_format = PACK.to_vec();
        other_format[40] = 9;
        let hash = <sha2::Sha256 as sha2::Digest>::digest(&other_format[localepack::BODY..]);
        other_format[4..36].copy_from_slice(&hash);
        let cases = [
            (PACK, whole, Using::Pack),
            (&[0u8; 4096][..], Held::Empty, Using::BuiltIn(Why::NoPack)),
            (
                &PACK[..10],
                Held::Invalid(Invalid::Short),
                Using::BuiltIn(Why::NoPack),
            ),
            (
                leaked(damaged),
                Held::Invalid(Invalid::Hash),
                Using::BuiltIn(Why::NoPack),
            ),
        ];
        for (bytes, held_is, using) in cases {
            let checked = check(bytes);
            assert_eq!(held(&localepack::peek(bytes), &checked), held_is);
            assert_eq!(choose(&checked).1.using(), using);
        }
        // A pack that reads but lacks a font: its header is still reported.
        let checked = check(missing);
        let Held::Header { format: 1, tag, .. } = held(&localepack::peek(missing), &checked) else {
            panic!("no header");
        };
        assert_eq!(tag.as_str(), "xx");
        assert_eq!(choose(&checked).1.using(), Using::BuiltIn(Why::MissingFont));
        // Another format: the header's format and id, no tag.
        let checked = check(leaked(other_format.clone()));
        assert_eq!(
            checked.as_ref().err().map(LoadError::reason),
            Some(Why::Format)
        );
        let Held::Header { format: 9, tag, .. } = held(&localepack::peek(&other_format), &checked)
        else {
            panic!("no header");
        };
        assert_eq!(tag.as_str(), "");
        // A tag that is not BCP-47 text is a malformed header, never one to report.
        let mut odd_tag = PACK.to_vec();
        odd_tag[44..47].copy_from_slice(b"a b");
        let hash = <sha2::Sha256 as sha2::Digest>::digest(&odd_tag[localepack::BODY..]);
        odd_tag[4..36].copy_from_slice(&hash);
        let checked = check(leaked(odd_tag.clone()));
        assert!(checked.is_ok(), "the pack itself is sound");
        assert_eq!(
            held(&localepack::peek(&odd_tag), &checked),
            Held::Invalid(Invalid::Entry)
        );
        // A guarded pack: its header is reported, and the built-in font is drawn for `guard`.
        let guarded = Err(LoadError::Guarded);
        assert_eq!(held(&localepack::peek(PACK), &guarded), whole);
        assert_eq!(choose(&guarded).1.using(), Using::BuiltIn(Why::Guard));
        assert_eq!(LoadError::Guarded.kind(), "guard");
        // Nothing mapped.
        let gone = Err(LoadError::Unmapped("x".into()));
        assert_eq!(held(&localepack::peek(&[]), &gone), Held::Empty);
        assert_eq!(choose(&gone).1.using(), Using::BuiltIn(Why::NoPack));
    }
}
