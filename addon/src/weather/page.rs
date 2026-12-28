//! The weather page's data, shaped from the hourly and the twice-daily forecast.

use jiff::civil::Time;
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};
use protocol::UtcSeconds;
use protocol::weather::Condition;
use protocol::weather::page::{
    Alert, HOURS_MAX, NO_CONDITION, PAGE_DAYS, Packed, Page, PageDay, Reading, Scale, Step,
};

use super::alerts::AlertBuilt;
use super::{Paired, pair};
use crate::ha::forecast::Period;
use crate::ha::hourly::Hour;

/// A page as it is sent, which is also how two are compared.
#[derive(Clone, Debug, PartialEq)]
pub struct Built(Vec<u8>);

impl Built {
    pub fn page(&self) -> Option<Packed<'_>> {
        minicbor::decode(&self.0).ok()
    }
}

pub struct Inputs<'a> {
    pub hours: &'a [Hour],
    pub periods: &'a [Period],
    pub zone: &'a TimeZone,
    pub now: Timestamp,
    /// Where water freezes in Home Assistant's unit.
    pub freezing: i16,
    pub alerts: &'a [AlertBuilt],
    /// Each reading's label and value.
    pub readings: &'a [(&'a str, String)],
    pub flags: &'a [Vec<String>; PAGE_DAYS],
}

const HOUR_MS: i64 = 3_600_000;
/// The shade of a bar whose height is a chance: what a chance of half is drawn in.
const CHANCE_LEVEL: u8 = 6;
/// A certain hour's bar, which ends on the scale's higher rule.
const CERTAIN_HEIGHT: u32 = 204;

