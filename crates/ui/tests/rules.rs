use std::path::{Path, PathBuf};

use ui::fonts::{FILES, SANS, SERIF};

/// Every .slint file under `dir`.
fn slint_files(dir: impl AsRef<Path>) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for path in std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()) {
        if path.is_dir() {
            found.extend(slint_files(&path));
        } else if path.extension().is_some_and(|e| e == "slint") {
            found.push(path);
        }
    }
    found
}

#[test]
fn the_generated_code_holds_no_glyphs() {
    // What slint-build wrote for app.slint.
    let code = include_str!(env!("SLINT_INCLUDE_GENERATED"));
    assert!(code.contains("App"), "not the generated code");
    for baked in ["BitmapFont", "BitmapGlyph", "register_bitmap_font"] {
        assert!(!code.contains(baked), "{baked}");
    }
}

#[test]
fn no_slint_file_imports_a_font() {
    let files = slint_files(env!("CARGO_MANIFEST_DIR"));
    assert!(files.iter().any(|f| f.ends_with("app.slint")), "{files:?}");
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap().to_lowercase();
        assert!(
            ![".ttf", ".otf", ".ttc"]
                .iter()
                .any(|ext| text.contains(ext)),
            "{file:?}"
        );
    }
}

#[test]
fn the_six_font_files_are_the_ones_registered() {
    let files: Vec<_> = FILES
        .iter()
        .map(|f| (f.file, f.family, f.weight, f.bytes.len()))
        .collect();
    assert_eq!(
        files,
        [
            ("ZenKakuGothicAntique-Regular.ttf", SANS, 400, 30564),
            ("ZenKakuGothicAntique-Medium.ttf", SANS, 500, 30356),
            ("ZenKakuGothicAntique-Bold.ttf", SANS, 700, 30268),
            ("ShipporiMinchoB1-Medium.ttf", SERIF, 500, 136116),
            ("ShipporiMinchoB1-Bold.ttf", SERIF, 700, 136004),
            ("ShipporiMinchoB1-ExtraBold.ttf", SERIF, 800, 135708),
        ]
    );
    // What fontique made of them: (family, weights), sorted. Nothing else is in the collection.
    assert_eq!(
        ui::fonts::registered(),
        [
            (SERIF.to_string(), vec![500, 700, 800]),
            (SANS.to_string(), vec![400, 500, 700])
        ]
    );
}

#[test]
fn a_missing_glyph_or_family_falls_back_to_our_families() {
    use slint::fontique_012::fontique::{Collection, FallbackKey, FamilyId, GenericFamily, Script};
    fn names(fonts: &mut Collection, ids: Vec<FamilyId>) -> Vec<String> {
        let name = |id| fonts.family_name(id).unwrap().to_string();
        ids.into_iter().map(name).collect()
    }
    let mut fonts = ui::fonts::collection();
    let latin = FallbackKey::new(Script::from_bytes(*b"Latn"), None);
    let ids = fonts.fallback_families(latin).collect();
    assert_eq!(names(&mut fonts, ids), [SANS, SERIF]);
    for (generic, family) in [
        (GenericFamily::SansSerif, SANS),
        (GenericFamily::SystemUi, SANS),
        (GenericFamily::Serif, SERIF),
    ] {
        let ids = fonts.generic_families(generic).collect();
        assert_eq!(names(&mut fonts, ids), [family], "{generic:?}");
    }
}
