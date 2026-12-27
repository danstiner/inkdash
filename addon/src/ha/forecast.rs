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
    pub temperature: Option<i16>,
    /// The chance of precipitation, in percent.
    pub chance: Option<u8>,
    /// None when the period has no condition, or one that is not a known word.
    pub condition: Option<Condition>,
}

#[derive(Debug, Default, PartialEq)]
pub struct Parsed {
    pub periods: Vec<Period>,
    /// Items without a usable time (before 1970 or after the year 8300) or a day/night flag.
    pub skipped: usize,
    /// Items whose condition is not a known word.
    pub unknown: usize,
    /// Items with a temperature that is not a number, or is out of range; the period is kept
    /// without it.
    pub bad_temperature: usize,
}

/// The periods of a forecast event's `forecast`: none for `null`. The caller has checked that
/// it is a list or `null`.
pub fn parse(items: &Value) -> Parsed {
    let mut parsed = Parsed::default();
    for item in items.as_array().into_iter().flatten() {
        let (Some(start), Some(daytime)) = (start(item), item["is_daytime"].as_bool()) else {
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
        let t = &item["temperature"];
        let temperature = degrees(t);
        parsed.bad_temperature += usize::from(!t.is_null() && temperature.is_none());
        parsed.periods.push(Period {
            start,
            daytime,
            temperature,
            chance: chance(item),
            condition,
        });
    }
    parsed
}

/// The seconds since the epoch a period may start at; others are skipped, so that dates
/// computed from a start stay in range.
const USABLE: std::ops::Range<i64> = 0..200_000_000_000;

/// When an item starts, if it has a usable time.
pub(super) fn start(item: &Value) -> Option<UtcMillis> {
    let start: Timestamp = item["datetime"].as_str()?.parse().ok()?;
    USABLE
        .contains(&start.as_second())
        .then(|| UtcMillis(start.as_millisecond()))
}

/// An item's chance of precipitation; None when it is not a number from 0 to 100.
pub(super) fn chance(item: &Value) -> Option<u8> {
    let chance = item["precipitation_probability"].as_f64()?.round();
    (0.0..=100.0).contains(&chance).then_some(chance as u8)
}

/// Whole degrees of a temperature; None when it is not a number or is out of range.
pub fn degrees(t: &Value) -> Option<i16> {
    let t = t.as_f64()?.round();
    (f64::from(i16::MIN)..=f64::from(i16::MAX))
        .contains(&t)
        .then_some(t as i16)
}

/// A weather entity's condition word; None for a word this build does not know.
pub(super) fn condition(word: &str) -> Option<Condition> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_unknown_word_is_counted_and_is_no_condition() {
        let items = json!([
            {"datetime": "2026-12-12T13:00:00+00:00", "is_daytime": true, "condition": "invented-weather"},
            {"datetime": "2026-12-13T01:00:00+00:00", "is_daytime": false, "condition": "cloudy"},
        ]);
        let parsed = parse(&items);
        assert_eq!(parsed.unknown, 1);
        assert_eq!(parsed.periods[0].condition, None);
        assert_eq!(parsed.periods[1].condition, Some(Condition::Cloudy));
    }

    #[test]
    fn every_known_word_is_its_condition() {
        use Condition::*;
        let words = [
            ("clear-night", ClearNight),
            ("cloudy", Cloudy),
            ("exceptional", Exceptional),
            ("fog", Fog),
            ("hail", Hail),
            ("lightning", Lightning),
            ("lightning-rainy", LightningRainy),
            ("partlycloudy", PartlyCloudy),
            ("pouring", Pouring),
            ("rainy", Rainy),
            ("snowy", Snowy),
            ("snowy-rainy", SnowyRainy),
            ("sunny", Sunny),
            ("windy", Windy),
            ("windy-variant", WindyVariant),
        ];
        let items: Vec<Value> = words
            .iter()
            .map(|(w, _)| json!({"datetime": "2026-12-12T13:00:00+00:00", "is_daytime": true, "condition": w}))
            .collect();
        let parsed = parse(&Value::Array(items));
        assert_eq!(parsed.unknown, 0);
        for ((_, want), got) in words.iter().zip(&parsed.periods) {
            assert_eq!(got.condition, Some(*want));
        }
        assert_eq!(parsed.periods.len(), 15);
    }

    #[test]
    fn a_period_at_an_extreme_time_is_skipped() {
        let items = json!([
            {"datetime": "1969-12-31T00:00:00+00:00", "is_daytime": false},
            {"datetime": "9999-12-31T00:00:00+00:00", "is_daytime": false},
            {"datetime": "2026-12-12T13:00:00+00:00", "is_daytime": true},
        ]);
        let parsed = parse(&items);
        assert_eq!(parsed.skipped, 2);
        assert_eq!(parsed.periods.len(), 1);
    }

    #[test]
    fn a_temperature_that_is_not_a_number_or_out_of_range_is_counted_and_dropped() {
        let at = "2026-12-12T13:00:00+00:00";
        let items = json!([
            {"datetime": at, "is_daytime": true, "temperature": 7.6},
            {"datetime": at, "is_daytime": true, "temperature": 99999},
            {"datetime": at, "is_daytime": true, "temperature": "warm"},
            {"datetime": at, "is_daytime": true, "temperature": null},
            {"datetime": at, "is_daytime": true},
        ]);
        let parsed = parse(&items);
        assert_eq!(parsed.bad_temperature, 2);
        let t: Vec<_> = parsed.periods.iter().map(|p| p.temperature).collect();
        assert_eq!(t, [Some(8), None, None, None, None]);
    }
}
