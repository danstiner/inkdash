//! What the weather widget says: today by the clock, the next three days, and when it next
//! changes with no new data. No drawing.

use protocol::weather::{CURRENT_MAX_AGE_S, CURRENT_SKEW_S, Condition, Forecast};
use protocol::{Locale, TimeZone, UtcMillis, UtcSeconds};

/// What is written for a missing number.
pub const DASH: &str = "\u{2014}";

/// The next days shown after today.
pub const ROWS: usize = 3;

const DAY_S: i64 = 86_400;

/// The widget's words. Numbers are written whole with `°` and no unit; a missing one is
/// [`DASH`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View<'a> {
    pub today: Today,
    /// The days after today, by date: the first is tomorrow. A day the forecast lacks is
    /// `None`, and the widget draws no row for it.
    pub rows: [Option<Row<'a>>; ROWS],
}

/// Today's figure and its high and low. With no day for today in the forecast, no icon and
/// dashes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Today {
    pub condition: Option<Condition>,
    /// The current reading while it is recent, else [`DASH`].
    pub current: String,
    pub high: String,
    pub low: String,
}

/// One of the next days.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row<'a> {
    /// The locale's short weekday.
    pub weekday: &'a str,
    pub condition: Option<Condition>,
    pub high: String,
    pub low: String,
}

/// What the widget says at `now`, or `None` when there is nothing it may show: the forecast
/// is stale, or none of its days is today or one of the next three.
pub fn view<'a>(
    forecast: &Forecast,
    locale: Option<&'a Locale<'a>>,
    tz: &TimeZone,
    now: UtcSeconds,
) -> Option<View<'a>> {
    if now >= stale_at(forecast, tz) {
        return None;
    }
    let locale = locale.unwrap_or(&Locale::FALLBACK);
    let today = local_day(tz, now.0);
    let mut shown = false;
    let mut today_day = None;
    let mut rows = [None, None, None];
    for day in forecast.days.iter() {
        let offset = date_of(tz, day.starts) - today;
        let temps =
            |day: &protocol::weather::Day| (degrees(locale, day.high), degrees(locale, day.low));
        match usize::try_from(offset) {
            Ok(0) => {
                shown = true;
                today_day = Some(day);
            }
            Ok(n @ 1..=ROWS) => {
                shown = true;
                let (high, low) = temps(&day);
                rows[n - 1] = Some(Row {
                    weekday: locale
                        .weekdays
                        .get(tz.day_of(day.starts))
                        .copied()
                        .unwrap_or(""),
                    condition: day.condition,
                    high,
                    low,
                });
            }
            _ => {}
        }
    }
    if !shown {
        return None;
    }
    let current = forecast
        .current
        .filter(|r| r.is_recent(now))
        .map_or_else(|| DASH.to_owned(), |r| degrees(locale, Some(r.degrees)));
    let (high, low) = today_day.map_or((DASH.to_owned(), DASH.to_owned()), |d| {
        (degrees(locale, d.high), degrees(locale, d.low))
    });
    Some(View {
        today: Today {
            condition: today_day.and_then(|d| d.condition),
            current,
            high,
            low,
        },
        rows,
    })
}

