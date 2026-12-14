//! The weather entity's twice-daily forecast: the periods as Home Assistant sends them.

use jiff::Timestamp;
use protocol::UtcMillis;
use protocol::weather::Condition;
use serde_json::Value;

/// A day or night period of the forecast.
#[derive(Clone, Debug, PartialEq)]
pub struct Period {
    /// When the period starts.
    pub start: UtcMillis,
    pub daytime: bool,
    /// Whole degrees, in Home Assistant's unit.
    pub temperature: Option<i32>,
    /// None when the period has no condition, or one that is not a known word.
    pub condition: Option<Condition>,
}

/// The latest forecast; empty until one arrives.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Forecast {
    pub periods: Vec<Period>,
}

#[derive(Debug, PartialEq)]
pub struct Parsed {
    pub periods: Vec<Period>,
    /// Items without a time or a day/night flag.
    pub skipped: usize,
    /// Items whose condition is not a known word.
    pub unknown: usize,
}

/// The periods of a forecast event's `forecast`; None for `null`; the caller has checked that it is a list or `null`.
pub fn parse(items: &Value) -> Option<Parsed> {
    let items = items.as_array()?;
    let mut parsed = Parsed {
        periods: Vec::new(),
        skipped: 0,
        unknown: 0,
    };
    for item in items {
        let start = item["datetime"]
            .as_str()
            .and_then(|t| t.parse::<Timestamp>().ok());
        let (Some(start), Some(daytime)) = (start, item["is_daytime"].as_bool()) else {
            parsed.skipped += 1;
            continue;
        };
        let condition = match item["condition"].as_str() {
            None => None,
            Some(word) => {
                let known = condition(word);
                parsed.unknown += usize::from(known.is_none());
                known
            }
        };
        parsed.periods.push(Period {
            start: UtcMillis(start.as_millisecond()),
            daytime,
            temperature: item["temperature"].as_f64().map(|t| t.round() as i32),
            condition,
        });
    }
    Some(parsed)
}

/// A weather entity's condition word; None for a word this build does not know.
fn condition(word: &str) -> Option<Condition> {
    use Condition::*;
    Some(match word {
        "clear-night" => ClearNight,
        "cloudy" => Cloudy,
        "exceptional" => Exceptional,
        "fog" => Fog,
        "hail" => Hail,
        "lightning" => Lightning,
        "lightning-rainy" => LightningRainy,
        "partlycloudy" => PartlyCloudy,
        "pouring" => Pouring,
        "rainy" => Rainy,
        "snowy" => Snowy,
        "snowy-rainy" => SnowyRainy,
        "sunny" => Sunny,
        "windy" => Windy,
        "windy-variant" => WindyVariant,
        _ => return None,
    })
}
