use std::path::Path;

use crate::ha::states::EntityId;
use crate::offer::Updates;

/// The shortest `device_token` the add-on accepts.
pub const MIN_TOKEN_LEN: usize = 32;

/// The options the add-on reads from `/data/options.json`.
///
/// `NAMES` lists them; a test holds `config.yaml`'s schema to the same list.
pub struct Options {
    pub device_token: protocol::Secret,
    /// The most detailed lines the log gets.
    pub log_level: log::LevelFilter,
    /// What the add-on hands the device.
    pub updates: Updates,
    /// The weather entity whose forecast the screen shows; none for no weather.
    pub weather_entity: Option<EntityId>,
}

impl Options {
    pub const NAMES: &'static [&'static str] =
        &["device_token", "log_level", "updates", "weather_entity"];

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
        Ok(Self {
            device_token: protocol::Secret::new(token),
            log_level: log_level(&json)?,
            updates: updates(&json)?,
            weather_entity: weather_entity(&json)?,
        })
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

/// None when the option is absent, null or empty. Any other value must be `weather.` followed
/// by the entity's name. The error does not repeat the value, because an entity's name can say
/// where the home is.
fn weather_entity(json: &serde_json::Value) -> Result<Option<EntityId>, String> {
    let refused = || {
        "the option weather_entity must be empty or a weather entity's ID, such as weather.home"
            .to_string()
    };
    match json.get("weather_entity") {
        None | Some(serde_json::Value::Null) => Ok(None),
        Some(serde_json::Value::String(id)) if id.is_empty() => Ok(None),
        Some(serde_json::Value::String(id)) => id
            .strip_prefix("weather.")
            .filter(|name| {
                !name.is_empty()
                    && name
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
            })
            .map(|_| Some(id.clone()))
            .ok_or_else(refused),
        Some(_) => Err(refused()),
    }
}

impl std::fmt::Debug for Options {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Options")
            .field("device_token", &self.device_token)
            .field("log_level", &self.log_level)
            .field("updates", &self.updates)
            .field("weather_entity_set", &self.weather_entity.is_some())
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

    #[test]
    fn the_weather_entity_is_empty_or_a_weather_id() {
        let with = |value: &str| {
            Options::parse(&format!(
                r#"{{"device_token":"{TOKEN}","weather_entity":{value}}}"#
            ))
        };
        let bare = Options::parse(&format!(r#"{{"device_token":"{TOKEN}"}}"#)).unwrap();
        assert_eq!(bare.weather_entity, None);
        assert_eq!(with("null").unwrap().weather_entity, None);
        assert_eq!(with(r#""""#).unwrap().weather_entity, None);
        assert_eq!(
            with(r#""weather.example""#)
                .unwrap()
                .weather_entity
                .as_deref(),
            Some("weather.example")
        );
        assert!(with(r#""weather.example_2""#).is_ok());
        for bad in [
            r#""sensor.example""#,
            r#""weather.""#,
            r#""Weather.Example""#,
            r#"" weather.example""#,
            r#""weather.exam ple""#,
            "7",
        ] {
            let message = with(bad).err().unwrap();
            // Every bad value gets the same message, so the message cannot hold the value.
            assert!(
                message.starts_with("the option weather_entity must be"),
                "{message}"
            );
            assert!(!message.contains("example"), "{message}");
        }
    }

    #[test]
    fn options_never_print_the_weather_entity() {
        let options = Options::parse(&format!(
            r#"{{"device_token":"{TOKEN}","weather_entity":"weather.example"}}"#
        ))
        .unwrap();
        assert!(!format!("{options:?}").contains("weather.example"));
        assert!(!format!("{options:#?}").contains("weather.example"));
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
