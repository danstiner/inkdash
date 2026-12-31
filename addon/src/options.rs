use std::path::Path;

use crate::ha::states::EntityId;
use crate::offer::Updates;
use crate::weather::figures::{self, FigureOption};
use crate::weather::flags::{self, FlagOption};
use crate::widgets::{Widgets, entity_id};

/// The shortest `device_token` the add-on accepts.
pub const MIN_TOKEN_LEN: usize = 32;

/// The options the add-on reads from `/data/options.json`.
///
/// `NAMES` lists them; a test holds `config.yaml`'s schema to the same list. `weather_entity`
/// is no longer read, and is in the schema only so that the options can refuse to start while it
/// is set.
///
/// The option `sources` holds everything the add-on asks that is not Home Assistant: the
/// Hardcover token, Mealie's address and whether Open-Meteo is read. Each is off until it is
/// set, so an empty `sources` asks nobody.
pub struct Options {
    pub device_token: protocol::Secret,
    /// The user's Hardcover API token, for their books.
    pub hardcover_token: Option<protocol::Secret>,
    /// The most detailed lines the log gets.
    pub log_level: log::LevelFilter,
    /// What the add-on hands the device.
    pub updates: Updates,
    /// Mealie's address, for the recipes' photos: no trailing slash.
    pub mealie_url: Option<String>,
    /// Whether the weather widget's hours are read from Open-Meteo, which is told about where
    /// the home is: off unless it is asked for.
    pub open_meteo: bool,
    /// Home Assistant's timer list that the timers are. Without it they are the add-on's own.
    pub timer_list: Option<EntityId>,
    /// The figures the weather page shows beside the weather now.
    pub weather_figures: Vec<FigureOption>,
    /// What the weather page flags a day for.
    pub weather_flags: Vec<FlagOption>,
    /// The sensor of the alerts the weather page shows.
    pub weather_alerts_entity: Option<EntityId>,
    /// What fills the screen's slots.
    pub widgets: Widgets,
}

