//! The weather page's data, shaped from the hourly and the twice-daily forecast.

use std::ops::Range;

use jiff::civil::Time;
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};
use protocol::UtcSeconds;
use protocol::weather::Condition;
use protocol::weather::page::{
    Alert, HOURS_MAX, NO_CONDITION, PAGE_DAYS, Packed, Page, PageDay, Reading, STEPS_MAX, Scale,
    Step,
};

use super::alerts::AlertBuilt;
use super::{Paired, pair};
use crate::ha::forecast::Period;
use crate::ha::hourly::Hour;
use crate::noaa::Amount;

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
    /// What falls, in steps without a gap. Empty, or over before the page's first hour, the
    /// page shows the forecast's chances in their place.
    pub amounts: &'a [Amount],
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
    let first = first.div_euclid(1000);
    let (first_step, steps, scale) = amount_bars(inputs.amounts, first, end.div_euclid(1000))
        .unwrap_or_else(|| chance_bars(&hours, first));
    let days: [Paired<'_>; PAGE_DAYS] = pair(inputs.periods, today, inputs.zone);
    let totals: [String; PAGE_DAYS] = std::array::from_fn(|i| {
        let midnight = |days: usize| {
            let date = today.checked_add((days as i64).days()).ok()?;
            let midnight = date.to_datetime(Time::midnight());
            Some(inputs.zone.to_timestamp(midnight).ok()?.as_second())
        };
        let day = midnight(i).zip(midnight(i + 1));
        day.map_or(String::new(), |(from, to)| total(inputs.amounts, from..to))
    });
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
        first_hour: UtcSeconds(first),
        degrees: degrees.as_slice().into(),
        conditions: &conditions,
        days: std::array::from_fn(|i| PageDay {
            total: &totals[i],
            ..day(&days[i], &inputs.flags[i], now)
        }),
        first_step: UtcSeconds(first_step),
        steps: steps.as_slice().into(),
        scale,
        freezing: inputs.freezing,
        readings: readings.as_slice().into(),
        alerts: alerts.as_slice().into(),
    };
    minicbor::to_vec(page).ok().map(Built)
}

