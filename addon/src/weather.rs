//! The forecast shaped into days, and the current temperature.

use std::collections::BTreeMap;

use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use protocol::weather::{self, DAYS_MAX, Day, Reading, UtcSeconds};

use crate::ha::forecast::{Period, degrees};
use crate::ha::states::State;

/// The forecast from today: `periods` as days, with the entity's reading if there is one.
/// It is rebuilt from what Home Assistant has now and today's date, so the same inputs give
/// the same forecast.
pub fn forecast(
    periods: &[Period],
    today: Date,
    zone: &TimeZone,
    entity: Option<&State>,
) -> weather::Forecast {
    let first = epoch_day(today);
    let by_day = days(periods, zone);
    let mut days = [Day::EMPTY; DAYS_MAX];
    for (i, day) in days.iter_mut().enumerate() {
        if let Some(found) = by_day.get(&(first + i as i32)) {
            *day = *found;
        }
    }
    weather::Forecast {
        date: weather::Date(first),
        days,
        current: entity.and_then(reading),
    }
}

/// The temperature in the entity's state, in whole degrees of Home Assistant's unit, dated by
/// its `last_updated`: Home Assistant's states carry no observation time. That moves only
/// when the state or an attribute changes, so an entity that reports the same values for
/// longer than the device's limit shows a dash there.
///
/// None when the entity is `unavailable` or `unknown`, or has no usable temperature.
pub fn reading(entity: &State) -> Option<Reading> {
    if matches!(entity.state.as_str(), "unavailable" | "unknown") {
        return None;
    }
    Some(Reading {
        degrees: degrees(entity.attributes.get("temperature")?)?,
        observed: UtcSeconds(entity.last_updated.0.div_euclid(1000)),
    })
}

/// True when the entity has a `temperature` that is neither null nor usable.
pub fn temperature_unusable(entity: &State) -> bool {
    match entity.attributes.get("temperature") {
        None | Some(serde_json::Value::Null) => false,
        Some(t) => degrees(t).is_none(),
    }
}

/// A night that starts before this local hour belongs to the day before.
const NIGHT_ENDS_AT: i8 = 6;

/// Each local day with periods, by its number since the epoch.
fn days(periods: &[Period], zone: &TimeZone) -> BTreeMap<i32, Day> {
    let mut paired: BTreeMap<i32, Paired> = BTreeMap::new();
    for period in periods {
        // The parser leaves these out; a period built elsewhere is skipped the same way.
        let Ok(start) = Timestamp::from_millisecond(period.start.0) else {
            continue;
        };
        let local = zone.to_datetime(start);
        let date = local.date();
        if period.daytime {
            paired
                .entry(epoch_day(date))
                .or_default()
                .day
                .get_or_insert(period);
        } else {
            let owner = if local.hour() < NIGHT_ENDS_AT {
                // The parser leaves out periods too early to have a day before.
                let Ok(owner) = date.yesterday() else {
                    continue;
                };
                owner
            } else {
                date
            };
            paired
                .entry(epoch_day(owner))
                .or_default()
                .nights
                .push(period);
        }
    }
    paired.into_iter().map(|(n, p)| (n, p.day())).collect()
}

/// The periods of one local day.
#[derive(Default)]
struct Paired<'p> {
    day: Option<&'p Period>,
    /// Every night; one without a temperature gives a condition but not a low.
    nights: Vec<&'p Period>,
}

impl Paired<'_> {
    /// The high is the first daytime period's, the low the coldest night's. The condition is the
    /// daytime period's, or the coldest night's (the first, if none has a temperature) when
    /// there is no daytime period.
    fn day(&self) -> Day {
        let coldest = self
            .nights
            .iter()
            .copied()
            .filter(|p| p.temperature.is_some())
            .min_by_key(|p| p.temperature);
        Day {
            condition: match self.day {
                Some(day) => day.condition,
                None => coldest
                    .or_else(|| self.nights.first().copied())
                    .and_then(|n| n.condition),
            },
            high: self.day.and_then(|d| d.temperature),
            low: coldest.and_then(|n| n.temperature),
        }
    }
}

