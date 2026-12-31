use addon::options::Options;
use addon::widgets::{BUTTON_NAMES, WIDGET_NAMES};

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
    // A call outside the home is made only when asked for.
    assert!(block(&text, "options").contains(&"open_meteo: false".to_string()));
    assert_eq!(
        &block(&text, "schema")[..4],
        [
            "device_token: password",
            "hardcover_token: password?",
            "log_level: list(debug|info|warning|error)",
            "updates: list(off|packs|all)",
        ]
    );
    assert_eq!(
        &block(&text, "options")[..4],
        [
            r#"device_token: """#,
            r#"hardcover_token: """#,
            "log_level: info",
            "updates: packs"
        ]
    );
    assert!(block(&text, "schema").contains(&"weather_entity: str?".to_string()));
    assert!(
        !block(&text, "options")
            .iter()
            .any(|l| l.starts_with("weather_entity"))
    );
}

#[test]
fn the_widgets_schema_is_a_list_of_entries_that_may_be_empty() {
    let text = config();
    // Every key of an entry is optional, so an empty entry and each widget's entry validate: the
    // Supervisor refuses a key that is missing unless its type ends in a question mark.
    let widgets = format!("widget: list({})?", WIDGET_NAMES.join("|"));
    assert_eq!(
        block(&text, "schema")
            .iter()
            .skip_while(|l| *l != "widgets:")
            .collect::<Vec<_>>(),
        [
            "widgets:",
            &format!("- {widgets}"),
            "entity: str?",
            "calendars:",
            "- str?",
            "buttons:",
            &format!("- list({})?", BUTTON_NAMES.join("|")),
            "switches:",
            "- str?",
        ]
    );
    // A list an entry leaves out is refused too, unless its items are optional strings: a list
    // of maps is required of every widget, and stopped the add-on at its start.
    let entry = block(&text, "schema");
    let entry = entry.iter().skip_while(|l| *l != "widgets:").skip(1);
    for line in entry.filter(|l| !l.ends_with(':')) {
        assert!(line.ends_with('?'), "{line} is required of every widget");
    }
    // The default is the clock alone, and a user's list replaces it whole.
    assert_eq!(
        block(&text, "options")
            .iter()
            .skip_while(|l| *l != "widgets:")
            .collect::<Vec<_>>(),
        ["widgets:", "- widget: clock"]
    );
    let default =
        r#"{"device_token":"cccccccccccccccccccccccccccccccc","widgets":[{"widget":"clock"}]}"#;
    assert_eq!(
        Options::parse(default).unwrap().widgets,
        addon::widgets::Widgets::default()
    );
}
