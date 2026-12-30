//! The weather entity's hourly forecast: the hours as Home Assistant sends them.

use protocol::UtcMillis;
use protocol::weather::Condition;
use serde_json::Value;

use super::forecast::{chance, condition, degrees, start};

#[derive(Clone, Debug, PartialEq)]
pub struct Hour {
    pub start: UtcMillis,
    /// Whole degrees, in Home Assistant's unit.
    pub temperature: Option<i16>,
    /// The chance of precipitation, in percent.
    pub chance: Option<u8>,
    pub condition: Option<Condition>,
}

/// The hours of a forecast event's `forecast`, none for `null`. An item without a usable time
/// is left out, and an unusable value is none.
pub fn parse(items: &Value) -> Vec<Hour> {
    let items = items.as_array().into_iter().flatten();
    items
        .filter_map(|item| {
            Some(Hour {
                start: start(item)?,
                temperature: degrees(&item["temperature"]),
                chance: chance(item),
                condition: item["condition"].as_str().and_then(condition),
            })
        })
        .collect()
}