impl Options {
    pub const NAMES: &'static [&'static str] = &[
        "device_token",
        "log_level",
        "updates",
        "timers_entity",
        "weather_entity",
        "weather_figures",
        "weather_flags",
        "weather_alerts_entity",
        "sources",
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
        let sources = &json["sources"];
        let hardcover_token = sources
            .get("hardcover_token")
            .and_then(|v| v.as_str())
            .filter(|token| !token.is_empty())
            .map(protocol::Secret::new);
        if widgets.showcase.is_some() && hardcover_token.is_none() {
            return Err(
                "the showcase of the option widgets needs hardcover_token in the option sources"
                    .into(),
            );
        }
        let mealie_url = sources
            .get("mealie_url")
            .and_then(|v| v.as_str())
            .map(|url| url.trim_end_matches('/'))
            .filter(|url| !url.is_empty());
        if mealie_url.is_some_and(|url| !url.starts_with("http://") && !url.starts_with("https://"))
        {
            return Err(
                "mealie_url in the option sources takes Mealie's address, such as \
                http://192.168.1.20:9000"
                    .into(),
            );
        }
        let open_meteo = match sources.get("open_meteo") {
            None | Some(serde_json::Value::Null) => false,
            Some(value) => value
                .as_bool()
                .ok_or("open_meteo in the option sources must be true or false")?,
        };
        let alerts = json.get("weather_alerts_entity");
        let alerts = alerts.filter(|value| is_set(Some(value))).map(|value| {
            entity_id(value, "sensor.", || {
                "the option weather_alerts_entity must be a sensor, such as sensor.nws_alerts"
                    .into()
            })
        });
        let timer_list = json
            .get("timers_entity")
            .filter(|entity| is_set(Some(entity)))
            .map(|entity| {
                entity_id(entity, "timer_list.", || {
                    "the option timers_entity takes a timer list entity's ID such as \
                    timer_list.kitchen_timers"
                        .into()
                })
            })
            .transpose()?;
        Ok(Self {
            device_token: protocol::Secret::new(token),
            hardcover_token,
            log_level: log_level(&json)?,
            updates: updates(&json)?,
            mealie_url: mealie_url.map(Into::into),
            open_meteo,
            timer_list,
            weather_figures: figures::read_options(json.get("weather_figures"))?,
            weather_flags: flags::read_options(json.get("weather_flags"))?,
            weather_alerts_entity: alerts.transpose()?,
            widgets,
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
            .field("hardcover_token", &self.hardcover_token)
            .field("log_level", &self.log_level)
            .field("updates", &self.updates)
            .field("mealie_url", &self.mealie_url)
            .field("open_meteo", &self.open_meteo)
            .field("weather_figures", &self.weather_figures.len())
            .field("weather_flags", &self.weather_flags.len())
            .field("weather_alerts", &self.weather_alerts_entity.is_some())
            .field("widgets", &self.widgets)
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
    fn the_timer_list_is_a_timer_list_entity_or_none() {
        let read = |entity: &str| {
            Options::parse(&format!(
                r#"{{"device_token":"{TOKEN}","timers_entity":"{entity}"}}"#
            ))
        };
        assert_eq!(read("").unwrap().timer_list, None);
        let list = read("timer_list.invented").unwrap().timer_list;
        assert_eq!(list.as_deref(), Some("timer_list.invented"));
        let other = read("weather.hidden_house").err().unwrap();
        assert!(other.contains("timer list"), "{other}");
        assert!(!other.contains("hidden_house"), "{other}");
    }

    #[test]
    fn a_missing_or_short_token_stops_the_start_without_printing_it() {
        for text in ["{}", r#"{"device_token":""}"#, r#"{"device_token":7}"#] {
            let message = Options::parse(text).err().unwrap();
            assert!(message.contains("device_token"), "{message}");
        }
        let gone = Options::read(Path::new("/nonexistent/options.json")).err();
        assert!(gone.is_some_and(|m| m.contains("cannot read")));
        // A short token is refused, and not repeated.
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
    fn without_widgets_the_clock_is_alone() {
        let bare = Options::parse(&format!(r#"{{"device_token":"{TOKEN}"}}"#)).unwrap();
        assert_eq!(bare.widgets, Widgets::default());
        assert!(bare.widgets.clock && bare.widgets.weather.is_none());
        assert!(bare.widgets.calendars.is_empty());
        assert_eq!(with_widgets("null").unwrap().widgets, Widgets::default());
        // A refusal of the widgets stops the start.
        let message = with_widgets(r#"[{"widget": "hidden_house"}]"#)
            .err()
            .unwrap();
        assert!(message.starts_with("the option widgets"), "{message}");
        assert!(!message.contains("hidden_house"), "{message}");
        // The default in config.yaml.
        let default = with_widgets(r#"[{"widget": "clock"}]"#).unwrap();
        assert_eq!(default.widgets, Widgets::default());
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
    fn options_never_print_the_token_or_the_widgets_ids() {
        let both = format!(
            r#"{{"device_token":"{TOKEN}","sources":{{"hardcover_token":"books-{TOKEN}"}}}}"#
        );
        let options = Options::parse(&both).unwrap();
        assert!(options.hardcover_token.is_some());
        assert!(!format!("{options:?}").contains(TOKEN));
        assert!(!format!("{options:#?}").contains(TOKEN));
        let options = with_widgets(EXAMPLE).unwrap();
        for text in [format!("{options:?}"), format!("{options:#?}")] {
            assert!(!text.contains("weather.example"), "{text}");
            assert!(!text.contains("calendar.one"), "{text}");
        }
        // A parse error from a malformed file doesn't quote the file either.
        let message = Options::parse(&format!(r#"{{"device_token":"{TOKEN}""#))
            .err()
            .unwrap();
        assert!(!message.contains(TOKEN));
    }
}
