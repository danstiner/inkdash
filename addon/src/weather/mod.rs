//! The forecast shaped into days, and the current temperature.

pub mod alerts;
pub mod flags;
pub mod page;
pub mod readings;

use std::collections::BTreeSet;

use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use protocol::UtcSeconds;
use protocol::weather::{self, DAYS_MAX, Day, Reading};
use serde_json::Value;

use crate::ha::forecast::{Period, degrees};
use crate::ha::states::{EntityId, State};
use crate::text::display;
use crate::widgets::entity_id;
use flags::FlagOption;
use readings::ReadingOption;

/// What the weather page shows besides the weather entity's forecast, as the options set it.
#[derive(Clone, Default)]
pub struct PageSources {
    /// The sensor of the weather alerts.
    pub alerts: Option<EntityId>,
    pub readings: Vec<ReadingOption>,
    pub flags: Vec<FlagOption>,
}

impl PageSources {
    /// The entities it needs the states of, each once.
    pub fn entities(&self) -> BTreeSet<EntityId> {
        let readings = self.readings.iter().map(|reading| &reading.entity);
        let figures = self.flags.iter().flat_map(|flag| &flag.days);
        let entities = self.alerts.iter().chain(readings).chain(figures);
        entities.cloned().collect()
    }
}

/// The entries of the list that the option `name` holds, each as `read` gives it or with what
/// is wrong with it. An error names an entry by its position, and never repeats what it holds.
fn read_list<T>(
    name: &str,
    option: Option<&Value>,
    read: impl Fn(&Value) -> Result<T, String>,
) -> Result<Vec<T>, String> {
    let entries = match option {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Array(entries)) => entries.iter().enumerate(),
        Some(_) => return Err(format!("the option {name} must be a list")),
    };
    entries
        .map(|(i, entry)| {
            read(entry).map_err(|what| format!("the option {name} entry {} {what}", i + 1))
        })
        .collect()
}

/// The entity `id` names, of any domain.
fn any_entity(id: &Value) -> Result<EntityId, String> {
    let domain = id.as_str().and_then(|id| id.split_once('.'));
    let domain = domain.map_or(String::new(), |(domain, _)| format!("{domain}."));
    entity_id(id, &domain, || "needs an entity".into())
}

/// The text `entry` has under `key` as the device draws it, on one line. None for a blank one.
fn text(entry: &Value, key: &str) -> Option<String> {
    let text = one_line(entry.get(key)?.as_str()?);
    (!text.trim().is_empty()).then_some(text)
}

/// The label of `entry`, of at most `most` bytes.
fn label(entry: &Value, most: usize) -> Result<String, String> {
    text(entry, "label")
        .filter(|label| label.len() <= most)
        .ok_or_else(|| format!("needs a label of 1 to {most} bytes"))
}

fn one_line(text: &str) -> String {
    display(&text.replace(char::is_control, " "))
}

/// The forecast from `today`: the periods paired into local days, with the entity's reading if
/// there is one. It reads no clock and keeps nothing, so the same inputs give the same forecast.
pub fn forecast(
    periods: &[Period],
    today: Date,
    zone: &TimeZone,
    entity: Option<&State>,
) -> weather::Forecast<'static> {
    weather::Forecast {
        date: protocol::Date(epoch_day(today)),
        days: pair::<DAYS_MAX>(periods, today, zone).map(|p| p.day()),
        current: entity.and_then(reading),
        page: None,
    }
}

/// The periods of each of `N` local days from `today`.
fn pair<'p, const N: usize>(
    periods: &'p [Period],
    today: Date,
    zone: &TimeZone,
) -> [Paired<'p>; N] {
    let first = epoch_day(today);
    let mut paired = [const {
        Paired {
            day: None,
            nights: Vec::new(),
        }
    }; N];
    for period in periods {
        // A start out of range: the parser leaves these out, and a period built elsewhere is
        // skipped the same way.
        let Ok(start) = Timestamp::from_millisecond(period.start.0) else {
            continue;
        };
        let local = zone.to_datetime(start);
        let night_before = !period.daytime && local.hour() < NIGHT_ENDS_AT;
        let day = epoch_day(local.date()) - i32::from(night_before);
        // Days before today, and past the last one carried, are left out.
        let Some(pair) = usize::try_from(day - first)
            .ok()
            .and_then(|i| paired.get_mut(i))
        else {
            continue;
        };
        if period.daytime {
            pair.day.get_or_insert(period);
        } else {
            pair.nights.push(period);
        }
    }
    paired
}

