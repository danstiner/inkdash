use std::path::Path;

use crate::offer::Updates;
use crate::photo::MealieUrl;
use crate::widgets::Widgets;

/// The shortest `device_token` the add-on accepts.
pub const MIN_TOKEN_LEN: usize = 32;

/// The options the add-on reads from `/data/options.json`.
///
/// `NAMES` lists them; a test holds `config.yaml`'s schema to the same list. `weather_entity`
/// is no longer read, and is in the schema only so that the options can refuse to start while it
/// is set.
pub struct Options {
    pub device_token: protocol::Secret,
    /// The most detailed lines the log gets.
    pub log_level: log::LevelFilter,
    /// What the add-on hands the device.
    pub updates: Updates,
    /// What fills the screen's slots.
    pub widgets: Widgets,
    /// Where recipe pictures are fetched from, if anywhere.
    pub mealie_url: Option<MealieUrl>,
}

impl Options {
    pub const NAMES: &'static [&'static str] = &[
        "device_token",
        "log_level",
        "updates",
        "mealie_url",
        "weather_entity",
        "widgets",
    ];

    pub fn read(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("cannot read the options at {}: {e}", path.display()))?;
        Self::parse(&text)
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        // serde_json's message can quote the input, so it is not passed on.
        let json: serde_json::Value =
            serde_json::from_str(text).map_err(|_| "the options are not valid JSON".to_string())?;
        let token = json
            .get("device_token")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if token.is_empty() {
            return Err("the option device_token is not set".into());
        }
        if token.chars().count() < MIN_TOKEN_LEN {
            return Err(format!(
                "the option device_token is too short: it needs at least {MIN_TOKEN_LEN} characters"
            ));
        }
        if is_set(json.get("weather_entity")) {
            return Err(
                "the option weather_entity has moved into the option widgets: clear it, and \
                set the entry at position 2 to widget: weather, entity: ..."
                    .into(),
            );
        }
        let widgets = Widgets::read(json.get("widgets"))?;
        let mealie_url = match json.get("mealie_url") {
            None | Some(serde_json::Value::Null) => None,
            Some(serde_json::Value::String(text)) if text.is_empty() => None,
            Some(serde_json::Value::String(text)) => Some(MealieUrl::parse(text)?),
            Some(_) => return Err("the option mealie_url must be text".into()),
        };
        Ok(Self {
            device_token: protocol::Secret::new(token),
            log_level: log_level(&json)?,
            updates: updates(&json)?,
            widgets,
            mealie_url,
        })
    }
}

/// Whether the option holds a value: not absent, null or an empty string.
fn is_set(value: Option<&serde_json::Value>) -> bool {
    match value {
        None | Some(serde_json::Value::Null) => false,
        Some(serde_json::Value::String(text)) => !text.is_empty(),
        Some(_) => true,
    }
}

/// The levels the option offers, by the names Home Assistant's own add-ons use.
const LOG_LEVELS: [(&str, log::LevelFilter); 4] = [
    ("debug", log::LevelFilter::Debug),
    ("info", log::LevelFilter::Info),
    ("warning", log::LevelFilter::Warn),
    ("error", log::LevelFilter::Error),
];

/// `info` when the option is absent.
fn log_level(json: &serde_json::Value) -> Result<log::LevelFilter, String> {
    let Some(value) = json.get("log_level") else {
        return Ok(log::LevelFilter::Info);
    };
    value
        .as_str()
        .and_then(|name| LOG_LEVELS.iter().find(|(n, _)| *n == name))
        .map(|(_, level)| *level)
        .ok_or_else(|| "the option log_level must be debug, info, warning or error".into())
}

/// `packs` when the option is absent.
fn updates(json: &serde_json::Value) -> Result<Updates, String> {
    match json.get("updates") {
        None => Ok(Updates::Packs),
        Some(v) => match v.as_str() {
            Some("off") => Ok(Updates::Off),
            Some("packs") => Ok(Updates::Packs),
            Some("all") => Ok(Updates::All),
            _ => Err("the option updates must be off, packs or all".into()),
        },
    }
}

