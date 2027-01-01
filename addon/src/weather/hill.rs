//! The hours of the days from today, for the widget's hill and the weather page's, from
//! Open-Meteo: one model's series for a whole local day, the hours gone and the hours to come
//! alike.

use std::time::Duration;

use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};
use protocol::weather::page::PAGE_DAYS;
use protocol::weather::{HOUR_MARKS, Hours, Sky};
use protocol::{Date, TemperatureScale};
use serde_json::Value;
use tokio::sync::watch;
use tokio::time::Instant;

use crate::ha::{Home, Place};
use crate::https::{self, Failure};

pub const URL: &str = "https://api.open-meteo.com/v1/forecast";

/// A local day's hours.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Day {
    pub date: Date,
    pub hours: Hours,
}

/// The hours are read again this often, and a read that failed after this long.
const REFRESH: Duration = Duration::from_secs(30 * 60);
const RETRY: Duration = Duration::from_secs(5 * 60);

/// A chance under this draws nothing in an hour where nothing is expected to fall.
const CHANCE_SHOWN: u64 = 30;

/// Keeps `out` at the hours of the weather page's days, from today: the day's end has the next
/// day's already. They are read from `base`, in the house's temperature scale, once Home Assistant
/// has said where the home is and its zone; then when one of those changes, every `REFRESH`,
/// and at each local midnight. A read that fails leaves the hours as they are.
pub async fn follow(
    base: String,
    mut home: watch::Receiver<Home>,
    now: impl Fn() -> Timestamp,
    out: watch::Sender<Vec<Day>>,
) -> ! {
    // What the last read was made with, and when the next is due.
    let mut read_with = None;
    let mut due = Instant::now();
    loop {
        // The place, the scale and the zone's name come in one message: a read never has an
        // old zone with a new place.
        let with = {
            let home = home.borrow_and_update();
            let scale = home.temperature_scale;
            (home.place.zip(home.time_zone.clone())).map(|(place, zone)| (place, scale, zone))
        };
        if let Some((place, scale, zone)) = with.clone()
            && (with != read_with || Instant::now() >= due)
        {
            let (at, base) = (now(), base.clone());
            let reading = move || {
                // A name the tz database lacks: `home::run` says so.
                let zone = TimeZone::get(&zone).ok()?;
                let days = read(&base, &place, scale, &zone, at)?;
                Some((days, crate::home::wait(&zone, at)))
            };
            let read = tokio::task::spawn_blocking(reading).await.ok().flatten();
            let wait = read
                .as_ref()
                .map_or(RETRY, |(_, midnight)| REFRESH.min(*midnight));
            due = Instant::now() + wait;
            if let Some((days, _)) = read {
                out.send_if_modified(|held| std::mem::replace(held, days.clone()) != days);
            }
            read_with.clone_from(&with);
        }
        tokio::select! {
            // Only while there is something to read with: once `due` has passed this arm is
            // ready at every turn.
            () = tokio::time::sleep_until(due), if with.is_some() => {}
            Ok(()) = home.changed() => {}
            else => std::future::pending().await,
        }
    }
}

