use std::collections::BTreeSet;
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

/// The blocks whose characters a source font has and the target lacks are copied in too, bar
/// the spaces, combining marks, format characters and controls (`fontprep::excluded`):
/// Latin-1, Latin Extended-A, the Romanian comma-below letters, Greek (not Coptic), Cyrillic,
/// general punctuation, currency, letterlike symbols, arrows and mathematical operators.
const MERGED: &[RangeInclusive<char>] = &[
    '\u{80}'..='\u{17f}',
    '\u{218}'..='\u{21b}',
    '\u{370}'..='\u{3e1}',
    '\u{3f0}'..='\u{4ff}',
    '\u{2000}'..='\u{206f}',
    '\u{20a0}'..='\u{20cf}',
    '\u{2100}'..='\u{214f}',
    '\u{2190}'..='\u{22ff}',
];

/// Of those, the letters built from our base letter and Source's accent where that can be done
/// (Latin Extended-A and the Romanian comma-below letters); the rest are copied whole.
const COMPOSED: &[RangeInclusive<char>] = &['\u{100}'..='\u{17f}', '\u{218}'..='\u{21b}'];

/// (file, patches) of each registered font, from files.in.
const FILES: &[(&str, Patches)] = include!("files.in");

/// The file built from scratch as an emoji font rather than patched, and the file whose
/// vertical metrics it takes.
const EMOJI_FILE: &str = "NotoEmoji-Medium.ttf";
const METRICS_FROM: &str = "ZenKakuGothicAntique-Medium.ttf";

/// Patches each registered file into OUT_DIR; the originals in fonts/ stay as they are, and
/// the sources in fonts/source/ are read here and never embedded.
fn patch_fonts() {
    // The code points the text fonts have, and the ones only the emoji font has.
    let mut text = BTreeSet::new();
    let mut emoji = BTreeSet::new();
    let from = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("fonts");
    let to = PathBuf::from(env::var("OUT_DIR").unwrap());
    println!("cargo:rerun-if-changed=files.in");
    println!("cargo:rerun-if-changed=fonts");
    let read =
        |path: PathBuf| fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    // The patched text fonts, which the emoji font leaves out of its set.
    let mut patched_text: Vec<Vec<u8>> = Vec::new();
    for &(file, (advances, kern, copies)) in FILES {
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
            emoji.extend(fontprep::chars(&font).unwrap_or_else(|e| panic!("{file}: {e}")));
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
            .map(|(c, source)| {
                let lacking = fontprep::lacking(&original, source, MERGED)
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
        text.extend(fontprep::chars(&patched).unwrap_or_else(|e| panic!("{file}: {e}")));
        patched_text.push(patched);
    }
    emoji.retain(|c| !text.contains(c));
    let table = coverage(&text, &emoji);
    fs::write(to.join("coverage.in"), table).unwrap();
}

/// The items `src/coverage.rs` includes: `INDEX`, one entry per page of 128 code points up to
/// the last one a font has, naming a block in `BLOCKS`; each block is 2 bits a code point (0 none,
/// 1 a text font, 2 only the emoji font), and equal pages share one.
fn coverage(text: &BTreeSet<char>, emoji: &BTreeSet<char>) -> String {
    let kind = |c: u32| match char::from_u32(c) {
        Some(c) if text.contains(&c) => 1u8,
        Some(c) if emoji.contains(&c) => 2,
        _ => 0,
    };
    let top = text
        .iter()
        .chain(emoji)
        .map(|&c| c as u32)
        .max()
        .unwrap_or(0)
        / 128
        + 1;
    let mut blocks: Vec<[u8; 32]> = Vec::new();
    let mut index: Vec<usize> = Vec::new();
    for page in 0..top {
        let mut block = [0u8; 32];
        for i in 0..128 {
            block[i / 4] |= kind(page * 128 + i as u32) << (i % 4 * 2);
        }
        let at = blocks.iter().position(|b| *b == block).unwrap_or_else(|| {
            blocks.push(block);
            blocks.len() - 1
        });
        index.push(at);
    }
    let wide = if blocks.len() > 256 { "u16" } else { "u8" };
    let list = |v: Vec<String>| v.join(",");
    let index = list(index.iter().map(usize::to_string).collect());
    let blocks = list(
        blocks
            .iter()
            .map(|b| format!("Block([{}])", list(b.iter().map(u8::to_string).collect())))
            .collect(),
    );
    format!("static INDEX: &[{wide}] = &[{index}];\nstatic BLOCKS: &[Block] = &[{blocks}];\n")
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
