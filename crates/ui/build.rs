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
    ($(($family:expr, $weight:expr, $file:literal, [$(($c:expr, $a:expr)),*],
        $kern:expr, [$(($src:literal, [$(($axis:literal, $at:expr)),*], $chars:literal)),*])),* $(,)?) => {
        &[$(($file, (
            &[$(($c, $a as u16)),*] as &[(char, u16)],
            $kern as Option<&[Pair]>,
            &[$(($src, &[$(($axis, $at as f32)),*] as &[(&str, f32)], $chars)),*] as &[(&str, &[(&str, f32)], &str)],
        ))),*]
    };
}

/// Shippori's kerning, from kern.in.
const SHIPPORI_KERNING: &[Pair] = include!("kern.in");

/// (file, patches) of each registered font, from files.in.
const FILES: &[(&str, Patches)] = include!("files.in");

/// Patches each registered file into OUT_DIR; the originals in fonts/ stay as they are, and
/// the sources in fonts/source/ are read here and never embedded.
fn patch_fonts() {
    let from = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("fonts");
    let to = PathBuf::from(env::var("OUT_DIR").unwrap());
    println!("cargo:rerun-if-changed=files.in");
    println!("cargo:rerun-if-changed=fonts");
    let read =
        |path: PathBuf| fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    for &(file, (advances, kern, copies)) in FILES {
        let original = read(from.join(file));
        let sources: Vec<Vec<u8>> = copies
            .iter()
            .map(|&(src, ..)| read(from.join("source").join(src)))
            .collect();
        let chars: Vec<Vec<char>> = copies.iter().map(|c| c.2.chars().collect()).collect();
        let edits = Edits {
            kerning: kern.unwrap_or(&[]),
            advances: advances.to_vec(),
            copies: copies
                .iter()
                .zip(sources.iter().zip(&chars))
                .map(|(&(_, location, _), (font, chars))| GlyphCopy {
                    font,
                    location,
                    chars,
                })
                .collect(),
        };
        let patched = fontprep::patch(&original, &edits).unwrap_or_else(|e| panic!("{file}: {e}"));
        fs::write(to.join(file), patched).unwrap_or_else(|e| panic!("{file}: {e}"));
    }
}

fn main() {
    patch_fonts();
    // Not EmbedForSoftwareRenderer: that mode bakes glyphs into the code, from the
    // build machine's fonts when no file is imported. Text is drawn from src/fonts.rs.
    let config = CompilerConfiguration::new()
        .embed_resources(EmbedResourcesKind::EmbedFiles)
        .with_edition((1, 19));
    slint_build::compile_with_config("app.slint", config).unwrap();
}
