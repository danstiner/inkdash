use std::ops::RangeInclusive;
use std::path::PathBuf;
use std::{env, fs};

use fontprep::{Edits, GlyphCopy};
use slint_build::{CompilerConfiguration, EmbedResourcesKind};

/// Kerning: (left characters, right characters, thousandths of an em).
type Pair = (&'static str, &'static str, i16);

/// A font's patches: advances, kerning pairs, then (source file, axis values, characters) to copy.
type Patches = (
    &'static [(char, u16)],
    Option<&'static [Pair]>,
    &'static [(&'static str, &'static [(&'static str, f32)], &'static str)],
);

macro_rules! files {
    ($(($role:expr, $weight:expr, $file:literal, [$(($c:expr, $a:expr)),*],
        $kern:expr, [$(($src:literal, [$(($axis:literal, $at:expr)),*], $chars:literal)),*])),* $(,)?) => {
        &[$(($role, $weight as u16, $file, (
            &[$(($c, $a as u16)),*] as &[(char, u16)],
            $kern as Option<&[Pair]>,
            &[$(($src, &[$(($axis, $at as f32)),*] as &[(&str, f32)], $chars)),*] as &[(&str, &[(&str, f32)], &str)],
        ))),*]
    };
}

/// Shippori's kerning, from kern.in.
const SHIPPORI_KERNING: &[Pair] = include!("kern.in");

/// The blocks whose characters a source font has and the target lacks are copied in too, bar
/// the spaces, combining marks, format characters and controls (`fontprep::excluded`):
/// Latin-1, Latin Extended-A, the Romanian comma-below letters,
/// general punctuation, currency, letterlike symbols, arrows and mathematical operators.
const MERGED: &[RangeInclusive<char>] = &[
    '\u{80}'..='\u{17f}',
    '\u{218}'..='\u{21b}',
    '\u{2000}'..='\u{206f}',
    '\u{20a0}'..='\u{20cf}',
    '\u{2100}'..='\u{214f}',
    '\u{2190}'..='\u{22ff}',
];

/// Of those, the letters built from our base letter and Source's accent where that can be done
/// (Latin Extended-A and the Romanian comma-below letters); the rest are copied whole.
const COMPOSED: &[RangeInclusive<char>] = &['\u{100}'..='\u{17f}', '\u{218}'..='\u{21b}'];

/// (role, weight, file, patches) of each registered font, from files.in.
const FILES: &[(&str, u16, &str, Patches)] = include!("files.in");

/// (name, English text) of each of the device's strings, from strings.in.
const STRINGS: &[(&str, &str)] = include!("strings.in");

/// The file built from scratch as an emoji font rather than patched, and the file whose
/// vertical metrics it takes.
const EMOJI_FILE: &str = "NotoEmoji-Medium.ttf";
const METRICS_FROM: &str = "ZenKakuGothicAntique-Medium.ttf";

/// Patches each registered file into OUT_DIR; the originals in fonts/ stay as they are, and
/// the sources in fonts/source/ are read here and never embedded.
fn patch_fonts() {
    let from = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("fonts");
    let to = PathBuf::from(env::var("OUT_DIR").unwrap());
    println!("cargo:rerun-if-changed=files.in");
    println!("cargo:rerun-if-changed=fonts");
    let read =
        |path: PathBuf| fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    // The patched text fonts, which the emoji font leaves out of its set.
    let mut patched_text: Vec<Vec<u8>> = Vec::new();
    for &(_, _, file, (advances, kern, copies)) in FILES {
        if let Some(&(src, location, _)) = copies.first().filter(|_| file == EMOJI_FILE) {
            let noto = read(from.join("source").join(src));
            let all: Vec<&[u8]> = patched_text.iter().map(Vec::as_slice).collect();
            let chars = fontprep::emoji_set(&noto, &all).unwrap_or_else(|e| panic!("{file}: {e}"));
            let wght = location
                .iter()
                .find(|a| a.0 == "wght")
                .map_or(400.0, |a| a.1);
            let font = fontprep::emoji_font(&noto, &read(from.join(METRICS_FROM)), wght, &chars)
                .unwrap_or_else(|e| panic!("{file}: {e}"));
            fs::write(to.join(file), &font).unwrap_or_else(|e| panic!("{file}: {e}"));
            continue;
        }
        let original = read(from.join(file));
        let sources: Vec<Vec<u8>> = copies
            .iter()
            .map(|&(src, ..)| read(from.join("source").join(src)))
            .collect();
        // Per copy: the characters copied whole, and the ones to build from our own letters.
        let chars: Vec<(Vec<char>, Vec<char>)> = copies
            .iter()
            .zip(&sources)
            .enumerate()
            .map(|(index, (c, source))| {
                // The first copy's weight is the text's: the blocks are merged at it, once.
                let ranges = if index == 0 { MERGED } else { &[] };
                let lacking = fontprep::lacking(&original, source, ranges)
                    .unwrap_or_else(|e| panic!("{file}: {e}"));
                let (composed, whole): (Vec<char>, Vec<char>) = lacking
                    .into_iter()
                    .partition(|c| COMPOSED.iter().any(|r| r.contains(c)));
                (c.2.chars().chain(whole).collect(), composed)
            })
            .collect();
        let edits = Edits {
            kerning: kern.unwrap_or(&[]),
            advances: advances.to_vec(),
            copies: copies
                .iter()
                .zip(sources.iter().zip(&chars))
                .map(|(&(_, location, _), (font, (whole, _)))| GlyphCopy {
                    font,
                    location,
                    chars: whole,
                })
                .collect(),
            composes: copies
                .iter()
                .zip(sources.iter().zip(&chars))
                .map(|(&(_, location, _), (font, (_, composed)))| GlyphCopy {
                    font,
                    location,
                    chars: composed,
                })
                .collect(),
        };
        let patched = fontprep::patch(&original, &edits).unwrap_or_else(|e| panic!("{file}: {e}"));
        fs::write(to.join(file), &patched).unwrap_or_else(|e| panic!("{file}: {e}"));
        patched_text.push(patched);
    }
}