/// The temperature in the entity's state, in whole degrees of Home Assistant's unit.
///
/// Its `observed` stamp is the later of the state's `last_updated` and `last_reported`: the
/// last time Home Assistant heard from the entity's integration. Home Assistant's states carry
/// no observation time, so it is when the integration reported, not when the weather was
/// measured. `last_updated` moves only when the state or an attribute changes; `last_reported`
/// moves on every report, so an integration that keeps reporting the same values keeps the
/// reading current. Until a read has given a `last_reported`, and after a refused or failed
/// read, the stamp is the last one read, or `last_updated` when none was.
///
/// None when the entity is `unavailable` or `unknown`, or has no usable temperature.
pub fn reading(entity: &State) -> Option<Reading> {
    if matches!(entity.state.as_str(), "unavailable" | "unknown") {
        return None;
    }
    let heard = entity
        .last_reported
        .map_or(entity.last_updated, |r| r.max(entity.last_updated));
    Some(Reading {
        degrees: degrees(entity.attributes.get("temperature")?)?,
        observed: UtcSeconds(heard.0.div_euclid(1000)),
    })
}

/// Where water freezes in the entity's unit of temperature, which its forecasts are in too; the
/// home's may differ. None when it gives no unit, as while it is unavailable.
pub fn freezing(entity: &State) -> Option<i16> {
    let unit = entity.attributes.get("temperature_unit")?.as_str()?;
    Some(if unit == "°F" { 32 } else { 0 })
}

/// `forecast` without its reading when that is stale at `now`. A stale reading counts as no
/// reading, so the device shows no temperature and never an old value as if it were current.
/// The stamp is whatever number Home Assistant gave, so the difference saturates.
pub fn without_stale_reading(
    mut forecast: weather::Forecast<'_>,
    now: Timestamp,
) -> weather::Forecast<'_> {
    let age = |r: &Reading| now.as_second().saturating_sub(r.observed.0);
    forecast.current = forecast.current.filter(|r| age(r) <= READING_STALE_AFTER_S);
    forecast
}

/// How old a reading's `observed` stamp may be before the add-on counts it as no reading. Only
/// the hourly check acts on it, so the temperature is left out at the first check after the last
/// report read is over this old: up to about three hours after the integration last reported.
/// The device's own limit,
/// `protocol::weather::CURRENT_SHOWN_FOR_S`, is much longer.
pub const READING_STALE_AFTER_S: i64 = 2 * 60 * 60;

/// True when the entity has a `temperature` that is neither null nor usable.
pub fn temperature_unusable(entity: &State) -> bool {
    let t = entity.attributes.get("temperature");
    t.is_some_and(|t| !t.is_null() && degrees(t).is_none())
}

/// A night that starts before this local hour belongs to the day before.
const NIGHT_ENDS_AT: i8 = 6;

/// The periods of one local day.
struct Paired<'p> {
    /// The first daytime period.
    day: Option<&'p Period>,
    /// Every night; one without a temperature gives a condition but not a low.
    nights: Vec<&'p Period>,
}

impl Paired<'_> {
    /// The high is the daytime period's, the low the coldest night's. The condition is the
    /// daytime period's, else the coldest night's, else the first night's when none has a
    /// temperature.
    fn day(&self) -> Day {
        let coldest = self
            .nights
            .iter()
            .copied()
            .filter(|n| n.temperature.is_some())
            .min_by_key(|n| n.temperature);
        let named = self.day.or(coldest).or(self.nights.first().copied());
        Day {
            condition: named.and_then(|p| p.condition),
            high: self.day.and_then(|d| d.temperature),
            low: coldest.and_then(|n| n.temperature),
        }
    }
}

