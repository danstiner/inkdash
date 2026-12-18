use addon::layout::slot_names;
use addon::options::Options;

fn config() -> String {
    std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/config.yaml")).unwrap()
}

/// The lines of the top-level `key:` block, indented by two spaces.
fn block(text: &str, key: &str) -> Vec<String> {
    text.lines()
        .skip_while(|l| *l != format!("{key}:"))
        .skip(1)
        .take_while(|l| l.starts_with("  "))
        .map(|l| l.trim().to_string())
        .collect()
}

#[test]
fn the_app_files_name_this_addon() {
    let text = config();
    assert!(text.contains("\nname: inkDash\n") || text.starts_with("name: inkDash\n"));
    assert!(text.contains("\nslug: inkdash\n"));
    assert_eq!(block(&text, "arch"), ["- amd64"]);
    assert_eq!(block(&text, "ports"), ["8766/tcp: 8766"]);
    assert!(text.contains("\nhomeassistant_api: true\n"));
    assert!(!text.contains("init:"), "the image has no init of its own");
}

/// The lines of the top-level `key:` block that are indented by `indent` spaces exactly.
fn keys(text: &str, key: &str, indent: usize) -> Vec<String> {
    block(text, key)
        .iter()
        .zip(text.lines().skip_while(|l| *l != format!("{key}:")).skip(1))
        .filter(|(_, line)| line.len() - line.trim_start().len() == indent)
        .map(|(line, _)| line.split(':').next().unwrap().to_string())
        .collect()
}

#[test]
fn the_schema_lists_what_options_reads() {
    let text = config();
    assert_eq!(keys(&text, "schema", 2), Options::NAMES);
    // The old weather option has no default: it is set only by an install that had it.
    let current: Vec<&str> = Options::NAMES
        .iter()
        .copied()
        .filter(|name| *name != "weather_entity")
        .collect();
    assert_eq!(keys(&text, "options", 2), current);
    assert_eq!(
        &block(&text, "schema")[..3],
        [
            "device_token: password",
            "log_level: list(debug|info|warning|error)",
            "updates: list(off|packs|all)",
        ]
    );
    assert_eq!(
        &block(&text, "options")[..3],
        [r#"device_token: """#, "log_level: info", "updates: packs"]
    );
    assert!(block(&text, "schema").contains(&"weather_entity: str?".to_string()));
    assert!(
        !block(&text, "options")
            .iter()
            .any(|l| l.starts_with("weather_entity"))
    );
}

#[test]
fn the_layout_has_the_slots_the_add_on_reads() {
    let text = config();
    let slots: Vec<String> = slot_names().map(String::from).collect();
    assert_eq!(keys(&text, "schema", 4), slots);
    assert_eq!(keys(&text, "options", 4), slots);
    // Each slot's widget is the one it can draw, and it may be left out.
    let schema = block(&text, "schema").join("\n");
    for (slot, widget) in [
        ("top_1", "clock"),
        ("top_2", "weather"),
        ("middle_1", "calendar"),
    ] {
        let from = schema.find(&format!("{slot}:")).unwrap();
        assert!(
            schema[from..].contains(&format!("widget: list({widget})?")),
            "{slot}"
        );
    }
    assert!(schema.contains("entity: str?"));
}