/// The page at `now`: the hours from the one in progress to the first gap or the end of the
/// fifth local day, and the five days. None when none of those hours has a temperature. It
/// reads no clock and keeps nothing.
pub fn build(inputs: &Inputs<'_>) -> Option<Built> {
    let now = inputs.now.as_millisecond();
    let today = inputs.zone.to_datetime(inputs.now).date();
    let end = today.checked_add((PAGE_DAYS as i64).days()).ok()?;
    let end = inputs.zone.to_timestamp(end.to_datetime(Time::midnight()));
    let end = end.ok()?.as_millisecond();

    let from = inputs
        .hours
        .iter()
        .position(|h| h.start.0 + HOUR_MS > now && h.temperature.is_some())?;
    let first = inputs.hours[from].start.0;
    let (hours, degrees): (Vec<&Hour>, Vec<i16>) = (0..HOURS_MAX as i64)
        .map(|i| first + i * HOUR_MS)
        .take_while(|start| *start < end)
        .zip(&inputs.hours[from..])
        .map_while(|(start, hour)| {
            Some((hour, hour.temperature.filter(|_| hour.start.0 == start)?))
        })
        .unzip();
    if hours.is_empty() {
        return None;
    }

    let conditions: Vec<u8> = hours
        .iter()
        .map(|h| h.condition.map_or(NO_CONDITION, |c| c as u8))
        .collect();
    // Steps have no gaps, so they end where a chance is not known.
    let steps: Vec<Step> = hours
        .iter()
        .map_while(|h| {
            Some(Step {
                hours: 1,
                height: (u32::from(h.chance?) * CERTAIN_HEIGHT / 100) as u8,
                level: CHANCE_LEVEL,
                snow: matches!(h.condition, Some(Condition::Snowy | Condition::SnowyRainy)),
            })
        })
        .collect();
    let days: [Paired<'_>; PAGE_DAYS] = pair(inputs.periods, today, inputs.zone);
    let first = UtcSeconds(first.div_euclid(1000));
    let alerts: Vec<Alert<'_>> = inputs
        .alerts
        .iter()
        .map(|alert| Alert {
            name: &alert.name,
            starts: alert.starts,
            ends: alert.ends,
            text: &alert.text,
        })
        .collect();
    let readings: Vec<Reading<'_>> = inputs
        .readings
        .iter()
        .map(|(label, value)| Reading { label, value })
        .collect();
    let page = Page {
        first_hour: first,
        degrees: degrees.as_slice().into(),
        conditions: &conditions,
        days: std::array::from_fn(|i| day(&days[i], &inputs.flags[i], now)),
        first_step: first,
        steps: steps.as_slice().into(),
        scale: Scale {
            caption: "Chance",
            low: "50%",
            high: "100%",
        },
        freezing: inputs.freezing,
        readings: readings.as_slice().into(),
        alerts: alerts.as_slice().into(),
    };
    minicbor::to_vec(page).ok().map(Built)
}

/// A day column. A daytime that is over gives neither its icon nor its chance.
fn day<'a>(paired: &Paired<'_>, flags: &'a [String], now: i64) -> PageDay<'a> {
    let nights = &paired.nights;
    let daytime = paired.day.filter(|day| {
        let ends = nights
            .first()
            .map_or(day.start.0 + 12 * HOUR_MS, |n| n.start.0);
        now < ends
    });
    PageDay {
        day: daytime.and_then(|d| d.condition),
        night: nights.first().and_then(|n| n.condition),
        chance: daytime
            .into_iter()
            .chain(nights.iter().copied())
            .filter_map(|p| p.chance)
            .max(),
        total: "",
        flags: std::array::from_fn(|i| flags.get(i).map_or("", String::as_str)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::UtcMillis;
    use protocol::weather::Condition::{self, *};

    const NOW: &str = "2026-11-26T11:40";

    fn zone() -> TimeZone {
        TimeZone::get("America/New_York").unwrap()
    }

    fn at(local: &str) -> Timestamp {
        let local: jiff::civil::DateTime = local.parse().unwrap();
        zone().to_timestamp(local).unwrap()
    }

    /// `n` hours from `local`, each with its place as its temperature.
    fn hours(local: &str, n: i64) -> Vec<Hour> {
        let first = at(local).as_millisecond();
        (0..n)
            .map(|i| Hour {
                start: UtcMillis(first + i * HOUR_MS),
                temperature: Some(i as i16),
                chance: Some(20),
                condition: Some(Cloudy),
            })
            .collect()
    }

    fn period(local: &str, daytime: bool, condition: Condition, chance: u8) -> Period {
        Period {
            start: UtcMillis(at(local).as_millisecond()),
            daytime,
            temperature: Some(50),
            chance: Some(chance),
            condition: Some(condition),
        }
    }

    /// What `build` gives at the local time `now`, handed to `with` read out.
    fn built<R>(
        hours: &[Hour],
        periods: &[Period],
        now: &str,
        with: impl FnOnce(Option<Page<'_>>) -> R,
    ) -> R {
        let built = build(&Inputs {
            hours,
            periods,
            zone: &zone(),
            now: at(now),
            freezing: 32,
            alerts: &[],
            readings: &[],
            flags: &Default::default(),
        });
        with(built.as_ref().and_then(Built::page).and_then(|p| p.read()))
    }

    #[test]
    fn hours_start_at_the_hour_in_progress() {
        built(&hours("2026-11-26T09:00", 6), &[], NOW, |page| {
            let page = page.unwrap();
            assert_eq!(page.first_hour.0, at("2026-11-26T11:00").as_second());
            assert_eq!(page.degrees.iter().collect::<Vec<_>>(), [2, 3, 4, 5]);
            assert_eq!(page.first_step, page.first_hour);
        });
        // Only an hour that is over.
        built(&hours("2026-11-26T08:00", 1), &[], NOW, |page| {
            assert_eq!(page, None);
        });
    }

    #[test]
    fn a_short_hourly_forecast_gives_the_hours_it_has() {
        let counts = |hours: &[Hour]| {
            built(hours, &[], NOW, |page| {
                page.map(|p| (p.degrees.len(), p.steps.len()))
            })
        };
        let mut some = hours("2026-11-26T11:00", 30);
        assert_eq!(counts(&some), Some((30, 30)));
        let mut unmeasured = some.clone();
        unmeasured[12].temperature = None;
        assert_eq!(counts(&unmeasured), Some((12, 12)));
        some.remove(12);
        assert_eq!(counts(&some), Some((12, 12)));
        assert_eq!(counts(&[]), None);
    }

    #[test]
    fn hours_end_with_the_fifth_day() {
        // Clocks go back on the third of the five days, which has 25 hours.
        built(
            &hours("2026-10-30T00:00", 156),
            &[],
            "2026-10-30T10:00",
            |page| {
                assert_eq!(page.unwrap().degrees.len(), 14 + 24 + 25 + 24 + 24);
            },
        );
    }

    #[test]
    fn days_take_their_icons_and_chance_from_the_periods() {
        let periods = [
            period("2026-11-26T06:00", true, Rainy, 90),
            period("2026-11-26T18:00", false, Cloudy, 30),
            period("2026-11-27T00:00", false, Fog, 20),
            period("2026-11-27T06:00", true, Sunny, 0),
            period("2026-11-27T18:00", false, Cloudy, 10),
        ];
        let days = |now: &str| {
            built(&hours("2026-11-26T06:00", 40), &periods, now, |page| {
                page.unwrap().days.map(|d| (d.day, d.night, d.chance))
            })
        };
        let none = (None, None, None);
        let friday = (Some(Sunny), Some(Cloudy), Some(10));
        assert_eq!(
            days(NOW),
            [
                (Some(Rainy), Some(Cloudy), Some(90)),
                friday,
                none,
                none,
                none
            ]
        );
        // The day's own part is over once its night starts.
        assert_eq!(
            days("2026-11-26T18:00")[..2],
            [(None, Some(Cloudy), Some(30)), friday]
        );
    }

    #[test]
    fn chance_bars_are_level_six_and_reach_their_scales_rules() {
        let mut some = hours("2026-11-26T11:00", 4);
        some[0].chance = Some(0);
        some[1].chance = Some(50);
        some[2].chance = Some(100);
        some[2].condition = Some(Snowy);
        // Not known, which is no dry hour: the bars end before it.
        some[3].chance = None;
        built(&some, &[], NOW, |page| {
            let page = page.unwrap();
            let steps: Vec<_> = page
                .steps
                .iter()
                .map(|s| (s.hours, s.height, s.level, s.snow))
                .collect();
            assert_eq!(
                steps,
                [(1, 0, 6, false), (1, 102, 6, false), (1, 204, 6, true)]
            );
        });
    }
}
