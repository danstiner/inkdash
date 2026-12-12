use std::path::{Path, PathBuf};

use ui::fonts::{EMOJI, FILES, SANS, SERIF};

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
fn the_six_font_files_are_the_patched_ones_registered() {
    use read_fonts::{FontRef, TableProvider};
    let files: Vec<_> = FILES.iter().map(|f| (f.file, f.family, f.weight)).collect();
    assert_eq!(
        files,
        [
            ("ZenKakuGothicAntique-Regular.ttf", SANS, 400),
            ("ZenKakuGothicAntique-Medium.ttf", SANS, 500),
            ("ZenKakuGothicAntique-Bold.ttf", SANS, 700),
            ("ShipporiMinchoB1-Medium.ttf", SERIF, 500),
            ("ShipporiMinchoB1-Bold.ttf", SERIF, 700),
            ("NotoEmoji-Medium.ttf", EMOJI, 500),
        ]
    );
    // The bytes are the patched fonts, not the files in fonts/.
    // The emoji font is written from Noto Emoji, so it has no original to compare.
    for f in FILES.iter().filter(|f| f.family != EMOJI) {
        let original = std::fs::read(format!("{}/fonts/{}", env!("CARGO_MANIFEST_DIR"), f.file));
        let original = original.unwrap();
        let (old, new) = (
            FontRef::new(&original).unwrap(),
            FontRef::new(f.bytes).unwrap(),
        );
        let degree = |font: &FontRef| {
            let g = font.cmap().unwrap().map_codepoint('°' as u32).unwrap();
            font.hmtx().unwrap().advance(g).unwrap()
        };
        let (old, new) = (degree(&old), degree(&new));
        // Zen's degree sign is narrower; Shippori's is as it was.
        assert_eq!(new < old, f.family == SANS, "{}: {old} then {new}", f.file);
        assert!(new <= old, "{}", f.file);
    }
    // What fontique made of them: (family, weights), sorted. Nothing else is in the collection.
    assert_eq!(
        ui::fonts::registered(),
        [
            (EMOJI.to_string(), vec![500]),
            (SERIF.to_string(), vec![500, 700]),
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
    // Emoji come last in the Latin fallbacks.
    let key = FallbackKey::new(Script::from_bytes(*b"Latn"), None);
    let ids = fonts.fallback_families(key).collect();
    assert_eq!(names(&mut fonts, ids), [SANS, SERIF, EMOJI]);
    for (generic, family) in [
        (GenericFamily::Emoji, EMOJI),
        (GenericFamily::SansSerif, SANS),
        (GenericFamily::SystemUi, SANS),
        (GenericFamily::Serif, SERIF),
    ] {
        let ids = fonts.generic_families(generic).collect();
        assert_eq!(names(&mut fonts, ids), [family], "{generic:?}");
    }
}

/// The numbers in `text` written with a length unit, such as "98px".
fn lengths(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut found = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let before_ok = i == 0 || !(chars[i - 1].is_alphanumeric() || chars[i - 1] == '_');
        let starts = chars[i].is_ascii_digit()
            || (chars[i] == '.' && chars.get(i + 1).is_some_and(char::is_ascii_digit));
        if starts && before_ok {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                i += 1;
            }
            let unit: String = chars[i..]
                .iter()
                .take_while(|c| c.is_ascii_alphabetic())
                .collect();
            if ["px", "pt", "phx", "rem", "cm", "mm", "in"].contains(&unit.as_str()) {
                found.push(format!(
                    "{}{unit}",
                    chars[start..i].iter().collect::<String>()
                ));
            }
        } else {
            i += 1;
        }
    }
    found
}

