//! The weather page's flags: a figure of the house's for each day, shown where it is high.

use jiff::ToSpan;
use jiff::civil::Date;
use protocol::weather::page::{FLAG_MAX, FLAGS_MAX, PAGE_DAYS};
use serde_json::Value;

use super::{any_entity, label, read_list, text};
use crate::ha::states::{EntityId, States};

/// A flag as the option `weather_flags` sets it.
#[derive(Clone, PartialEq, Eq)]
pub struct FlagOption {
    pub label: String,
    /// The least whole number that is flagged.
    pub threshold: i64,
    pub entity: EntityId,
    /// The attribute that lists the figures. The entity's `time` lists their local times.
    pub attribute: String,
}

/// The flags the option lists.
pub fn read_options(option: Option<&Value>) -> Result<Vec<FlagOption>, String> {
    read_list("weather_flags", option, |entry| {
        let threshold = entry.get("threshold").and_then(Value::as_i64);
        Ok(FlagOption {
            label: label(entry, LABEL_MAX)?,
            threshold: threshold.ok_or("needs a threshold, a whole number")?,
            entity: any_entity(entry.get("entity").unwrap_or(&Value::Null))?,
            attribute: text(entry, "attribute").ok_or("needs an attribute")?,
        })
    })
}

/// The flags of each day from `today`, in the order of `options`.
pub fn flags(options: &[FlagOption], states: &States, today: Date) -> [Vec<String>; PAGE_DAYS] {
    std::array::from_fn(|i| {
        let flags = options.iter().filter_map(|option| {
            let day = today.checked_add((i as i64).days()).ok()?;
            let figure = highest(option, states, day)?;
            let flag = format!("{} {figure}", option.label);
            (figure >= option.threshold && flag.len() <= FLAG_MAX).then_some(flag)
        });
        flags.take(FLAGS_MAX).collect()
    })
}

/// The highest figure of `day`, rounded.
fn highest(option: &FlagOption, states: &States, day: Date) -> Option<i64> {
    let attributes = &states.get(&option.entity)?.attributes;
    let list = |name: &str| attributes.get(name)?.as_array();
    let day = day.to_string();
    let highest = list("time")?
        .iter()
        .zip(list(&option.attribute)?)
        .filter(|(time, _)| time.as_str().is_some_and(|time| time.starts_with(&day)))
        .filter_map(|(_, figure)| figure.as_f64())
        .max_by(f64::total_cmp)?;
    Some(highest.round() as i64)
}

/// The longest label, in bytes: a flag has room for four digits beside it.
const LABEL_MAX: usize = FLAG_MAX - " 1234".len();

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const TODAY: Date = Date::constant(2026, 12, 30);

    fn option(label: &str, threshold: i64) -> Value {
        json!({"label": label, "threshold": threshold, "entity": "sensor.a", "attribute": "uv"})
    }

    /// The flags of `options` while `sensor.a` has the figures `uv` at `time`.
    fn flagged(options: Value, time: &[&str], uv: Value) -> [String; PAGE_DAYS] {
        let mut states = States::default();
        states.apply(&json!({"a": {"sensor.a": {
            "s": "1", "a": {"time": time, "uv": uv}, "lc": 0.0, "lu": 0.0,
        }}}));
        let options = read_options(Some(&options)).unwrap();
        flags(&options, &states, TODAY).map(|day| day.join(", "))
    }

    #[test]
    fn a_day_whose_figure_is_at_its_threshold_is_flagged_by_its_date() {
        // Read yesterday, and not again yet.
        let days = [
            "2026-12-29",
            "2026-12-30",
            "2026-12-31",
            "2027-01-01",
            "2027-01-02",
        ];
        let uv = json!([9, 7.6, 7.4, null, 11]);
        let flags = flagged(json!([option("UV", 8)]), &days, uv);
        assert_eq!(flags, ["UV 8", "", "", "UV 11", ""]);
    }

    #[test]
    fn a_day_of_hours_has_its_highest() {
        let hours = ["2026-12-30T22:00", "2026-12-30T23:00", "2026-12-31T00:00"];
        let flags = flagged(json!([option("AQI", 101)]), &hours, json!([112, 40, 100]));
        assert_eq!(flags, ["AQI 112", "", "", "", ""]);
    }

    #[test]
    fn a_day_has_two_flags_at_most_and_none_that_does_not_fit() {
        let options = json!([
            option("Too low", 200_000),
            option("Too big", 1),
            option("Smoke", 1),
            option("AQI", 1),
            option("UV", 1)
        ]);
        let flags = flagged(options, &["2026-12-30"], json!([12345]));
        assert_eq!(flags[0], "Smoke 12345, AQI 12345");
    }

    #[test]
    fn a_wrong_entry_is_refused_by_its_position() {
        for bad in [
            json!({"label": "Hidden house", "threshold": 1, "entity": "sensor.a", "attribute": "uv"}),
            json!({"label": "UV", "entity": "sensor.hidden", "attribute": "uv"}),
            json!({"label": "UV", "threshold": 1, "entity": "sensor.hidden"}),
            json!({"label": "UV", "threshold": 1, "entity": "hidden house", "attribute": "uv"}),
        ] {
            let options = json!([option("UV", 8), bad]);
            let message = read_options(Some(&options)).err().unwrap();
            assert!(message.contains("weather_flags entry 2"), "{message}");
            assert!(!message.to_lowercase().contains("hidden"), "{message}");
        }
    }
}
