//! The forecast, shaped into days, and the current temperature.

use std::collections::BTreeMap;

use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use protocol::weather::{self, BadDays, DAYS_MAX, Day, Reading, UtcSeconds};

use crate::ha::forecast::{Forecast, Period};
use crate::ha::states::State;

/// A night that starts before this local hour belongs to the day before.
const NIGHT_ENDS_AT: i8 = 6;

/// The last good forecast and the last good reading.
///
/// What Home Assistant says now is `Forecast` (empty for `null`, a missing entity or a lost
/// connection) and `State`. Neither empties what is held, so nothing is ever stamped fresh
/// that Home Assistant did not just give; a restart starts empty and is filled by what Home
/// Assistant gives next.
#[derive(Debug, Default)]
pub struct Held {
    forecast: Option<Given>,
    current: Option<Reading>,
}

#[derive(Debug)]
struct Given {
    as_of: Timestamp,
    periods: Vec<Period>,
}

impl Held {
    /// Takes `latest`, given by Home Assistant at `now`, unless it is empty.
    pub fn forecast_given(&mut self, latest: &Forecast, now: Timestamp) {
        if !latest.periods.is_empty() {
            self.forecast = Some(Given {
                as_of: now,
                periods: latest.periods.clone(),
            });
        }
    }

    /// Takes the reading in the weather entity's state, if it has one now.
    pub fn state_given(&mut self, state: Option<&State>) {
        if let Some(reading) = state.and_then(reading) {
            self.current = Some(reading);
        }
    }

    /// The weather to send; None until a forecast has been given.
    pub fn weather(&self, zone: &TimeZone) -> Option<Weather> {
        let given = self.forecast.as_ref()?;
        Some(Weather::of(&given.periods, given.as_of, zone, self.current))
    }
}

/// A [`weather::Forecast`] that owns its days.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Weather {
    pub as_of: UtcSeconds,
    pub date: weather::Date,
    pub days: Vec<Day>,
    pub current: Option<Reading>,
}

impl Weather {
    /// The days from the house's local date at `as_of`: earlier days are dropped, a day
    /// without periods is a gap, and a trailing gap is left off. A pure function of its
    /// arguments.
    pub fn of(
        periods: &[Period],
        as_of: Timestamp,
        zone: &TimeZone,
        current: Option<Reading>,
    ) -> Weather {
        let today = zone.to_datetime(as_of).date();
        let first = epoch_day(today);
        let paired = pair(periods, zone);
        let mut days: Vec<Day> = (0..DAYS_MAX as i32)
            .map(|i| paired.get(&(first + i)).map_or(GAP, Paired::day))
            .collect();
        while days.last() == Some(&GAP) {
            days.pop();
        }
        Weather {
            as_of: UtcSeconds(as_of.as_second()),
            date: weather::Date(first),
            days,
            current,
        }
    }

    pub fn forecast(&self) -> Result<weather::Forecast<'_>, BadDays> {
        Ok(weather::Forecast {
            as_of: self.as_of,
            date: self.date,
            days: weather::Days::new(&self.days)?,
            current: self.current,
        })
    }
}

/// A day nothing is known about; the device draws no row for it.
const GAP: Day = Day {
    condition: None,
    high: None,
    low: None,
};

/// The periods of one local day.
#[derive(Default)]
struct Paired<'p> {
    day: Option<&'p Period>,
    /// Only the nights with a temperature.
    nights: Vec<&'p Period>,
}

/// By the day's number since the epoch.
fn pair<'p>(periods: &'p [Period], zone: &TimeZone) -> BTreeMap<i32, Paired<'p>> {
    let mut days: BTreeMap<i32, Paired> = BTreeMap::new();
    for period in periods {
        let Ok(start) = Timestamp::from_millisecond(period.start.0) else {
            continue;
        };
        let local = zone.to_datetime(start);
        let date = local.date();
        if period.daytime {
            days.entry(epoch_day(date)).or_default().day = Some(period);
        } else if period.temperature.is_some() {
            let owner = if local.hour() < NIGHT_ENDS_AT {
                date.yesterday().expect("a forecast date has a day before")
            } else {
                date
            };
            days.entry(epoch_day(owner))
                .or_default()
                .nights
                .push(period);
        }
    }
    days
}

impl Paired<'_> {
    /// The high is the daytime period's, the low the coldest night's. The condition is the
    /// daytime period's, or the coldest night's when there is no daytime period.
    fn day(&self) -> Day {
        let coldest = self.nights.iter().copied().min_by_key(|p| p.temperature);
        Day {
            condition: match self.day {
                Some(day) => day.condition,
                None => coldest.and_then(|n| n.condition),
            },
            high: self.day.and_then(|d| degrees(d.temperature)),
            low: coldest.and_then(|n| degrees(n.temperature)),
        }
    }
}