impl std::fmt::Debug for Options {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Options")
            .field("device_token", &self.device_token)
            .field("log_level", &self.log_level)
            .field("updates", &self.updates)
            .field("widgets", &self.widgets)
            .field("mealie_url", &self.mealie_url)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // An invented value, not a real token.
    const TOKEN: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    #[test]
    fn options_are_read() {
        let dir = std::env::temp_dir().join(format!("addon-options-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("options.json");
        std::fs::write(&path, format!(r#"{{"device_token":"{TOKEN}"}}"#)).unwrap();
        let options = Options::read(&path).unwrap();
        assert_eq!(options.device_token.expose(), TOKEN);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_missing_token_stops_the_start_without_printing_it() {
        for text in ["{}", r#"{"device_token":""}"#, r#"{"device_token":7}"#] {
            let message = Options::parse(text).err().unwrap();
            assert!(message.contains("device_token"), "{message}");
        }
        let gone = Options::read(Path::new("/nonexistent/options.json")).err();
        assert!(gone.is_some_and(|m| m.contains("cannot read")));
    }

    #[test]
    fn a_short_token_is_refused() {
        let short = "b".repeat(MIN_TOKEN_LEN - 1);
        let message = Options::parse(&format!(r#"{{"device_token":"{short}"}}"#))
            .err()
            .unwrap();
        assert!(message.contains("device_token"), "{message}");
        assert!(!message.contains(&short), "{message}");
        assert!(
            Options::parse(&format!(
                r#"{{"device_token":"{}"}}"#,
                "b".repeat(MIN_TOKEN_LEN)
            ))
            .is_ok()
        );
    }

    #[test]
    fn the_log_level_defaults_to_info_and_takes_the_four_names() {
        let with = |level: &str| {
            Options::parse(&format!(
                r#"{{"device_token":"{TOKEN}","log_level":"{level}"}}"#
            ))
        };
        assert_eq!(
            Options::parse(&format!(r#"{{"device_token":"{TOKEN}"}}"#))
                .unwrap()
                .log_level,
            log::LevelFilter::Info
        );
        assert_eq!(with("debug").unwrap().log_level, log::LevelFilter::Debug);
        assert_eq!(with("warning").unwrap().log_level, log::LevelFilter::Warn);
        assert_eq!(with("error").unwrap().log_level, log::LevelFilter::Error);
        let message = with("loud").err().unwrap();
        assert!(message.contains("log_level"), "{message}");
    }

    #[test]
    fn updates_defaults_to_packs_and_takes_the_three_names() {
        let with = |value: &str| {
            Options::parse(&format!(
                r#"{{"device_token":"{TOKEN}","updates":"{value}"}}"#
            ))
        };
        let bare = Options::parse(&format!(r#"{{"device_token":"{TOKEN}"}}"#)).unwrap();
        assert_eq!(bare.updates, Updates::Packs);
        assert_eq!(with("off").unwrap().updates, Updates::Off);
        assert_eq!(with("packs").unwrap().updates, Updates::Packs);
        assert_eq!(with("all").unwrap().updates, Updates::All);
        for bad in ["apps", "", "ALL"] {
            let message = with(bad).err().unwrap();
            assert!(message.contains("updates"), "{message}");
        }
        let number = Options::parse(&format!(r#"{{"device_token":"{TOKEN}","updates":1}}"#));
        assert!(number.is_err());
    }

    /// The options with `widgets` as given.
    fn with_widgets(widgets: &str) -> Result<Options, String> {
        Options::parse(&format!(
            r#"{{"device_token":"{TOKEN}","widgets":{widgets}}}"#
        ))
    }

    const EXAMPLE: &str = r#"[
        {"widget": "clock"},
        {"widget": "weather", "entity": "weather.example"},
        {"widget": "calendar", "calendars": ["calendar.one", "calendar.two"]},
        {}, {}, {},
        {"widget": "calendar", "calendars": ["calendar.three"]}
    ]"#;

    #[test]
    fn the_widgets_example_is_read() {
        let widgets = with_widgets(EXAMPLE).unwrap().widgets;
        assert!(widgets.clock);
        assert_eq!(widgets.weather.as_deref(), Some("weather.example"));
        assert_eq!(widgets.calendars.len(), 2);
        assert_eq!(
            widgets.calendar_entities(),
            ["calendar.one", "calendar.two", "calendar.three"]
        );
    }

    #[test]
    fn without_widgets_the_clock_is_alone() {
        let bare = Options::parse(&format!(r#"{{"device_token":"{TOKEN}"}}"#)).unwrap();
        assert_eq!(bare.widgets, Widgets::default());
        assert!(bare.widgets.clock && bare.widgets.weather.is_none());
        assert!(bare.widgets.calendars.is_empty());
        assert_eq!(with_widgets("null").unwrap().widgets, Widgets::default());
        // The default in config.yaml.
        let default = with_widgets(r#"[{"widget": "clock"}]"#).unwrap();
        assert_eq!(default.widgets, Widgets::default());
    }

    #[test]
    fn each_widgets_refusal_stops_the_start_without_the_value() {
        let refused = [
            r#"{"top_1": {"widget": "clock"}}"#,
            r#"[{"widget": "hidden_house"}]"#,
            r#"[{}, {}, {"widget": "weather", "entity": "weather.hidden_house"}]"#,
            r#"[{"widget": "calendar", "calendars": ["calendar.hidden_house"]}]"#,
            r#"[{}, {}, {}, {}, {}, {}, {}, {}, {"widget": "clock"}]"#,
            r#"[{}, {}, {"widget": "calendar", "calendars": []}]"#,
            r#"[{}, {}, {"widget": "calendar", "calendars": ["sensor.hidden_house"]}]"#,
            r#"[{}, {}, {}, {}, {}, {}, {}, {}, {}, {}]"#,
            r#""hidden_house""#,
        ];
        for widgets in refused {
            let message = with_widgets(widgets).err().unwrap();
            assert!(message.starts_with("the option widgets"), "{message}");
            assert!(!message.contains("hidden_house"), "{message}");
        }
    }

    #[test]
    fn a_weather_entity_stops_the_start() {
        let with = |entity: &str, widgets: &str| {
            Options::parse(&format!(
                r#"{{"device_token":"{TOKEN}","weather_entity":{entity},"widgets":{widgets}}}"#
            ))
        };
        for widgets in ["null", "[]", r#"[{"widget": "clock"}]"#, EXAMPLE] {
            let message = with(r#""weather.hidden_house""#, widgets).err().unwrap();
            assert!(
                message.starts_with("the option weather_entity"),
                "{message}"
            );
            assert!(
                message.contains("widgets") && message.contains("position 2"),
                "{message}"
            );
            assert!(!message.contains("hidden_house"), "{message}");
        }
        // Empty or null is not set.
        for entity in [r#""""#, "null"] {
            assert!(with(entity, EXAMPLE).is_ok(), "{entity}");
        }
    }

    #[test]
    fn options_never_print_the_widgets_ids() {
        let options = with_widgets(EXAMPLE).unwrap();
        for text in [format!("{options:?}"), format!("{options:#?}")] {
            assert!(!text.contains("weather.example"), "{text}");
            assert!(!text.contains("calendar.one"), "{text}");
        }
    }

    #[test]
    fn the_mealie_url_is_read_over_plain_http_or_left_empty() {
        let with = |url: &str| {
            Options::parse(&format!(
                r#"{{"device_token":"{TOKEN}","mealie_url":{url}}}"#
            ))
        };
        for none in ["null", r#""""#] {
            assert_eq!(with(none).unwrap().mealie_url, None, "{none}");
        }
        let read = |text: &str| with(&format!("{text:?}")).unwrap().mealie_url.unwrap();
        assert_eq!(read("http://mealie.lan"), read("http://mealie.lan:80/"));
        assert_eq!(read("http://10.0.0.5:9000/").host_port(), "10.0.0.5:9000");
        assert_eq!(read("http://[fd00::5]:9000").host_port(), "[fd00::5]:9000");
        assert_ne!(read("http://mealie.lan/kitchen"), read("http://mealie.lan"));
        assert_eq!(
            read("http://mealie.lan/kitchen//"),
            read("http://mealie.lan/kitchen")
        );
        for refused in [
            "\"https://mealie.lan\"",
            "\"mealie.lan\"",
            "\"http://\"",
            "\"http://:9000\"",
            "\"http://mealie.lan:nine\"",
            "\"http://user:hidden_house@mealie.lan\"",
            "\"http://mealie.lan/?token=hidden_house\"",
            "\"http://mealie.lan/a b\"",
            "\"http://fd00::5\"",
            "\"http://fd00::5:9000\"",
            "\"http://[fd00::5\"",
            "\"http://fd00::5]\"",
            "\"http://mealie.lan]\"",
            "\"http://[mealie.lan]\"",
            "\"http://[fd00::5]x\"",
            "\"http://mealie.lan/caf\u{e9}\"",
            "\"http://caf\u{e9}.lan\"",
            "5",
        ] {
            let message = with(refused).err().unwrap();
            assert!(message.starts_with("the option mealie_url"), "{message}");
            assert!(!message.contains("hidden_house"), "{message}");
        }
    }

    #[test]
    fn options_never_print_the_token() {
        let options = Options::parse(&format!(r#"{{"device_token":"{TOKEN}"}}"#)).unwrap();
        assert!(!format!("{options:?}").contains(TOKEN));
        assert!(!format!("{options:#?}").contains(TOKEN));
        // A parse error from a malformed file doesn't quote the file either.
        let message = Options::parse(&format!(r#"{{"device_token":"{TOKEN}""#))
            .err()
            .unwrap();
        assert!(!message.contains(TOKEN));
    }
}