/// When the view next changes with no new data, if it shows anything: the next local
/// midnight, which moves today along; the current reading ageing out of date (or into it,
/// when its stamp is slightly ahead); and the forecast going stale. With no day in range
/// the view is `None`; then only the midnight a later day comes into range at counts, and
/// when no day is left to come, `None`.
pub fn changes_at(forecast: &Forecast, tz: &TimeZone, now: UtcSeconds) -> Option<UtcSeconds> {
    if now >= stale_at(forecast, tz) {
        return None;
    }
    let today = local_day(tz, now.0);
    let ahead = |day: &protocol::weather::Day| date_of(tz, day.starts) - today;
    if !forecast
        .days
        .iter()
        .any(|d| (0..=ROWS as i64).contains(&ahead(&d)))
    {
        // The first day to come into range does so at the midnight that makes it the
        // fourth day ahead at most, and nothing else changes until then.
        let first = forecast
            .days
            .iter()
            .map(|d| date_of(tz, d.starts))
            .filter(|day| *day > today + ROWS as i64)
            .min()?;
        let at = local_midnight(tz, first - ROWS as i64);
        return (at < stale_at(forecast, tz).0).then_some(UtcSeconds(at));
    }
    let midnight = local_midnight(tz, local_day(tz, now.0) + 1);
    let reading = forecast.current.map(|r| {
        let age = now.0.saturating_sub(r.observed.0);
        if age < -CURRENT_SKEW_S {
            r.observed.0 - CURRENT_SKEW_S
        } else {
            r.observed.0.saturating_add(CURRENT_MAX_AGE_S + 1)
        }
    });
    [Some(midnight), reading, Some(stale_at(forecast, tz).0)]
        .into_iter()
        .flatten()
        .filter(|at| *at > now.0)
        .min()
        .map(UtcSeconds)
}

/// The end of the local day after the one the forecast was made in.
fn stale_at(forecast: &Forecast, tz: &TimeZone) -> UtcSeconds {
    UtcSeconds(local_midnight(tz, local_day(tz, forecast.as_of.0) + 2))
}

/// The local day of a forecast day, named by its noon as `TimeZone::day_of` does.
fn date_of(tz: &TimeZone, starts: UtcSeconds) -> i64 {
    local_day(tz, starts.0.saturating_add(12 * 3600))
}

/// The local day holding `at`, in days since the epoch.
fn local_day(tz: &TimeZone, at: i64) -> i64 {
    let offset = tz.offset_s_at(UtcMillis(at.saturating_mul(1000)));
    at.saturating_add(i64::from(offset)).div_euclid(DAY_S)
}

/// When local day `day` starts. The offset is taken at the guess made with the offset now, so
/// a change of offset between them is followed. Where the clocks go forward at midnight the
/// guess lands on the change and the new offset puts the result in the day before; the day
/// then starts at the change.
fn local_midnight(tz: &TimeZone, day: i64) -> i64 {
    let local = day.saturating_mul(DAY_S);
    let guess = local.saturating_sub(i64::from(tz.offset_s));
    let offset = tz.offset_s_at(UtcMillis(guess.saturating_mul(1000)));
    let candidate = local.saturating_sub(i64::from(offset));
    if local_day(tz, candidate) == day {
        return candidate;
    }
    let change = tz.next.map(|c| {
        (
            c.at.0.div_euclid(1000),
            local.saturating_sub(i64::from(c.offset_s)),
        )
    });
    [Some(guess), change.map(|c| c.0), change.map(|c| c.1)]
        .into_iter()
        .flatten()
        .filter(|at| local_day(tz, *at) == day)
        .min()
        .unwrap_or(candidate)
}

/// `n` in the locale's digits and minus sign, with `°`; [`DASH`] for none.
fn degrees(locale: &Locale, n: Option<i16>) -> String {
    let Some(n) = n else {
        return DASH.to_owned();
    };
    let mut out = String::new();
    if n < 0 {
        out.push_str(locale.minus.unwrap_or("-"));
    }
    for c in n.unsigned_abs().to_string().chars() {
        match (locale.digits, c.to_digit(10)) {
            (Some(set), Some(d)) => out.push_str(set[d as usize]),
            _ => out.push(c),
        }
    }
    out.push('°');
    out
}

#[cfg(test)]
mod tests {
    use protocol::TimeZoneChange;
    use protocol::weather::{Day, Days, Reading};

    use super::*;

    /// Seconds since the epoch of a UTC date and time.
    fn utc(y: i64, m: i64, d: i64, h: i64, min: i64) -> i64 {
        let y = if m <= 2 { y - 1 } else { y };
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        ((era * 146_097 + doe - 719_468) * 24 + h) * 3600 + min * 60
    }

    const EDT: i32 = -4 * 3600;
    const EST: i32 = -5 * 3600;

