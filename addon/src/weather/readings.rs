//! The weather page's readings: entities of the house's, each under a label.

use jiff::Timestamp;
use jiff::tz::TimeZone;
use protocol::weather::page::{LABEL_MAX, READINGS_MAX, VALUE_MAX};
use protocol::write_time;
use serde_json::Value;

use crate::ha::states::{EntityId, States};
use crate::text::{cut, display};
use crate::widgets::entity_id;

/// A reading as the option `weather_readings` sets it.
#[derive(Clone, PartialEq, Eq)]
pub struct ReadingOption {
    pub entity: EntityId,
    /// The attribute that is shown, and not the entity's state.
    pub attribute: Option<String>,
    pub label: String,
    /// What follows a number, in place of the entity's own unit.
    pub unit: Option<String>,
}

/// The readings the option lists. An error names an entry by its position, and never repeats
/// what it holds.
pub fn read_options(option: Option<&Value>) -> Result<Vec<ReadingOption>, String> {
    let refused = |what: &str| format!("the option weather_readings {what}");
    let entries = match option {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(entries) => entries
            .as_array()
            .ok_or_else(|| refused("must be a list"))?,
    };
    if entries.len() > READINGS_MAX {
        return Err(refused(&format!("takes at most {READINGS_MAX} entries")));
    }
    let entries = entries.iter().enumerate();
    entries
        .map(|(i, entry)| {
            let at = |what: &str| refused(&format!("entry {} {what}", i + 1));
            let text = |key: &str| {
                let text = entry.get(key).and_then(Value::as_str).map(one_line);
                text.filter(|text| !text.trim().is_empty())
            };
            let id = entry.get("entity").unwrap_or(&Value::Null);
            let domain = id.as_str().and_then(|id| id.split_once('.'));
            let domain = domain.map_or(String::new(), |(domain, _)| format!("{domain}."));
            Ok(ReadingOption {
                entity: entity_id(id, &domain, || at("needs an entity"))?,
                attribute: text("attribute"),
                label: text("label")
                    .filter(|label| label.len() <= LABEL_MAX)
                    .ok_or_else(|| at(&format!("needs a label of 1 to {LABEL_MAX} bytes")))?,
                unit: text("unit"),
            })
        })
        .collect()
}

/// `text` as the device draws it, on one line.
fn one_line(text: &str) -> String {
    display(&text.replace(char::is_control, " "))
}

/// The value of `option` as it is shown: a dash for one there is none of.
pub fn value(option: &ReadingOption, states: &States, zone: &TimeZone) -> String {
    let entity = states.get(&option.entity);
    let entity = entity.filter(|e| !matches!(e.state.as_str(), "unavailable" | "unknown"));
    let held = entity.and_then(|entity| match &option.attribute {
        Some(name) => match entity.attributes.get(name)? {
            Value::String(text) => Some(text.clone()),
            Value::Number(number) => Some(number.to_string()),
            _ => None,
        },
        None => Some(entity.state.clone()),
    });
    let Some(held) = held else {
        return "\u{2014}".into();
    };
    let shown = if let Some(number) = held.parse().ok().filter(|n: &f64| n.is_finite()) {
        let whole = number.round() as i64;
        let minus = if whole < 0 { "\u{2212}" } else { "" };
        let unit = option.unit.clone().or_else(|| {
            let unit = entity?.attributes.get("unit_of_measurement")?.as_str()?;
            option.attribute.is_none().then(|| own_unit(unit))
        });
        format!(
            "{minus}{}{}",
            whole.unsigned_abs(),
            unit.unwrap_or_default()
        )
    } else if let Ok(at) = held.parse::<Timestamp>() {
        let local = zone.to_datetime(at);
        let mut time = String::new();
        // As the device writes every time while no locale is sent. A String takes any write.
        let minute = local.hour() as u16 * 60 + local.minute() as u16;
        let _ = write_time(&mut time, None, minute, None);
        time
    } else {
        one_line(&held)
    };
    cut(&shown, VALUE_MAX)
}

