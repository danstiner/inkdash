//! The weather page's flags: a figure of the house's for each day, shown where it is high.

use protocol::weather::page::{FLAG_MAX, FLAGS_MAX, PAGE_DAYS};
use serde_json::Value;

use super::{any_entity, label, read_list};
use crate::ha::states::{EntityId, States};
use crate::text::cut;

/// A flag as the option `weather_flags` sets it.
#[derive(Clone, PartialEq, Eq)]
pub struct FlagOption {
    pub label: String,
    /// The least whole number that is flagged.
    pub threshold: i64,
    /// The figure's entity for each day, today first.
    pub days: Vec<EntityId>,
}

/// The flags the option lists.
pub fn read_options(option: Option<&Value>) -> Result<Vec<FlagOption>, String> {
    read_list("weather_flags", option, |entry| {
        let threshold = entry.get("threshold").and_then(Value::as_i64);
        let days = entry.get("days").and_then(Value::as_array);
        let days = days.filter(|days| (1..=PAGE_DAYS).contains(&days.len()));
        let days = days.ok_or_else(|| format!("needs days, 1 to {PAGE_DAYS} entities"))?;
        Ok(FlagOption {
            label: label(entry, LABEL_MAX)?,
            threshold: threshold.ok_or("needs a threshold, a whole number")?,
            days: days.iter().map(any_entity).collect::<Result<_, _>>()?,
        })
    })
}

/// Each day's flags, in the order of `options`.
pub fn flags(options: &[FlagOption], states: &States) -> [Vec<String>; PAGE_DAYS] {
    std::array::from_fn(|day| {
        let flags = options.iter().filter_map(|option| {
            let figure: f64 = states.get(option.days.get(day)?)?.state.parse().ok()?;
            let figure = figure.round() as i64;
            let flag = format!("{} {figure}", option.label);
            (figure >= option.threshold).then(|| cut(&flag, FLAG_MAX))
        });
        flags.take(FLAGS_MAX).collect()
    })
}

/// The longest label, in bytes: a flag has room for four digits beside it.
const LABEL_MAX: usize = FLAG_MAX - " 1234".len();

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn option(label: &str, threshold: i64, days: usize) -> Value {
        let days: Vec<_> = (0..days).map(|i| format!("sensor.day_{i}")).collect();
        json!({"label": label, "threshold": threshold, "days": days})
    }

    fn flagged(options: Value, figures: [&str; PAGE_DAYS]) -> [Vec<String>; PAGE_DAYS] {
        let mut states = States::default();
        for (i, figure) in figures.iter().enumerate() {
            let id = format!("sensor.day_{i}");
            states.apply(&json!({"a": {id: {"s": figure, "a": {}, "lc": 0.0, "lu": 0.0}}}));
        }
        flags(&read_options(Some(&options)).unwrap(), &states)
    }

    #[test]
    fn a_day_at_or_over_its_threshold_is_flagged() {
        let figures = ["7.6", "7.4", "unavailable", "11", "12"];
        let days = flagged(json!([option("UV", 8, 4)]), figures);
        // The fifth day has no entity.
        assert_eq!(days.map(|day| day.concat()), ["UV 8", "", "", "UV 11", ""]);
    }

    #[test]
    fn a_day_has_two_flags_at_most_and_each_fits() {
        let options = json!([
            option("Too low", 200, 5),
            option("Smoke", 1, 5),
            option("AQI", 101, 5),
            option("UV", 8, 5)
        ]);
        let [first, second, ..] = flagged(options, ["112", "123456789", "0", "0", "0"]);
        assert_eq!(first, ["Smoke 112", "AQI 112"]);
        assert!(
            second.iter().all(|flag| flag.len() <= FLAG_MAX),
            "{second:?}"
        );
    }

    #[test]
    fn a_wrong_entry_is_refused_by_its_position() {
        for bad in [
            json!({"label": "Hidden house", "threshold": 1, "days": []}),
            json!({"label": "UV", "days": ["sensor.hidden"]}),
            json!({"label": "UV", "threshold": 1, "days": ["hidden house"]}),
            option("UV", 1, PAGE_DAYS + 1),
        ] {
            let options = json!([option("UV", 8, 1), bad]);
            let message = read_options(Some(&options)).err().unwrap();
            assert!(message.contains("weather_flags entry 2"), "{message}");
            assert!(!message.to_lowercase().contains("hidden"), "{message}");
        }
    }
}