/// The weight class (usWeightClass of OS/2) of a font file.
fn weight_class(font: &[u8]) -> Option<u16> {
    let be16 = |at: usize| Some(u16::from_be_bytes(font.get(at..at + 2)?.try_into().ok()?));
    let tables = usize::from(be16(4)?);
    (0..tables)
        .map(|i| 12 + 16 * i)
        .find(|&at| font.get(at..at + 4) == Some(b"OS/2"))
        .and_then(|at| {
            let offset = u32::from_be_bytes(font.get(at + 8..at + 12)?.try_into().ok()?) as usize;
            be16(offset + 4)
        })
}

/// Writes the English locale pack of the patched fonts and strings, which the firmware keeps in its `locale`
/// partition (`locale-en.pack`).
fn pack_fonts() {
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let bytes: Vec<Vec<u8>> = FILES
        .iter()
        .map(|&(_, _, file, _)| fs::read(out.join(file)).unwrap())
        .collect();
    // The slot a font is registered at is the weight the styles ask for; ours are the fonts' own.
    for (&(role, slot, file, _), bytes) in FILES.iter().zip(&bytes) {
        let own = weight_class(bytes);
        assert_eq!(
            own,
            Some(slot),
            "{file} ({role}) is in slot {slot} but is {own:?}"
        );
    }
    let names: Vec<(String, &Vec<u8>)> = FILES
        .iter()
        .zip(&bytes)
        .map(|(&(role, weight, ..), bytes)| (format!("{role}-{weight}"), bytes))
        .collect();
    let fonts: Vec<localepack::Font> = names
        .iter()
        .map(|(name, bytes)| localepack::Font { name, bytes })
        .collect();
    let build = env::var("CARGO_PKG_VERSION").unwrap();
    let english: Vec<Option<&str>> = STRINGS.iter().map(|&(_, text)| Some(text)).collect();
    let pack = localepack::pack("en", &build, &fonts, &english).expect("the pack");
    fs::write(out.join("locale-en.pack"), &pack).unwrap();
}

/// Writes `strings.rs` into OUT_DIR: `Key`, `NAMES` and `ENGLISH` of strings.in, and `set`, which
/// gives each key's text to the Slint global of the same name, except for a key named `pack_...`,
/// which has no property.
fn write_strings() {
    println!("cargo:rerun-if-changed=strings.in");
    let camel = |name: &str| -> String {
        name.split('_')
            .map(|w| w[..1].to_uppercase() + &w[1..])
            .collect()
    };
    let n = STRINGS.len();
    let mut out = String::new();
    out += "/// A string of the device's own, by its index in strings.in.\n";
    out += "#[derive(Clone, Copy, Debug, PartialEq, Eq)]\npub enum Key {\n";
    for (i, &(name, _)) in STRINGS.iter().enumerate() {
        out += &format!("    {} = {i},\n", camel(name));
    }
    out += "}\n\n";
    out += &format!("/// Every key, in order.\npub const KEYS: [Key; {n}] = [");
    for &(name, _) in STRINGS {
        out += &format!("Key::{}, ", camel(name));
    }
    out += "];\n\n";
    out += &format!("/// The name of each key, in order.\npub const NAMES: [&str; {n}] = [");
    for &(name, _) in STRINGS {
        out += &format!("{name:?}, ");
    }
    out += "];\n\n";
    out += &format!(
        "/// The built-in English of each key, in order.\npub const ENGLISH: [&str; {n}] = ["
    );
    for &(_, text) in STRINGS {
        out += &format!("{text:?}, ");
    }
    out += "];\n\n";
    out += "fn publish<'a>(app: &crate::App, text: impl Fn(Key) -> &'a str) {\n";
    out += "    let strings = app.global::<crate::Strings>();\n";
    for &(name, _) in STRINGS
        .iter()
        .filter(|(name, _)| !name.starts_with("pack_"))
    {
        out += &format!(
            "    strings.set_{name}(text(Key::{}).into());\n",
            camel(name)
        );
    }
    out += "}\n";
    let to = PathBuf::from(env::var("OUT_DIR").unwrap()).join("strings.rs");
    fs::write(to, out).unwrap();
}

fn main() {
    write_strings();
    patch_fonts();
    pack_fonts();
    // Not EmbedForSoftwareRenderer: that mode bakes glyphs into the code, from the
    // build machine's fonts when no file is imported. Text is drawn from src/fonts.rs.
    let config = CompilerConfiguration::new()
        .embed_resources(EmbedResourcesKind::EmbedFiles)
        .with_edition((1, 19));
    // Each entry exports `App`; the gallery's has the pages too.
    let entry = if env::var_os("CARGO_FEATURE_GALLERY").is_some() {
        "app-gallery.slint"
    } else {
        "app.slint"
    };
    slint_build::compile_with_config(entry, config).unwrap();
}