/// Days since 1970-01-01.
fn epoch_day(date: Date) -> i32 {
    let epoch = Date::constant(1970, 1, 1);
    epoch
        .until(date)
        .expect("a forecast date is in range")
        .get_days()
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::UtcMillis;
    use protocol::weather::Condition::{self, *};
    use serde_json::json;

    fn zone() -> TimeZone {
        TimeZone::get("America/New_York").unwrap()
    }

    fn at(local: &str) -> Timestamp {
        let t: jiff::civil::DateTime = local.parse().unwrap();
        zone().to_timestamp(t).unwrap()
    }

    fn period(local: &str, daytime: bool, condition: Option<weather::Condition>, t: i16) -> Period {
        Period {
            start: UtcMillis(at(local).as_millisecond()),
            daytime,
            temperature: Some(t),
            condition,
        }
    }

    fn day(c: Option<Condition>, high: Option<i16>, low: Option<i16>) -> Day {
        Day {
            condition: c,
            high,
            low,
        }
    }

    /// Three days of a feed: Thursday 2026-11-26 onward, each day with its night after
    /// midnight, as the feed gives them.
    fn feed() -> Vec<Period> {
        vec![
            period("2026-11-26T06:00", true, Some(Rainy), 54),
            period("2026-11-26T18:00", false, Some(Cloudy), 42),
            period("2026-11-27T00:00", false, Some(Rainy), 41),
            period("2026-11-27T06:00", true, Some(Rainy), 50),
            period("2026-11-27T18:00", false, Some(Cloudy), 40),
            period("2026-11-28T00:00", false, Some(Cloudy), 39),
            period("2026-11-28T06:00", true, Some(Cloudy), 47),
            period("2026-11-28T18:00", false, Some(Cloudy), 38),
            period("2026-11-29T00:00", false, Some(Cloudy), 36),
            period("2026-11-29T06:00", true, Some(PartlyCloudy), 49),
            period("2026-11-30T00:00", false, Some(ClearNight), 38),
        ]
    }

    /// Four days from `days`, the rest empty.
    fn four(days: &[Day]) -> [Day; DAYS_MAX] {
        let mut all = [Day::EMPTY; DAYS_MAX];
        all[..days.len()].copy_from_slice(days);
        all
    }

    /// The forecast on the local date of `now`, which is the first ten characters.
    fn weather(periods: &[Period], now: &str) -> weather::Forecast {
        forecast(periods, now[..10].parse().unwrap(), &zone(), None)
    }

    #[test]
    fn days_pair_by_local_date() {
        let w = weather(&feed(), "2026-11-26T08:00");
        assert_eq!(
            w.date,
            weather::Date(epoch_day("2026-11-26".parse().unwrap()))
        );
        assert_eq!(
            w.days,
            four(&[
                // Thursday's low is the coldest of its evening and the night after midnight.
                day(Some(Rainy), Some(54), Some(41)),
                day(Some(Rainy), Some(50), Some(39)),
                day(Some(Cloudy), Some(47), Some(36)),
                day(Some(PartlyCloudy), Some(49), Some(38)),
            ])
        );
    }

    #[test]
    fn a_night_after_midnight_belongs_to_the_day_before() {
        let p = [
            period("2026-11-26T06:00", true, Some(Sunny), 50),
            period("2026-11-26T18:00", false, Some(Cloudy), 45),
            // 05:59 is still the night before; 06:00 would be the next day's.
            period("2026-11-27T05:59", false, Some(Fog), 30),
            period("2026-11-27T06:00", false, Some(Hail), 20),
        ];
        let w = weather(&p, "2026-11-26T08:00");
        assert_eq!(
            w.days,
            four(&[
                day(Some(Sunny), Some(50), Some(30)),
                day(Some(Hail), None, Some(20)),
            ])
        );
    }

    #[test]
    fn a_night_only_day_takes_the_nights_condition() {
        let p = [period("2026-11-26T18:00", false, Some(Cloudy), 42)];
        let w = weather(&p, "2026-11-26T17:00");
        assert_eq!(w.days, four(&[day(Some(Cloudy), None, Some(42))]));
    }

    #[test]
    fn the_afternoon_drop_leaves_no_high_and_takes_the_coldest_nights_condition() {
        // The feed has dropped Thursday's daytime period; the night is what is left.
        let later: Vec<Period> = feed().into_iter().skip(1).collect();
        let w = weather(&later, "2026-11-26T15:00");
        // The coldest night's condition: the one after midnight, at 41.
        assert_eq!(w.days[0], day(Some(Rainy), None, Some(41)));
        assert_eq!(w.days[1], day(Some(Rainy), Some(50), Some(39)));
    }

    #[test]
    fn a_night_without_a_temperature_still_gives_the_condition() {
        let mut night = period("2026-11-26T18:00", false, Some(Fog), 0);
        night.temperature = None;
        let w = weather(&[night], "2026-11-26T17:00");
        assert_eq!(w.days, four(&[day(Some(Fog), None, None)]));
        // With a colder night that has a temperature, that one gives both.
        let mut unmeasured = period("2026-11-26T18:00", false, Some(Fog), 0);
        unmeasured.temperature = None;
        let measured = period("2026-11-27T00:00", false, Some(Hail), 30);
        let w = weather(&[unmeasured, measured], "2026-11-26T17:00");
        assert_eq!(w.days, four(&[day(Some(Hail), None, Some(30))]));
    }

    #[test]
    fn periods_without_temperatures_give_no_numbers() {
        let mut day_p = period("2026-11-26T06:00", true, Some(Rainy), 0);
        day_p.temperature = None;
        let mut night_p = period("2026-11-27T00:00", false, Some(Cloudy), 0);
        night_p.temperature = None;
        let w = weather(&[day_p, night_p], "2026-11-26T08:00");
        assert_eq!(w.days, four(&[day(Some(Rainy), None, None)]));
    }

    #[test]
    fn an_unknown_condition_is_none() {
        let p = period("2026-11-26T06:00", true, None, 50);
        let w = weather(&[p], "2026-11-26T08:00");
        assert_eq!(w.days, four(&[day(None, Some(50), None)]));
    }

    #[test]
    fn earlier_days_are_dropped() {
        let w = weather(&feed(), "2026-11-28T08:00");
        assert_eq!(
            w.date,
            weather::Date(epoch_day("2026-11-28".parse().unwrap()))
        );
        assert_eq!(w.days[0], day(Some(Cloudy), Some(47), Some(36)));
        assert_eq!(w.days[2], Day::EMPTY);
    }

    #[test]
    fn the_date_is_today() {
        let w = weather(&feed(), "2026-11-26T23:30");
        assert_eq!(
            w.date,
            weather::Date(epoch_day("2026-11-26".parse().unwrap()))
        );
    }

    #[test]
    fn the_fourth_day_is_today_plus_three() {
        let w = weather(&feed(), "2026-11-26T08:00");
        assert_eq!(w.days[3], day(Some(PartlyCloudy), Some(49), Some(38)));
    }

    #[test]
    fn days_past_the_periods_are_empty() {
        let w = weather(&feed(), "2026-11-28T08:00");
        assert_eq!(w.days[2], Day::EMPTY);
        assert_eq!(w.days[3], Day::EMPTY);
    }

    #[test]
    fn the_first_of_two_daytime_periods_on_a_date_is_the_day() {
        let p = [
            period("2026-11-26T06:00", true, Some(Rainy), 54),
            period("2026-11-26T12:00", true, Some(Sunny), 50),
        ];
        let w = weather(&p, "2026-11-26T08:00");
        assert_eq!(w.days[0], day(Some(Rainy), Some(54), None));
    }

    #[test]
    fn the_next_day_shifts_the_days_by_one() {
        let (today, tomorrow) = (
            weather(&feed(), "2026-11-26T08:00"),
            weather(&feed(), "2026-11-27T08:00"),
        );
        assert_eq!(tomorrow.days[..3], today.days[1..]);
        assert_eq!(tomorrow.days[3], Day::EMPTY);
    }

    #[test]
    fn days_past_the_fourth_are_left_out() {
        let p: Vec<Period> = (26..=30)
            .chain(1..=3)
            .map(|d| {
                let (m, d) = if d >= 26 { (11, d) } else { (12, d) };
                period(
                    &format!("2026-{m:02}-{d:02}T06:00"),
                    true,
                    Some(Sunny),
                    40 + d,
                )
            })
            .collect();
        let w = weather(&p, "2026-11-26T08:00");
        assert_eq!(w.days[3].high, Some(40 + 29));
    }

    #[test]
    fn a_day_with_nothing_is_empty_and_the_rest_keep_their_place() {
        // Nothing for Friday: Saturday must still be day 2.
        let p = [
            period("2026-11-26T06:00", true, Some(Rainy), 54),
            period("2026-11-28T06:00", true, Some(Cloudy), 47),
        ];
        let w = weather(&p, "2026-11-26T08:00");
        assert_eq!(
            w.days,
            four(&[
                day(Some(Rainy), Some(54), None),
                Day::EMPTY,
                day(Some(Cloudy), Some(47), None),
            ])
        );
        let bytes = minicbor::to_vec(w).unwrap();
        assert_eq!(minicbor::decode::<weather::Forecast>(&bytes).unwrap(), w);
    }

    #[test]
    fn a_first_day_without_periods_is_a_leading_gap() {
        let w = weather(&feed(), "2026-11-25T08:00");
        assert_eq!(w.days[0], Day::EMPTY);
        assert_eq!(w.days[1], day(Some(Rainy), Some(54), Some(41)));
    }

    #[test]
    fn trailing_days_without_periods_are_empty() {
        let w = weather(&feed(), "2026-11-30T08:00");
        // Only Monday's night after midnight is left, and it belongs to Sunday.
        assert_eq!(w.days, [Day::EMPTY; DAYS_MAX]);
    }

    #[test]
    fn a_clock_change_does_not_move_a_period() {
        // US clocks went forward on 2027-03-14 at 02:00. The night's period at 00:00 that
        // day is before the change, 18:00 after it; both stay with their dates.
        let p = [
            period("2027-03-13T06:00", true, Some(Sunny), 60),
            period("2027-03-13T18:00", false, Some(Cloudy), 45),
            period("2027-03-14T00:00", false, Some(Cloudy), 40),
            period("2027-03-14T06:00", true, Some(Rainy), 55),
            period("2027-03-14T18:00", false, Some(Rainy), 44),
            period("2027-03-15T00:00", false, Some(Rainy), 43),
        ];
        let w = weather(&p, "2027-03-13T08:00");
        assert_eq!(
            w.days,
            four(&[
                day(Some(Sunny), Some(60), Some(40)),
                day(Some(Rainy), Some(55), Some(43)),
            ])
        );
        // As of the evening before, the date is still the 13th, though in UTC it is the 14th.
        let w = weather(&p, "2027-03-13T20:00");
        assert_eq!(
            w.date,
            weather::Date(epoch_day("2027-03-13".parse().unwrap()))
        );
    }

    #[test]
    fn the_same_inputs_give_the_same_forecast() {
        let entity = state_at("cloudy", json!({"temperature": 7}), "2026-11-26T08:00");
        let today = "2026-11-26".parse().unwrap();
        let first = forecast(&feed(), today, &zone(), Some(&entity));
        let again = forecast(&feed(), today, &zone(), Some(&entity));
        assert_eq!(first, again);
    }

    #[test]
    fn current_is_the_entitys_reading() {
        let entity = state_at("cloudy", json!({"temperature": 7.6}), "2026-11-26T08:00");
        let today = "2026-11-26".parse().unwrap();
        let f = forecast(&feed(), today, &zone(), Some(&entity));
        assert_eq!(f.current, reading(&entity));
        assert_eq!(f.current.map(|r| r.degrees), Some(8));
        let bytes = minicbor::to_vec(f).unwrap();
        assert_eq!(minicbor::decode::<weather::Forecast>(&bytes).unwrap(), f);
    }

    #[test]
    fn no_entity_or_no_reading_means_no_current() {
        let today = "2026-11-26".parse().unwrap();
        assert_eq!(forecast(&feed(), today, &zone(), None).current, None);
        let gone = state_at("unavailable", json!({"temperature": 7}), "2026-11-26T08:00");
        assert_eq!(forecast(&feed(), today, &zone(), Some(&gone)).current, None);
    }

    fn state_at(s: &str, attributes: serde_json::Value, local: &str) -> State {
        State {
            last_updated: UtcMillis(at(local).as_millisecond()),
            ..state(s, attributes)
        }
    }

    fn state(s: &str, attributes: serde_json::Value) -> State {
        State {
            state: s.into(),
            attributes: attributes.as_object().unwrap().clone(),
            last_changed: UtcMillis(1_000_000),
            last_updated: UtcMillis(1_797_081_234_567),
        }
    }

    #[test]
    fn the_current_temperature_is_stamped_with_the_states_last_update() {
        let r = reading(&state("cloudy", json!({"temperature": 7.6}))).unwrap();
        assert_eq!(
            r,
            Reading {
                degrees: 8,
                observed: UtcSeconds(1_797_081_234)
            }
        );
        assert_eq!(
            reading(&state("cloudy", json!({"temperature": -3.4})))
                .unwrap()
                .degrees,
            -3
        );
    }

    #[test]
    fn a_temperature_present_but_unusable_is_told_apart() {
        let bad = |t| temperature_unusable(&state("sunny", json!({"temperature": t})));
        assert!(bad(json!("warm")));
        assert!(bad(json!(1e9)));
        assert!(!bad(json!(null)));
        assert!(!bad(json!(7.5)));
        assert!(!temperature_unusable(&state("sunny", json!({}))));
    }

    #[test]
    fn no_current_temperature_for_an_unavailable_entity_or_a_missing_value() {
        assert_eq!(
            reading(&state("unavailable", json!({"temperature": 7}))),
            None
        );
        assert_eq!(reading(&state("unknown", json!({}))), None);
        assert_eq!(reading(&state("sunny", json!({}))), None);
        assert_eq!(reading(&state("sunny", json!({"temperature": null}))), None);
        assert_eq!(reading(&state("sunny", json!({"temperature": 1e9}))), None);
    }
}