/// Reads the hours of the local day at `now` and of the days after it. It blocks.
///
/// The place is sent to a twentieth of a degree, a few kilometres: the model's cells are no
/// finer. The height goes with it, to ten metres, since a coarse place may sit on a hill or on
/// water and the temperature is corrected for height.
fn read(
    base: &str,
    place: &Place,
    scale: TemperatureScale,
    zone: &TimeZone,
    now: Timestamp,
) -> Option<Vec<Day>> {
    let coarse = |degrees: f64| (degrees * 20.0).round() / 20.0;
    let (latitude, longitude) = (coarse(place.latitude), coarse(place.longitude));
    let elevation = place.elevation.map_or_else(String::new, |metres| {
        format!("&elevation={:.0}", (metres / 10.0).round() * 10.0)
    });
    let unit = match scale {
        TemperatureScale::Celsius => "celsius",
        TemperatureScale::Fahrenheit => "fahrenheit",
    };
    // Six days from the last UTC midnight and one before it hold five local days in any zone.
    let url = format!(
        "{base}?latitude={latitude:.2}&longitude={longitude:.2}{elevation}\
        &hourly=temperature_2m,precipitation,snowfall,precipitation_probability,wind_speed_10m\
        &temperature_unit={unit}&timeformat=unixtime&past_days=1&forecast_days=6"
    );
    let answer = https::fetch(&https::Request {
        url: &url,
        bearer: None,
        json: None,
        limit: 1 << 20,
        timeout: Duration::from_secs(20),
    });
    let body = match answer {
        Ok(body) => body,
        // Not the failure's own words: they may name the address, which holds the place.
        Err(failure) => {
            let why = match failure {
                Failure::Refused(status) => format!("refused with status {status}"),
                Failure::TooLarge => "the answer is too large".into(),
                Failure::TimedOut => "timed out".into(),
                Failure::Unreachable(_) => "unreachable".into(),
            };
            log::warn!("the day's hours: Open-Meteo {why}");
            return None;
        }
    };
    let Ok(answer) = serde_json::from_slice::<Value>(&body) else {
        log::warn!("the day's hours: Open-Meteo's answer is not JSON");
        return None;
    };
    let days = days(&answer, zone, now);
    log::info!("the day's hours: Open-Meteo has {} days", days.len());
    (!days.is_empty()).then_some(days)
}

/// The local day at `now` and the days after it, each if `answer` has any of its hours.
fn days(answer: &Value, zone: &TimeZone, now: Timestamp) -> Vec<Day> {
    let today = zone.to_datetime(now).date();
    let dates = today.series(1.day()).take(PAGE_DAYS);
    let days = dates.filter_map(|date| {
        Some(Day {
            date: Date(super::epoch_day(date)),
            hours: hours(&answer["hourly"], zone, date, now)?,
        })
    });
    days.collect()
}

