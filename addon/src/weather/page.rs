//! The weather page's data, shaped from the days' hours and the twice-daily forecast.

use jiff::Timestamp;
use jiff::tz::TimeZone;
use protocol::weather::Condition;
use protocol::weather::page::{Alert, Figure, PAGE_DAYS, Page, PageDay};
use protocol::{Date, ToDevice};

use super::alerts::AlertBuilt;
use super::hill::Day;
use super::{Paired, pair};
use crate::ha::forecast::Period;

pub struct Inputs<'a> {
    /// The weather entity's condition.
    pub condition: Option<Condition>,
    /// The days whose hours are read, each with its date.
    pub hours: &'a [Day],
    pub periods: &'a [Period],
    pub zone: &'a TimeZone,
    pub now: Timestamp,
    /// Each figure's label and value.
    pub figures: &'a [(&'a str, String)],
    /// Each day's flags, from today.
    pub flags: &'a [Vec<String>; PAGE_DAYS],
    pub alerts: &'a [AlertBuilt],
}

const HOUR_MS: i64 = 3_600_000;

/// The page at `now`, as the message a device is sent: five days from today, each with the
/// hours read for it. It reads no clock and keeps nothing.
pub fn build(inputs: &Inputs<'_>) -> Vec<u8> {
    let now = inputs.now.as_millisecond();
    let today = inputs.zone.to_datetime(inputs.now).date();
    let date = Date(super::epoch_day(today));
    let figures: Vec<Figure<'_>> = inputs
        .figures
        .iter()
        .map(|(label, value)| Figure { label, value })
        .collect();
    let days: [Paired<'_>; PAGE_DAYS] = pair(inputs.periods, today, inputs.zone);
    let alerts = inputs.alerts.iter().map(|alert| Alert {
        name: &alert.name,
        starts: alert.starts,
        ends: alert.ends,
        text: &alert.text,
    });
    let alerts: Vec<Alert<'_>> = alerts.collect();
    let page = Page {
        date,
        now: inputs.condition,
        days: std::array::from_fn(|i| {
            let date = date.saturating_add(i as i64);
            let hours = inputs.hours.iter().find(|day| day.date == date);
            PageDay {
                hours: hours.map(|day| day.hours),
                ..day(&days[i], &inputs.flags[i], now)
            }
        }),
        figures: figures.as_slice().into(),
        alerts: alerts.as_slice().into(),
    };
    protocol::encode(&ToDevice::WeatherPage(page))
}

/// A day's chance and flags. A daytime that is over does not give its chance.
fn day<'a>(paired: &Paired<'_>, flags: &'a [String], now: i64) -> PageDay<'a> {
    let nights = &paired.nights;
    let daytime = paired.day.filter(|day| {
        let ends = nights
            .first()
            .map_or(day.start.0 + 12 * HOUR_MS, |n| n.start.0);
        now < ends
    });
    PageDay {
        hours: None,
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
    use protocol::weather::Hours;

    const NOW: &str = "2026-11-26T11:40";

    fn zone() -> TimeZone {
        TimeZone::get("America/New_York").unwrap()
    }

    fn at(local: &str) -> Timestamp {
        let local: jiff::civil::DateTime = local.parse().unwrap();
        zone().to_timestamp(local).unwrap()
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

    #[test]
    fn days_take_their_hours_by_date_and_their_chance_from_the_periods() {
        let periods = [
            period("2026-11-26T06:00", true, Rainy, 90),
            period("2026-11-26T18:00", false, Cloudy, 30),
            period("2026-11-27T00:00", false, Fog, 20),
            period("2026-11-27T06:00", true, Sunny, 0),
            period("2026-11-27T18:00", false, Cloudy, 10),
        ];
        // Yesterday's hours, which a read before midnight left, and tomorrow's.
        let today = super::super::epoch_day("2026-11-26".parse().unwrap());
        let hours = [-1, 1].map(|day| Day {
            date: Date(today + day),
            hours: Hours {
                degrees: [day as i16; 25],
                sky: [0; 24],
                freezing: 32,
            },
        });
        let days = |now: &str| {
            let frame = build(&Inputs {
                condition: Some(Rainy),
                hours: &hours,
                periods: &periods,
                zone: &zone(),
                now: at(now),
                figures: &[],
                // Tomorrow has one.
                flags: &[vec![], vec!["UV 9".into()], vec![], vec![], vec![]],
                alerts: &[],
            });
            let Ok(protocol::Read::Message(ToDevice::WeatherPage(page))) = protocol::decode(&frame)
            else {
                panic!("not a page");
            };
            assert_eq!((page.date, page.now), (Date(today), Some(Rainy)));
            page.days.map(|d| {
                let degrees = d.hours.map(|hours| hours.degrees[0]);
                (degrees, d.chance, d.flags.join(","))
            })
        };
        let none = (None, None, ",".to_string());
        let friday = (Some(1), Some(10), "UV 9,".to_string());
        assert_eq!(
            days(NOW),
            [
                (None, Some(90), ",".to_string()),
                friday.clone(),
                none.clone(),
                none.clone(),
                none
            ]
        );
        // The day's own part is over once its night starts.
        assert_eq!(
            days("2026-11-26T18:00")[..2],
            [(None, Some(30), ",".to_string()), friday]
        );
    }
}