#[test]
fn lengths_finds_every_unit_and_only_units() {
    assert_eq!(
        lengths("a: 12px; b: 0.5px; c: .5px; d: 1rem; e: 2mm; f: 1cm; g: 1in; h: 3phx; i: 4pt"),
        [
            "12px", "0.5px", ".5px", "1rem", "2mm", "1cm", "1in", "3phx", "4pt"
        ]
    );
    let words = "min inset margin in 12 0.5 x.y a2in; border-width: 2 in the rule";
    assert_eq!(lengths(words), Vec::<String>::new());
}

#[test]
fn only_the_tokens_hold_sizes_and_fonts() {
    for file in slint_files(env!("CARGO_MANIFEST_DIR")) {
        // The type page sets raw fonts and sizes for its font tests, and the cuts page raw places.
        if file.ends_with("gallery/type.slint") || file.ends_with("gallery/cuts.slint") {
            continue;
        }
        // App's default family comes from Type.sans.
        let text = std::fs::read_to_string(&file)
            .unwrap()
            .replace("default-font-family", "");
        if !file.ends_with("design/tokens.slint") {
            assert_eq!(lengths(&text), Vec::<String>::new(), "{file:?}");
        }
        if !file.ends_with("design/type.slint") {
            let sets = ["font-family", "font-weight", "font-size"];
            assert!(!sets.iter().any(|p| text.contains(p)), "{file:?}");
        }
    }
}

#[test]
fn every_token_is_a_whole_number_of_pixels() {
    let tokens = lengths(include_str!("../design/tokens.slint"));
    assert!(!tokens.is_empty());
    for t in tokens {
        assert!(
            t.ends_with("px") && !t.contains('.') && !t.ends_with("phx"),
            "{t}"
        );
    }
}

/// Layouts that exist only for tests, and so are not in `ui::layouts()`.
const TEST_ONLY: &[&str] = &["test-columns"];

#[test]
fn widgets_and_layouts_keep_to_their_contract() {
    let root = env!("CARGO_MANIFEST_DIR");
    for file in slint_files(format!("{root}/widgets")) {
        let text = std::fs::read_to_string(&file).unwrap();
        for word in ["Screen", "Grid", "clip:"] {
            assert!(!text.contains(word), "{file:?} names {word}");
        }
    }
    let mut stems = Vec::new();
    for file in slint_files(format!("{root}/layouts")) {
        for line in std::fs::read_to_string(&file).unwrap().lines() {
            if line.starts_with("import") {
                let from = line.split('"').nth(1).unwrap_or_default();
                // A layout names no widget: it places slots, and each shows what it is told to.
                // The status tray is the margin's, not a slot's.
                assert!(
                    [
                        "../design/tokens.slint",
                        "../widgets/widget.slint",
                        "../widgets/status.slint"
                    ]
                    .contains(&from),
                    "{file:?}: {line}"
                );
            }
        }
        let stem = file.file_stem().unwrap().to_str().unwrap().to_string();
        if !TEST_ONLY.contains(&stem.as_str()) {
            stems.push(stem);
        }
    }
    stems.sort();
    assert_eq!(stems, ui::layouts());
    let dashboard = std::fs::read_to_string(format!("{root}/screens/dashboard.slint")).unwrap();
    for name in ui::layouts() {
        assert!(dashboard.contains(&format!("\"{name}\"")), "{name}");
    }
}

/// The block that opens at the first `{` of `text`, to its matching `}`.
fn block(text: &str) -> &str {
    let mut depth = 0;
    for (i, c) in text.char_indices() {
        match c {
            '{' => depth += 1,
            '}' if depth == 1 => return &text[..i],
            '}' => depth -= 1,
            _ => {}
        }
    }
    text
}

/// What is written before the `{` of the element whose block holds byte `at`.
fn element_at(text: &str, at: usize) -> &str {
    let mut depth = 0;
    for (i, c) in text[..at].char_indices().rev() {
        match c {
            '}' => depth += 1,
            '{' if depth > 0 => depth -= 1,
            '{' => {
                let start = text[..i].rfind(['{', '}', ';', '\n']).map_or(0, |s| s + 1);
                return text[start..i].trim();
            }
            _ => {}
        }
    }
    ""
}