fn degrees(t: Option<i32>) -> Option<i16> {
    i16::try_from(t?).ok()
}

/// Days since 1970-01-01.
fn epoch_day(date: Date) -> i32 {
    let epoch = Date::constant(1970, 1, 1);
    epoch
        .until(date)
        .expect("a forecast date is in range")
        .get_days()
}

/// The temperature in a weather entity's state, in whole degrees of Home Assistant's unit.
///
/// A weather entity has no observation time among its attributes, so the reading is
/// stamped with the state's `last_updated`: when Home Assistant last wrote the state, which
/// a restart of the add-on does not change. (The add-on's own clock would make an old
/// reading look new after a restart.) A state that does not change for a while goes
/// unwritten, so a steady temperature can age out on the device sooner than the station's
/// own report does.
///
/// None when the entity is `unavailable` or `unknown`, or has no usable temperature.
fn reading(state: &State) -> Option<Reading> {
    if matches!(state.state.as_str(), "unavailable" | "unknown") {
        return None;
    }
    let t = state.attributes.get("temperature")?.as_f64()?.round();
    if !(f64::from(i16::MIN)..=f64::from(i16::MAX)).contains(&t) {
        return None;
    }
    Some(Reading {
        degrees: t as i16,
        observed: UtcSeconds(state.last_updated.0.div_euclid(1000)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::UtcMillis;
    use protocol::weather::Condition::*;
    use serde_json::json;

    fn zone() -> TimeZone {
        TimeZone::get("America/Los_Angeles").unwrap()
    }

    fn at(local: &str) -> Timestamp {
        let t: jiff::civil::DateTime = local.parse().unwrap();
        zone().to_timestamp(t).unwrap()
    }

    fn period(local: &str, daytime: bool, condition: Option<weather::Condition>, t: i32) -> Period {
        Period {
            start: UtcMillis(at(local).as_millisecond()),
            daytime,
            temperature: Some(t),
            condition,
        }
    }

    use weather::Condition;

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

    fn weather(periods: &[Period], now: &str) -> Weather {
        Weather::of(periods, at(now), &zone(), None)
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
            [
                // Thursday's low is the coldest of its evening and the night after midnight.
                day(Some(Rainy), Some(54), Some(41)),
                day(Some(Rainy), Some(50), Some(39)),
                day(Some(Cloudy), Some(47), Some(36)),
                day(Some(PartlyCloudy), Some(49), Some(38)),
            ]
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
            [
                day(Some(Sunny), Some(50), Some(30)),
                day(Some(Hail), None, Some(20)),
            ]
        );
    }

    #[test]
    fn a_night_only_day_takes_the_nights_condition() {
        let p = [period("2026-11-26T18:00", false, Some(Cloudy), 42)];
        let w = weather(&p, "2026-11-26T17:00");
        assert_eq!(w.days, [day(Some(Cloudy), None, Some(42))]);
    }

    #[test]
    fn the_afternoon_drop_takes_todays_high_and_its_condition() {
        // The feed has dropped Thursday's daytime period; the night is what is left.
        let later: Vec<Period> = feed().into_iter().skip(1).collect();
        let w = weather(&later, "2026-11-26T15:00");
        // The coldest night's condition: the one after midnight, at 41.
        assert_eq!(w.days[0], day(Some(Rainy), None, Some(41)));
        assert_eq!(w.days[1], day(Some(Rainy), Some(50), Some(39)));
    }

    #[test]
    fn the_result_does_not_depend_on_what_came_before() {
        let early = weather(&feed(), "2026-11-26T08:00");
        let again = weather(&feed(), "2026-11-26T08:00");
        assert_eq!(early, again);
    }

    #[test]
    fn periods_without_temperatures_give_no_numbers() {
        let mut day_p = period("2026-11-26T06:00", true, Some(Rainy), 0);
        day_p.temperature = None;
        let mut night_p = period("2026-11-27T00:00", false, Some(Cloudy), 0);
        night_p.temperature = None;
        let w = weather(&[day_p, night_p], "2026-11-26T08:00");
        assert_eq!(w.days, [day(Some(Rainy), None, None)]);
    }

    #[test]
    fn an_unknown_condition_is_none() {
        let mut p = period("2026-11-26T06:00", true, None, 50);
        p.condition = None;
        let w = weather(&[p], "2026-11-26T08:00");
        assert_eq!(w.days, [day(None, Some(50), None)]);
    }

    #[test]
    fn earlier_days_are_dropped() {
        let w = weather(&feed(), "2026-11-28T08:00");
        assert_eq!(
            w.date,
            weather::Date(epoch_day("2026-11-28".parse().unwrap()))
        );
        assert_eq!(w.days.len(), 2);
        assert_eq!(w.days[0], day(Some(Cloudy), Some(47), Some(36)));
    }

    #[test]
    fn the_date_is_the_houses_at_as_of() {
        // 23:30 in the house is already the next day in UTC.
        let w = weather(&feed(), "2026-11-26T23:30");
        assert_eq!(
            w.date,
            weather::Date(epoch_day("2026-11-26".parse().unwrap()))
        );
        assert_eq!(w.as_of, UtcSeconds(at("2026-11-26T23:30").as_second()));
    }

    #[test]
    fn more_than_five_days_are_trimmed_to_five() {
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
        assert_eq!(w.days.len(), 5);
        assert_eq!(w.days[4].high, Some(40 + 30));
        assert!(w.forecast().is_ok());
    }

    #[test]
    fn a_gap_is_a_day_with_nothing_so_the_rest_keep_their_place() {
        // Nothing for Friday: Saturday must still be day 2.
        let p = [
            period("2026-11-26T06:00", true, Some(Rainy), 54),
            period("2026-11-28T06:00", true, Some(Cloudy), 47),
        ];
        let w = weather(&p, "2026-11-26T08:00");
        assert_eq!(
            w.days,
            [
                day(Some(Rainy), Some(54), None),
                day(None, None, None),
                day(Some(Cloudy), Some(47), None),
            ]
        );
        let sent = w.forecast().unwrap();
        // Decoded, Saturday is still the third day of the forecast.
        let bytes = minicbor::to_vec(sent).unwrap();
        let sent: weather::Forecast = minicbor::decode(&bytes).unwrap();
        assert_eq!(sent.days.iter().count(), 3);
        let first = i64::from(sent.date.0);
        let saturday = sent.days.iter().position(|d| d.high == Some(47)).unwrap();
        assert_eq!(
            first + saturday as i64,
            i64::from(epoch_day("2026-11-28".parse().unwrap()))
        );
    }

    #[test]
    fn a_first_day_without_periods_is_a_leading_gap() {
        let w = weather(&feed(), "2026-11-25T08:00");
        assert_eq!(w.days[0], day(None, None, None));
        assert_eq!(w.days[1], day(Some(Rainy), Some(54), Some(41)));
    }

    #[test]
    fn a_trailing_gap_is_left_off() {
        let w = weather(&feed(), "2026-11-30T08:00");
        // Only Monday's night after midnight is left, and it belongs to Sunday.
        assert!(w.days.is_empty());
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
            [
                day(Some(Sunny), Some(60), Some(40)),
                day(Some(Rainy), Some(55), Some(43)),
            ]
        );
        // As of the evening before, the date is still the 13th, though in UTC it is the 14th.
        let w = weather(&p, "2027-03-13T20:00");
        assert_eq!(
            w.date,
            weather::Date(epoch_day("2027-03-13".parse().unwrap()))
        );
    }

    #[test]
    fn an_empty_forecast_is_not_held() {
        let mut held = Held::default();
        let now = at("2026-11-26T08:00");
        let good = Forecast { periods: feed() };
        held.forecast_given(&good, now);
        // `null`, an unavailable entity and a lost connection all arrive as no periods.
        held.forecast_given(&Forecast::default(), at("2026-11-26T09:00"));
        let w = held.weather(&zone()).unwrap();
        assert_eq!(w.as_of, UtcSeconds(now.as_second()));
        assert_eq!(w.days.len(), 4);
    }

    #[test]
    fn nothing_is_held_before_a_forecast() {
        let mut held = Held::default();
        held.forecast_given(&Forecast::default(), at("2026-11-26T09:00"));
        assert_eq!(held.weather(&zone()), None);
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

    #[test]
    fn an_unavailable_entity_keeps_the_last_reading_with_its_own_time() {
        let mut held = Held::default();
        held.forecast_given(&Forecast { periods: feed() }, at("2026-11-26T08:00"));
        held.state_given(Some(&state("cloudy", json!({"temperature": 7}))));
        held.state_given(Some(&state("unavailable", json!({}))));
        held.state_given(None);
        let w = held.weather(&zone()).unwrap();
        assert_eq!(w.current.map(|r| r.degrees), Some(7));
    }

    #[test]
    fn the_weather_encodes_as_a_forecast() {
        let mut w = weather(&feed(), "2026-11-26T08:00");
        w.current = Some(Reading {
            degrees: 8,
            observed: w.as_of,
        });
        let sent = w.forecast().unwrap();
        assert_eq!(sent.days.iter().count(), 4);
        assert_eq!(sent.current, w.current);
    }
}
