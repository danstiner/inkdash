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
    assert_eq!(block(&text, "map"), ["- share:rw"]);
    assert!(text.contains("\nhomeassistant_api: true\n"));
    assert!(!text.contains("init:"), "the image has no init of its own");
}

#[test]
fn the_schema_lists_what_options_reads() {
    let text = config();
    let schema: Vec<String> = block(&text, "schema")
        .iter()
        .map(|l| l.split(':').next().unwrap().to_string())
        .collect();
    assert_eq!(schema, Options::NAMES);
    assert_eq!(
        block(&text, "schema"),
        [
            "device_token: password",
            "log_level: list(debug|info|warning|error)",
            "updates: list(off|packs|all)",
            "weather_entity: str?"
        ]
    );
    assert_eq!(
        block(&text, "options"),
        [
            r#"device_token: """#,
            "log_level: info",
            "updates: packs",
            r#"weather_entity: """#
        ]
    );
}