#[test]
fn every_control_reports_itself() {
    let mut hits = 0;
    for file in slint_files(env!("CARGO_MANIFEST_DIR")) {
        let text = std::fs::read_to_string(&file).unwrap();
        // Only Hit takes presses, so whatever can be pressed can report. The word is counted
        // wherever it is, a comment included.
        // The touch-sizes test page's targets take presses on exactly their own box, with no
        // reach and no floor, so they use a plain TouchArea; they are test targets, not controls.
        if file.ends_with("gallery/touch.slint") {
            continue;
        }
        let hit = "component Hit inherits TouchArea {";
        let allowed = usize::from(file.ends_with("design/controls.slint"));
        assert_eq!(text.matches("TouchArea").count(), allowed, "{file:?}");
        assert_eq!(text.matches(hit).count(), allowed, "{file:?}");
        // Hit reports while it is enabled, and cannot read its control's `visible`: every use
        // puts that into `enabled`, or a hidden control would be listed.
        for (at, _) in text.match_indices("Hit {") {
            let uses = block(&text[at..]);
            assert!(uses.contains("enabled: root.visible"), "{file:?}: {uses}");
            hits += 1;
        }
    }
    assert!(hits >= 5, "{hits}");
    // Hit itself: it reports when `generation` changes, and only while enabled.
    let hit = include_str!("../design/controls.slint");
    let hit = block(
        hit.split("component Hit inherits TouchArea")
            .nth(1)
            .unwrap(),
    );
    assert!(hit.contains("changed generation") && hit.contains("if self.enabled"));
}

#[test]
fn only_a_control_or_a_probe_is_hidden() {
    // The controls: the components that hold a Hit, and those that inherit one. The files are
    // read twice, so a control read before its base still counts.
    let files = slint_files(env!("CARGO_MANIFEST_DIR"));
    let texts: Vec<_> = files
        .iter()
        .map(|f| std::fs::read_to_string(f).unwrap())
        .collect();
    let mut controls: Vec<String> = Vec::new();
    for text in texts.iter().chain(&texts) {
        let text = text.replace("export component ", "component ");
        for part in text.split("\ncomponent ").skip(1) {
            let mut words = part.split_whitespace();
            let (name, base) = (words.next().unwrap(), words.nth(1).unwrap_or_default());
            if part.contains("Hit {") || controls.iter().any(|c| c == base) {
                controls.push(name.to_string());
            }
        }
    }
    assert!(controls.iter().any(|c| c == "CloseButton"), "{controls:?}");
    // Hit can't see a parent's `visible` — a hidden parent's control would still be listed.
    // So only a control or one of app.slint's test probes may set `visible:`.
    for (file, text) in files.iter().zip(&texts) {
        for (at, _) in text.match_indices("visible:") {
            let element = element_at(text, at);
            let kind = element.split_whitespace().last().unwrap_or_default();
            assert!(
                controls.iter().any(|c| c == kind) || element.contains("-probe :="),
                "{file:?}: `visible` on {element}"
            );
        }
    }
}

#[test]
fn only_data_driven_text_elides() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let styled = std::fs::read_to_string(dir.join("design/type.slint")).unwrap();
    assert!(styled.contains("in property <bool> elide: false;"));
    assert!(!styled.contains("overflow: elide;"), "elide is opt-in");
    // Gallery text and the clock's digits are fixed.
    for file in slint_files(dir.join("gallery")) {
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(!text.contains("elide: true"), "{file:?}");
    }
    let clock = std::fs::read_to_string(dir.join("widgets/clock.slint")).unwrap();
    for digits in ["hours := Display {", "rest := Display {"] {
        let at = clock.find(digits).unwrap();
        let element = &clock[at..at + clock[at..].find('}').unwrap()];
        assert!(!element.contains("elide"), "{digits}");
    }
}