/// The hours of the local day `date`, from an answer's hourly columns. A mark is an hour of the
/// clock, so on the day the clocks go forward one mark is filled from the one before it, and on
/// the day they go back an hour that comes twice is its second time.
fn hours(
    hourly: &Value,
    zone: &TimeZone,
    date: jiff::civil::Date,
    now: Timestamp,
) -> Option<Hours> {
    let column = |name: &str| hourly[name].as_array();
    let (times, degrees) = (column("time")?, column("temperature_2m")?);
    let (fell, snow) = (column("precipitation")?, column("snowfall")?);
    let chance = column("precipitation_probability")?;
    // In km/h, Open-Meteo's own unit.
    let blows = column("wind_speed_10m")?;
    let number = |column: &[Value], k: usize| column.get(k).and_then(Value::as_f64);
    let mut marks = [None; HOUR_MARKS];
    let mut sky = [Sky::CLEAR; HOUR_MARKS - 1];
    let mut wind = [0; HOUR_MARKS - 1];
    for (k, at) in times.iter().enumerate() {
        let Some(at) = at.as_i64() else {
            continue;
        };
        // To the nearest mark: a zone half an hour off the model's hours has them too.
        let Some(local) = at
            .checked_add(1800)
            .and_then(|at| Timestamp::from_second(at).ok())
        else {
            continue;
        };
        let local = zone.to_datetime(local);
        let mark = match local.date() {
            day if day == date => local.hour() as usize,
            // The next day's midnight is this one's last mark.
            day if date.tomorrow().is_ok_and(|next| next == day) && local.hour() == 0 => {
                HOUR_MARKS - 1
            }
            _ => continue,
        };
        marks[mark] = number(degrees, k).map(|t| t.round() as i16);
        // An amount is of the hour that ends at its mark.
        let Some(hour) = mark.checked_sub(1) else {
            continue;
        };
        wind[hour] = number(blows, k).unwrap_or(0.0).round().clamp(0.0, 255.0) as u8;
        let gone = at <= now.as_second();
        let chance = number(chance, k).unwrap_or(0.0).clamp(0.0, 99.0) as u64;
        let intensity = match number(fell, k).unwrap_or(0.0) {
            mm if mm >= 4.0 => 3,
            mm if mm >= 1.0 => 2,
            mm if mm >= 0.1 => 1,
            // None is expected, but it is likely enough to show.
            _ if !gone && chance >= CHANCE_SHOWN => 1,
            _ => continue,
        };
        sky[hour] = Sky {
            snow: number(snow, k).unwrap_or(0.0) > 0.0,
            intensity,
            // What fell is the darkest shade; what may fall is as dark as it is likely.
            shade: if gone { 9 } else { (chance / 10) as u8 },
        }
        .pack();
    }
    // A mark nothing is known of takes the one before it, and the first ones the first known.
    let mut last = marks.iter().flatten().next().copied()?;
    let degrees = marks.map(|known| {
        last = known.unwrap_or(last);
        last
    });
    Some(Hours { degrees, sky, wind })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// An answer with an hour's values from `from` on, each made from its hour since then.
    fn answer(from: i64, hours: i64, value: impl Fn(i64) -> [f64; 5]) -> Value {
        let column = |n: usize| (0..hours).map(|h| value(h)[n]).collect::<Vec<_>>();
        json!({ "hourly": {
            "time": (0..hours).map(|h| from + h * 3600).collect::<Vec<_>>(),
            "temperature_2m": column(0),
            "precipitation": column(1),
            "snowfall": column(2),
            "precipitation_probability": column(3),
            "wind_speed_10m": column(4),
        }})
    }

    #[test]
    fn a_day_is_its_local_hours_and_an_amount_is_of_the_hour_before_its_mark() {
        // Three days from a UTC midnight, in a zone five hours behind it: day 1 starts at hour 5.
        let zone = TimeZone::fixed(jiff::tz::offset(-5));
        let from = 20_000 * 86_400;
        // Rain in the hours that end at local 09:00 and 17:00 of the first day: a shower gone
        // by, and one still to come at 60%. A 40% chance with nothing expected at 20:00.
        let answer = answer(from, 72, |h| match h - 5 {
            9 => [50.4, 1.2, 0.0, 10.0, 12.6],
            17 => [50.6, 0.3, 0.1, 60.0, 300.0],
            20 => [48.0, 0.0, 0.0, 40.0, 0.0],
            local => [40.0 + local as f64, 0.0, 0.0, 0.0, 0.0],
        });
        let now = Timestamp::from_second(from + (5 + 12) * 3600).unwrap();
        let days = days(&answer, &zone, now);
        assert_eq!(
            days.iter().map(|d| d.date.0).collect::<Vec<_>>(),
            [20_000, 20_001, 20_002]
        );
        let today = days[0].hours;
        assert_eq!(
            (today.degrees[0], today.degrees[9], today.degrees[24]),
            (40, 50, 64)
        );
        let sky =
            |hour: usize| Sky::unpack(today.sky[hour]).map(|s| (s.snow, s.intensity, s.shade));
        assert_eq!(sky(8), Some((false, 2, 9)));
        assert_eq!(sky(16), Some((true, 1, 6)));
        assert_eq!(sky(19), Some((false, 1, 4)));
        // The wind is of the hour before its mark too, in whole km/h up to 255.
        assert_eq!(
            (today.wind[8], today.wind[16], today.wind[19]),
            (13, 255, 0)
        );
        assert_eq!(
            today.sky.iter().filter(|hour| **hour != Sky::CLEAR).count(),
            3
        );
        // The day after starts where this one ends.
        assert_eq!(days[1].hours.degrees[0], 64);
    }

    #[test]
    fn an_hour_is_at_its_clocks_mark_on_the_day_the_clocks_go_forward() {
        // New York, 8 March 2026: 02:00 is 03:00. Each hour's degrees are its hours from the
        // UTC midnight: local midnight is 5, 03:00 is 7, and the next midnight 28.
        let zone = TimeZone::get("America/New_York").unwrap();
        let day = jiff::civil::date(2026, 3, 8);
        let from = TimeZone::UTC.to_timestamp(day.at(0, 0, 0, 0)).unwrap();
        let answer = answer(from.as_second(), 48, |h| [h as f64, 0.0, 0.0, 0.0, 0.0]);
        let degrees = hours(&answer["hourly"], &zone, day, from).unwrap().degrees;
        // The mark of the hour that is skipped has the one before it.
        assert_eq!(degrees[..4], [5, 6, 6, 7]);
        assert_eq!(degrees[23..], [27, 28]);
    }
}