/// Days since 1970-01-01.
fn epoch_day(date: Date) -> i32 {
    (date - Date::constant(1970, 1, 1)).get_days()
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

    fn period(local: &str, daytime: bool, condition: Option<Condition>, t: i16) -> Period {
        let start: jiff::civil::DateTime = local.parse().unwrap();
        Period {
            start: UtcMillis(zone().to_timestamp(start).unwrap().as_millisecond()),
            daytime,
            temperature: Some(t),
            chance: None,
            condition,
        }
    }

    /// A period with no temperature.
    fn unmeasured(local: &str, daytime: bool, condition: Condition) -> Period {
        Period {
            temperature: None,
            ..period(local, daytime, Some(condition), 0)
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

    fn date(today: &str) -> protocol::Date {
        protocol::Date(epoch_day(today.parse().unwrap()))
    }

    /// The forecast on the local date `today`, with no entity.
    fn on(today: &str, periods: &[Period]) -> weather::Forecast<'static> {
        forecast(periods, today.parse().unwrap(), &zone(), None)
    }

    #[test]
    fn days_pair_by_local_date() {
        let w = on("2026-11-26", &feed());
        assert_eq!(w.date, date("2026-11-26"));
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
        assert_eq!(
            on("2026-11-26", &p).days,
            four(&[
                day(Some(Sunny), Some(50), Some(30)),
                day(Some(Hail), None, Some(20)),
            ])
        );
    }

    #[test]
    fn the_afternoon_drop_leaves_no_high_and_takes_the_coldest_nights_condition() {
        // The feed has dropped Thursday's daytime period; the night is what is left.
        let w = on("2026-11-26", &feed()[1..]);
        // The coldest night's condition: the one after midnight, at 41.
        assert_eq!(w.days[0], day(Some(Rainy), None, Some(41)));
        assert_eq!(w.days[1], day(Some(Rainy), Some(50), Some(39)));
    }

    #[test]
    fn a_night_without_a_temperature_still_gives_the_condition() {
        let night = unmeasured("2026-11-26T18:00", false, Fog);
        let w = on("2026-11-26", std::slice::from_ref(&night));
        assert_eq!(w.days, four(&[day(Some(Fog), None, None)]));
        // With a colder night that has a temperature, that one gives both.
        let measured = period("2026-11-27T00:00", false, Some(Hail), 30);
        let w = on("2026-11-26", &[night, measured]);
        assert_eq!(w.days, four(&[day(Some(Hail), None, Some(30))]));
        // Periods without temperatures give no numbers.
        let p = [
            unmeasured("2026-11-26T06:00", true, Rainy),
            unmeasured("2026-11-27T00:00", false, Cloudy),
        ];
        let w = on("2026-11-26", &p);
        assert_eq!(w.days, four(&[day(Some(Rainy), None, None)]));
    }

    #[test]
    fn an_unknown_condition_is_none() {
        let p = [period("2026-11-26T06:00", true, None, 50)];
        let w = on("2026-11-26", &p);
        assert_eq!(w.days, four(&[day(None, Some(50), None)]));
    }

    #[test]
    fn earlier_days_are_dropped_and_days_past_the_fourth_are_left_out() {
        let w = on("2026-11-28", &feed());
        assert_eq!(w.date, date("2026-11-28"));
        assert_eq!(
            w.days,
            four(&[
                day(Some(Cloudy), Some(47), Some(36)),
                day(Some(PartlyCloudy), Some(49), Some(38)),
            ])
        );
        // Days past the fourth are left out.
        let p: Vec<Period> = (26..=30)
            .map(|d| period(&format!("2026-11-{d}T06:00"), true, Some(Sunny), 40 + d))
            .collect();
        let w = on("2026-11-26", &p);
        assert_eq!(w.days[3].high, Some(40 + 29));
    }

    #[test]
    fn the_first_of_two_daytime_periods_on_a_date_is_the_day() {
        let p = [
            period("2026-11-26T06:00", true, Some(Rainy), 54),
            period("2026-11-26T12:00", true, Some(Sunny), 50),
        ];
        let w = on("2026-11-26", &p);
        assert_eq!(w.days[0], day(Some(Rainy), Some(54), None));
    }

    #[test]
    fn days_with_nothing_are_empty_and_the_rest_keep_their_place() {
        // Nothing for Friday: Saturday must still be day 2.
        let p = [
            period("2026-11-26T06:00", true, Some(Rainy), 54),
            period("2026-11-28T06:00", true, Some(Cloudy), 47),
        ];
        let w = on("2026-11-26", &p);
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
        // A first day without periods is a leading gap.
        let w = on("2026-11-25", &feed());
        assert_eq!(w.days[0], Day::EMPTY);
        assert_eq!(w.days[1], day(Some(Rainy), Some(54), Some(41)));
        // Days past the periods are empty: only Monday's night after midnight is left, and it
        // belongs to Sunday.
        let w = on("2026-11-30", &feed());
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
        let w = on("2027-03-13", &p);
        assert_eq!(w.date, date("2027-03-13"));
        assert_eq!(
            w.days,
            four(&[
                day(Some(Sunny), Some(60), Some(40)),
                day(Some(Rainy), Some(55), Some(43)),
            ])
        );
    }

    fn state(s: &str, attributes: serde_json::Value) -> State {
        State {
            state: s.into(),
            attributes: attributes.as_object().unwrap().clone(),
            last_changed: UtcMillis(1_000_000),
            last_updated: UtcMillis(1_797_081_234_567),
            last_reported: None,
        }
    }

    #[test]
    fn current_is_the_entitys_reading() {
        let entity = state("cloudy", json!({"temperature": 7.6}));
        let today = "2026-11-26".parse().unwrap();
        let f = forecast(&feed(), today, &zone(), Some(&entity));
        assert_eq!(f.current, reading(&entity));
        assert_eq!(f.current.map(|r| r.degrees), Some(8));
        let bytes = minicbor::to_vec(f).unwrap();
        assert_eq!(minicbor::decode::<weather::Forecast>(&bytes).unwrap(), f);
    }

    #[test]
    fn a_reading_is_stale_once_it_is_more_than_two_hours_old() {
        let now = Timestamp::from_second(1_797_081_234).unwrap();
        // True when a reading of this age is left out.
        let stale = |age: i64| {
            let mut f = on("2026-11-26", &feed());
            f.current = Some(Reading {
                degrees: 7,
                observed: UtcSeconds(now.as_second().saturating_sub(age)),
            });
            let kept = without_stale_reading(f, now);
            assert_eq!(kept.days, f.days);
            kept.current.is_none()
        };
        assert!(!stale(READING_STALE_AFTER_S));
        assert!(stale(READING_STALE_AFTER_S + 1));
        // A stamp ahead of the clock is not stale, and one at either end of the range does
        // not overflow.
        assert!(!stale(-3600));
        assert!(!stale(i64::MIN));
        assert!(stale(i64::MAX));
    }

    #[test]
    fn a_report_after_the_update_dates_the_reading_and_one_before_it_does_not() {
        let mut entity = state("cloudy", json!({"temperature": 7.6}));
        let observed = |entity: &State| reading(entity).unwrap().observed;
        entity.last_reported = Some(UtcMillis(1_797_084_834_999));
        assert_eq!(observed(&entity), UtcSeconds(1_797_084_834));
        entity.last_reported = Some(UtcMillis(1_797_081_000_000));
        assert_eq!(observed(&entity), UtcSeconds(1_797_081_234));
        entity.last_reported = None;
        assert_eq!(observed(&entity), UtcSeconds(1_797_081_234));
        // The reading is rounded, and stamped with the state's last update.
        assert_eq!(
            reading(&entity).unwrap(),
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
    fn an_integration_that_keeps_reporting_keeps_the_reading_current() {
        let (updated, hour) = (1_797_081_234, 3600);
        let mut entity = state("cloudy", json!({"temperature": 7}));
        let today = "2026-11-26".parse().unwrap();
        // Whether the forecast the add-on would send at `at` has a reading.
        let has_reading = |entity: &State, at: i64| {
            let f = forecast(&feed(), today, &zone(), Some(entity));
            let now = Timestamp::from_second(at).unwrap();
            without_stale_reading(f, now).current.is_some()
        };
        // Nothing changed for three hours, and nothing was reported: stale.
        assert!(!has_reading(&entity, updated + 3 * hour));
        // The integration reported an hour ago: current.
        entity.last_reported = Some(UtcMillis((updated + 2 * hour) * 1000));
        assert!(has_reading(&entity, updated + 3 * hour));
        // No report for more than two hours: stale again.
        assert!(has_reading(&entity, updated + 4 * hour));
        assert!(!has_reading(&entity, updated + 4 * hour + 1));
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
        // No entity, or one that is gone, leaves the forecast without a current reading.
        let today = "2026-11-26".parse().unwrap();
        assert_eq!(forecast(&feed(), today, &zone(), None).current, None);
        let gone = state("unavailable", json!({"temperature": 7}));
        assert_eq!(forecast(&feed(), today, &zone(), Some(&gone)).current, None);
    }
}