/// The first step's start, the steps and their scale.
type Bars = (i64, Vec<Step>, Scale<'static>);

/// A bar for each hour that has a chance, as tall as it.
fn chance_bars(hours: &[&Hour], first: i64) -> Bars {
    // Steps have no gaps, so they end where a chance is not known.
    let steps = hours.iter().map_while(|h| {
        Some(Step {
            hours: 1,
            height: (u32::from(h.chance?) * CERTAIN_HEIGHT / 100) as u8,
            level: CHANCE_LEVEL,
            snow: matches!(h.condition, Some(Condition::Snowy | Condition::SnowyRainy)),
        })
    });
    let scale = Scale {
        caption: "Chance",
        low: "50%",
        high: "100%",
    };
    (first, steps.collect(), scale)
}

/// A bar for each amount from the one in progress at `first` to `end`, as tall as its inches an
/// hour and as dark as its chance. None when no amount reaches `first`.
fn amount_bars(amounts: &[Amount], first: i64, end: i64) -> Option<Bars> {
    let from = amounts.iter().position(|amount| amount.end() > first)?;
    let steps = amounts[from..].iter().take_while(|a| a.start < end);
    let steps = steps.take(STEPS_MAX).map(|amount| Step {
        hours: amount.hours,
        // A tenth of an inch an hour is the plot's height, which puts the scale's rules, as
        // those of a chance, at two and four fifths of it.
        height: (u32::from(amount.liquid) * 255 / (10 * u32::from(amount.hours))).min(255) as u8,
        // One of ten shades for each ten percent.
        level: 11 - (amount.chance / 10).min(9),
        snow: amount.snow > 0,
    });
    let scale = Scale {
        caption: "Inches per hour",
        low: "0.04",
        high: "0.08",
    };
    Some((amounts[from].start, steps.collect(), scale))
}

/// What falls in `day` by `amounts`, as text: the snow's depth when there is any, or else the
/// rain. A step that is partly in the day counts for that part. For today it is what is still to
/// come: the forecast starts at its run, and nothing keeps the hours before. Empty for next to
/// nothing.
fn total(amounts: &[Amount], day: Range<i64>) -> String {
    let sum = |figure: fn(&Amount) -> u16| -> f64 {
        let parts = amounts.iter().map(|amount| {
            let within = amount.end().min(day.end) - amount.start.max(day.start);
            let part = within.max(0) as f64 / (amount.end() - amount.start) as f64;
            f64::from(figure(amount)) * part
        });
        parts.sum()
    };
    // In whole tenths of an inch.
    let snow = sum(|a| a.snow).round() / 10.0;
    let rain = sum(|a| a.liquid) / 100.0;
    if snow >= 1.0 {
        format!("{snow:.0} in snow")
    } else if snow > 0.0 {
        format!("{snow:.1} in snow")
    } else if rain >= 0.05 {
        format!("{rain:.1} in")
    } else {
        String::new()
    }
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
            amounts: &[],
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

    /// The page at `NOW` with `amounts`, handed to `with`.
    fn with_amounts<R>(amounts: &[Amount], with: impl FnOnce(Page<'_>) -> R) -> R {
        let built = build(&Inputs {
            hours: &hours("2026-11-26T11:00", 48),
            periods: &[],
            zone: &zone(),
            now: at(NOW),
            freezing: 32,
            alerts: &[],
            readings: &[],
            flags: &Default::default(),
            amounts,
        });
        with(built.unwrap().page().unwrap().read().unwrap())
    }

    fn amount(local: &str, hours: u8, liquid: u16, snow: u16, chance: u8) -> Amount {
        Amount {
            start: at(local).as_second(),
            hours,
            liquid,
            snow,
            chance,
        }
    }

    #[test]
    fn an_amount_bar_is_as_tall_as_its_inches_an_hour_and_as_dark_as_its_chance() {
        let amounts = [
            amount("2026-11-26T10:00", 1, 99, 0, 99),
            amount("2026-11-26T11:00", 1, 5, 0, 95),
            amount("2026-11-26T12:00", 1, 20, 0, 0),
            amount("2026-11-26T13:00", 6, 30, 1, 50),
        ];
        with_amounts(&amounts, |page| {
            // The hour that is over is left out.
            assert_eq!(page.first_step, page.first_hour);
            let steps: Vec<_> = page.steps.iter().collect();
            let step = |hours, height, level, snow| Step {
                hours,
                height,
                level,
                snow,
            };
            let expected = [
                step(1, 127, 2, false),
                step(1, 255, 11, false),
                step(6, 127, 6, true),
            ];
            assert_eq!(steps, expected);
            assert_eq!(page.scale.caption, "Inches per hour");
        });
        // Amounts that are all over give the chances back.
        with_amounts(&amounts[..1], |page| {
            assert_eq!((page.steps.len(), page.scale.caption), (48, "Chance"));
        });
    }

    #[test]
    fn a_days_total_is_its_snow_or_else_its_rain() {
        let amounts = [
            amount("2026-11-26T11:00", 1, 4, 0, 50),
            // Half of it falls on the 27th.
            amount("2026-11-26T18:00", 12, 120, 0, 50),
            amount("2026-11-27T06:00", 12, 10, 0, 50),
            amount("2026-11-28T00:00", 12, 40, 3, 50),
            // 0.975 inches of it on the 29th.
            amount("2026-11-28T21:00", 12, 8, 13, 50),
            amount("2026-11-30T00:00", 12, 4, 0, 50),
        ];
        with_amounts(&amounts, |page| {
            let totals = page.days.map(|day| day.total.to_owned());
            assert_eq!(totals, ["0.6 in", "0.7 in", "0.6 in snow", "1 in snow", ""]);
        });
    }
}
