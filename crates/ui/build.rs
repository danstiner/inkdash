use std::path::PathBuf;
use std::{env, fs};

use fontprep::Edits;
use slint_build::{CompilerConfiguration, EmbedResourcesKind};

macro_rules! files {
    ($(($family:expr, $weight:expr, $file:literal, [$(($c:expr, $a:expr)),*])),* $(,)?) => {
        &[$(($file, &[$(($c, $a as u16)),*] as &[(char, u16)])),*]
    };
}

/// (file, advances) of each registered font, from files.in.
const FILES: &[(&str, &[(char, u16)])] = include!("files.in");

/// Zen's degree sign is set too wide. Each
/// registered file is patched into OUT_DIR; the originals in fonts/ stay as they are.
fn patch_fonts() {
    let from = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("fonts");
    let to = PathBuf::from(env::var("OUT_DIR").unwrap());
    println!("cargo:rerun-if-changed=files.in");
    println!("cargo:rerun-if-changed=fonts");
    for &(file, advances) in FILES {
        let path = from.join(file);
        println!("cargo:rerun-if-changed={}", path.display());
        let original = fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let edits = Edits {
            advances: advances.to_vec(),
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