/// An entity's own unit as it follows a number.
fn own_unit(unit: &str) -> String {
    match unit {
        "°F" | "°C" => "°".into(),
        "%" | "°" => unit.into(),
        _ => format!(" {}", one_line(unit)),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// What is shown for `option` while `sensor.a` has `state` and `attributes`.
    fn shown(option: Value, state: &str, attributes: Value) -> String {
        let mut entry = json!({"entity": "sensor.a", "label": "A"});
        entry
            .as_object_mut()
            .unwrap()
            .extend(option.as_object().unwrap().clone());
        let options = read_options(Some(&json!([entry]))).unwrap();
        let mut states = States::default();
        states.apply(&json!({"a": {"sensor.a": {
            "s": state, "a": attributes, "lc": 0.0, "lu": 0.0,
        }}}));
        value(
            &options[0],
            &states,
            &TimeZone::get("America/New_York").unwrap(),
        )
    }

    #[test]
    fn a_number_is_whole_with_the_entrys_unit_or_the_entitys() {
        assert_eq!(shown(json!({"unit": "%"}), "81.6", json!({})), "82%");
        let own = |unit: &str| shown(json!({}), "-4.6", json!({"unit_of_measurement": unit}));
        assert_eq!(own("°F"), "\u{2212}5°");
        assert_eq!(own("%"), "\u{2212}5%");
        assert_eq!(own("mph"), "\u{2212}5 mph");
        // An attribute has a unit only from its entry.
        let attributes = json!({"dew_point": 43.2, "unit_of_measurement": "%"});
        let dew_point = |option| shown(option, "rainy", attributes.clone());
        assert_eq!(dew_point(json!({"attribute": "dew_point"})), "43");
        let with_unit = json!({"attribute": "dew_point", "unit": "°"});
        assert_eq!(dew_point(with_unit), "43°");
    }

    #[test]
    fn a_time_is_hours_and_minutes_in_the_houses_zone() {
        let sunset = json!({"next_setting": "2026-12-26T21:24:00+00:00"});
        let option = json!({"attribute": "next_setting"});
        assert_eq!(shown(option, "above_horizon", sunset), "16:24");
    }

    #[test]
    fn a_missing_value_is_a_dash_and_a_long_one_is_cut() {
        for state in ["unavailable", "unknown"] {
            assert_eq!(shown(json!({"unit": "%"}), state, json!({})), "\u{2014}");
        }
        for attributes in [json!({}), json!({"a": null})] {
            assert_eq!(
                shown(json!({"attribute": "a"}), "1", attributes),
                "\u{2014}"
            );
        }
        assert_eq!(
            shown(json!({"entity": "sensor.gone"}), "1", json!({})),
            "\u{2014}"
        );
        let long = shown(json!({}), "Unhealthy for\nsensitive groups", json!({}));
        assert!(
            long.len() <= VALUE_MAX && long.starts_with("Unhealt"),
            "{long}"
        );
    }

    #[test]
    fn a_wrong_entry_is_refused_by_its_position() {
        let good = json!({"entity": "sensor.a", "label": "Humidity"});
        let refused = |entries: Value| read_options(Some(&entries)).err().unwrap();
        for bad in [
            json!({"entity": "hidden house", "label": "A"}),
            json!({"entity": "sensor.hidden_house"}),
            json!({"entity": "sensor.hidden_house", "label": "Hidden house humidity"}),
        ] {
            let message = refused(json!([good, bad]));
            assert!(message.contains("weather_readings entry 2"), "{message}");
            assert!(!message.to_lowercase().contains("hidden"), "{message}");
        }
        assert!(refused(json!(vec![good; 7])).contains("weather_readings"));
        assert!(read_options(None).unwrap().is_empty());
    }
}