    fn zone(offset_s: i32) -> TimeZone {
        TimeZone {
            offset_s,
            next: None,
        }
    }

    fn day(starts: i64, condition: Option<Condition>, high: Option<i16>, low: Option<i16>) -> Day {
        Day {
            starts: UtcSeconds(starts),
            condition,
            high,
            low,
        }
    }

    /// `count` sunny local days, the first on `from` December 2026, each starting at 05:00Z (midnight
    /// at -5h). Day `i` has a high of `10 + i` and a low of `i`.
    fn days(from: i64, count: i64) -> Vec<Day> {
        (0..count)
            .map(|i| {
                let starts = utc(2026, 12, from + i, 5, 0);
                day(
                    starts,
                    Some(Condition::Sunny),
                    Some(10 + i as i16),
                    Some(i as i16),
                )
            })
            .collect()
    }

    fn forecast<'a>(as_of: i64, days: &'a [Day], current: Option<Reading>) -> Forecast<'a> {
        Forecast {
            as_of: UtcSeconds(as_of),
            days: Days::new(days).unwrap(),
            current,
        }
    }

    fn reading(degrees: i16, observed: i64) -> Option<Reading> {
        Some(Reading {
            degrees,
            observed: UtcSeconds(observed),
        })
    }

    fn at(secs: i64) -> UtcSeconds {
        UtcSeconds(secs)
    }

    #[test]
    fn today_is_the_day_of_the_local_date() {
        let days = days(9, 5);
        let f = forecast(utc(2026, 12, 9, 15, 0), &days, None);
        let tz = zone(EST);
        // 23:30 on the 10th local is 04:30Z on the 11th: the 10th is today.
        let v = view(&f, None, &tz, at(utc(2026, 12, 11, 4, 30))).unwrap();
        assert_eq!(v.today.high, "11°");
        assert_eq!(v.today.low, "1°");
        let names: Vec<_> = v.rows.iter().map(|r| r.as_ref().unwrap().weekday).collect();
        assert_eq!(names, ["Fri", "Sat", "Sun"]);
        // Half an hour later it is the 11th.
        let f = forecast(utc(2026, 12, 10, 15, 0), &days, None);
        let v = view(&f, None, &tz, at(utc(2026, 12, 11, 5, 0))).unwrap();
        assert_eq!(v.today.high, "12°");
        assert_eq!(v.rows[0].as_ref().unwrap().weekday, "Sat");
    }

    #[test]
    fn midnight_moves_today_along() {
        let days = days(9, 5);
        let f = forecast(utc(2026, 12, 9, 15, 0), &days, None);
        let tz = zone(EST);
        let now = at(utc(2026, 12, 10, 20, 0));
        let next = changes_at(&f, &tz, now).unwrap();
        assert_eq!(next, at(utc(2026, 12, 11, 5, 0)));
        assert_ne!(
            view(&f, None, &tz, at(next.0 - 1)),
            view(&f, None, &tz, next)
        );
    }

    #[test]
    fn a_fall_back_day_is_named_by_its_noon() {
        // The clocks go back at 06:00Z on Sunday 2026-11-01; the zone knows only the change.
        let tz = TimeZone {
            offset_s: EDT,
            next: Some(TimeZoneChange {
                at: protocol::UtcMillis(utc(2026, 11, 1, 6, 0) * 1000),
                offset_s: EST,
            }),
        };
        let days = [
            day(utc(2026, 10, 31, 4, 0), None, Some(1), Some(0)),
            day(
                utc(2026, 11, 1, 4, 0),
                Some(Condition::Rainy),
                Some(2),
                Some(1),
            ),
            day(
                utc(2026, 11, 2, 5, 0),
                Some(Condition::Snowy),
                Some(3),
                Some(2),
            ),
        ];
        let f = forecast(utc(2026, 10, 31, 15, 0), &days, None);
        // 03:00 EST on the 1st.
        let now = at(utc(2026, 11, 1, 8, 0));
        let v = view(&f, None, &tz, now).unwrap();
        assert_eq!(v.today.high, "2°");
        assert_eq!(v.today.condition, Some(Condition::Rainy));
        assert_eq!(v.rows[0].as_ref().unwrap().weekday, "Mon");
        // The next midnight is at 05:00Z, an hour later than a day on the old offset.
        assert_eq!(changes_at(&f, &tz, now), Some(at(utc(2026, 11, 2, 5, 0))));
    }

    #[test]
    fn the_current_reading_is_shown_while_recent() {
        let days = days(9, 5);
        let tz = zone(EST);
        let now = utc(2026, 12, 9, 18, 0);
        let current = |observed| forecast(now - 3600, &days, reading(-3, observed));
        let shown = |f: &Forecast, now| view(f, None, &tz, at(now)).unwrap().today.current;
        assert_eq!(shown(&current(now - 1800), now), "-3°");
        assert_eq!(shown(&current(now - CURRENT_MAX_AGE_S), now), "-3°");
        assert_eq!(shown(&current(now - CURRENT_MAX_AGE_S - 1), now), DASH);
        assert_eq!(shown(&current(now + CURRENT_SKEW_S), now), "-3°");
        assert_eq!(shown(&current(now + CURRENT_SKEW_S + 1), now), DASH);
        assert_eq!(shown(&forecast(now, &days, None), now), DASH);
    }

    #[test]
    fn the_reading_changes_the_view_when_it_ages_out_or_comes_in() {
        let days = days(9, 5);
        let tz = zone(EST);
        let now = utc(2026, 12, 9, 18, 0);
        let f = forecast(now, &days, reading(5, now - 1800));
        let out = changes_at(&f, &tz, at(now)).unwrap();
        assert_eq!(out.0, now - 1800 + CURRENT_MAX_AGE_S + 1);
        assert_ne!(view(&f, None, &tz, at(out.0 - 1)), view(&f, None, &tz, out));
        // A stamp an hour ahead shows from five minutes before it.
        let f = forecast(now, &days, reading(5, now + 3600));
        let into = changes_at(&f, &tz, at(now)).unwrap();
        assert_eq!(into.0, now + 3600 - CURRENT_SKEW_S);
        assert_ne!(
            view(&f, None, &tz, at(into.0 - 1)),
            view(&f, None, &tz, into)
        );
    }

    #[test]
    fn a_missing_number_is_a_dash_and_an_unknown_condition_has_no_icon() {
        let days = [
            day(utc(2026, 12, 9, 5, 0), None, None, Some(-12)),
            day(utc(2026, 12, 10, 5, 0), None, Some(7), None),
        ];
        let f = forecast(utc(2026, 12, 9, 15, 0), &days, None);
        let v = view(&f, None, &zone(EST), at(utc(2026, 12, 9, 16, 0))).unwrap();
        assert_eq!(
            v.today,
            Today {
                condition: None,
                current: DASH.into(),
                high: DASH.into(),
                low: "-12°".into()
            }
        );
        let row = v.rows[0].as_ref().unwrap();
        assert_eq!((row.condition, &*row.high, &*row.low), (None, "7°", DASH));
    }

    #[test]
    fn fewer_than_four_days_draw_fewer_rows() {
        let days = days(9, 2);
        let f = forecast(utc(2026, 12, 9, 15, 0), &days, None);
        let v = view(&f, None, &zone(EST), at(utc(2026, 12, 9, 16, 0))).unwrap();
        assert!(v.rows[0].is_some() && v.rows[1].is_none() && v.rows[2].is_none());
        // Past the last day there is nothing, though the forecast is not yet stale.
        assert_eq!(
            view(&f, None, &zone(EST), at(utc(2026, 12, 10, 16, 0))).map(|v| v.rows[0].is_none()),
            Some(true)
        );
        let one = days[..1].to_vec();
        let f = forecast(utc(2026, 12, 9, 15, 0), &one, None);
        assert_eq!(
            view(&f, None, &zone(EST), at(utc(2026, 12, 10, 16, 0))),
            None
        );
    }

    #[test]
    fn a_stale_forecast_shows_nothing() {
        let days = days(9, 5);
        let f = forecast(
            utc(2026, 12, 9, 15, 0),
            &days,
            reading(1, utc(2026, 12, 11, 4, 0)),
        );
        let tz = zone(EST);
        // Made on the 9th: shown through the 10th, stale from local midnight on the 11th.
        let last = at(utc(2026, 12, 11, 5, 0) - 1);
        assert!(view(&f, None, &tz, last).is_some());
        assert_eq!(view(&f, None, &tz, at(last.0 + 1)), None);
        assert_eq!(changes_at(&f, &tz, at(last.0 + 1)), None);
        // The midnight and the staleness are the same instant; the reading comes later.
        assert_eq!(changes_at(&f, &tz, last), Some(at(last.0 + 1)));
    }

    #[test]
    fn changes_at_is_the_earliest_of_midnight_the_reading_and_staleness() {
        let days = days(9, 5);
        let tz = zone(EST);
        // 23:00 local on the 10th, a reading from 22:30 ages out at 00:30, after midnight.
        let now = utc(2026, 12, 11, 4, 0);
        let f = forecast(utc(2026, 12, 10, 15, 0), &days, reading(1, now - 1800));
        assert_eq!(
            changes_at(&f, &tz, at(now)),
            Some(at(utc(2026, 12, 11, 5, 0)))
        );
        // Stale first: made on the 9th, now the evening of the 10th is the last evening.
        let f = forecast(utc(2026, 12, 9, 15, 0), &days, None);
        assert_eq!(
            changes_at(&f, &tz, at(now)),
            Some(at(utc(2026, 12, 11, 5, 0)))
        );
        // A reading that ages out before midnight.
        let f = forecast(
            utc(2026, 12, 10, 15, 0),
            &days,
            reading(1, now - CURRENT_MAX_AGE_S + 60),
        );
        assert_eq!(changes_at(&f, &tz, at(now)), Some(at(now + 61)));
    }

    #[test]
    fn digits_come_from_the_locale() {
        let mut locale = Locale::FALLBACK;
        locale.digits = Some(["٠", "١", "٢", "٣", "٤", "٥", "٦", "٧", "٨", "٩"]);
        locale.weekdays = ["a", "b", "c", "d", "e", "f", "g"];
        let days = days(9, 4);
        let f = forecast(
            utc(2026, 12, 9, 15, 0),
            &days,
            reading(23, utc(2026, 12, 9, 16, 0)),
        );
        let v = view(&f, Some(&locale), &zone(EST), at(utc(2026, 12, 9, 16, 0))).unwrap();
        assert_eq!(v.today.current, "٢٣°");
        assert_eq!(v.rows[0].as_ref().unwrap().weekday, "d");
    }

    #[test]
    fn the_minus_sign_comes_from_the_locale() {
        let mut locale = Locale::FALLBACK;
        locale.minus = Some("\u{2212}");
        let days = [day(utc(2026, 12, 9, 5, 0), None, Some(-3), Some(5))];
        let f = forecast(utc(2026, 12, 9, 15, 0), &days, None);
        let v = view(&f, Some(&locale), &zone(EST), at(utc(2026, 12, 9, 16, 0))).unwrap();
        assert_eq!((&*v.today.high, &*v.today.low), ("\u{2212}3°", "5°"));
    }

    /// Santiago in 2026: the clocks go forward at local midnight, from 00:00 to 01:00 on
    /// Sunday the 6th of September (04:00Z, with -4h before and -3h after).
    fn spring_forward() -> TimeZone {
        TimeZone {
            offset_s: -4 * 3600,
            next: Some(TimeZoneChange {
                at: UtcMillis(utc(2026, 9, 6, 4, 0) * 1000),
                offset_s: -3 * 3600,
            }),
        }
    }

    /// The clocks go back at local midnight, from 00:00 to 23:00 the day before.
    fn fall_back() -> TimeZone {
        TimeZone {
            offset_s: -3 * 3600,
            next: Some(TimeZoneChange {
                at: UtcMillis(utc(2026, 4, 5, 3, 0) * 1000),
                offset_s: -4 * 3600,
            }),
        }
    }

    #[test]
    fn a_change_at_local_midnight_forward_starts_the_day_at_the_change() {
        let tz = spring_forward();
        let day = local_day(&tz, utc(2026, 9, 6, 12, 0));
        assert_eq!(local_midnight(&tz, day), utc(2026, 9, 6, 4, 0));
        assert_eq!(local_day(&tz, utc(2026, 9, 6, 4, 0) - 1), day - 1);
        // From the evening before, the roll is the change, not an hour earlier.
        let days: Vec<Day> = (5..9)
            .map(|d| day_at(utc(2026, 9, d, 4, 0), None))
            .collect();
        let f = forecast(utc(2026, 9, 5, 15, 0), &days, None);
        let now = at(utc(2026, 9, 6, 2, 0));
        assert_eq!(changes_at(&f, &tz, now), Some(at(utc(2026, 9, 6, 4, 0))));
        assert_ne!(
            view(&f, None, &tz, at(utc(2026, 9, 6, 4, 0) - 1)),
            view(&f, None, &tz, at(utc(2026, 9, 6, 4, 0)))
        );
        // A forecast made the day before goes stale at the end of the day after.
        assert_eq!(stale_at(&f, &tz).0, local_midnight(&tz, day + 1));
    }

    fn day_at(starts: i64, condition: Option<Condition>) -> Day {
        day(starts, condition, Some(1), Some(0))
    }

    #[test]
    fn a_change_at_local_midnight_back_starts_the_day_after_it() {
        let tz = fall_back();
        let day = local_day(&tz, utc(2026, 4, 5, 12, 0));
        // 00:00 at -4h is 04:00Z; the hour from 03:00Z is 23:00 to 00:00 of the day before.
        assert_eq!(local_midnight(&tz, day), utc(2026, 4, 5, 4, 0));
        assert_eq!(local_day(&tz, utc(2026, 4, 5, 4, 0) - 1), day - 1);
        let days: Vec<Day> = (4..8)
            .map(|d| day_at(utc(2026, 4, d, 3, 0), None))
            .collect();
        let f = forecast(utc(2026, 4, 4, 15, 0), &days, None);
        let now = at(utc(2026, 4, 5, 2, 0));
        assert_eq!(changes_at(&f, &tz, now), Some(at(utc(2026, 4, 5, 4, 0))));
    }

    #[test]
    fn with_no_day_in_range_only_a_coming_day_changes_anything() {
        let tz = zone(EST);
        // Only the 9th, seen on the 10th: nothing shows now, and nothing comes.
        let past = [day_at(utc(2026, 12, 9, 5, 0), None)];
        let f = forecast(utc(2026, 12, 9, 15, 0), &past, None);
        let now = at(utc(2026, 12, 10, 16, 0));
        assert_eq!(view(&f, None, &tz, now), None);
        assert_eq!(changes_at(&f, &tz, now), None);
        // Only the 13th, seen on the 9th: it is the third day ahead from the 10th, local
        // midnight, so that is when the view changes.
        let later = [day_at(utc(2026, 12, 13, 5, 0), None)];
        let f = forecast(utc(2026, 12, 9, 15, 0), &later, None);
        let now = at(utc(2026, 12, 9, 16, 0));
        assert_eq!(view(&f, None, &tz, now), None);
        assert_eq!(changes_at(&f, &tz, now), Some(at(utc(2026, 12, 10, 5, 0))));
        assert!(view(&f, None, &tz, at(utc(2026, 12, 10, 5, 0))).is_some());
        // The 14th would come at the midnight the forecast goes stale.
        let later = [day_at(utc(2026, 12, 14, 5, 0), None)];
        let f = forecast(utc(2026, 12, 9, 15, 0), &later, None);
        assert_eq!(changes_at(&f, &tz, now), None);
    }
}
