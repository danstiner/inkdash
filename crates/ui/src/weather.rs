//! What the weather widget says: today by the clock, the next three days, and when it next
//! changes with no new data. No drawing.

use std::fmt::{self, Write as _};

use protocol::weather::{CURRENT_MAX_AGE_S, CURRENT_SKEW_S, Condition, Day, Forecast, Reading};
use protocol::{Locale, TimeZone, TimeZoneChange, UtcMillis, UtcSeconds};

/// What the widget says at `now`, or `None` when there is nothing it may show: the forecast
/// is stale, or none of its days with anything in them is today or one of the next three.
///
/// The forecast's day *i* is its `date` plus *i*, and today is the local date at `now`, so
/// the days are placed by date arithmetic alone and named by `Date::weekday` and the
/// locale. A day with nothing in it draws no row.
pub fn view<'a>(
    forecast: &Forecast,
    locale: Option<&'a Locale<'a>>,
    tz: &TimeZone,
    now: UtcSeconds,
) -> Option<View<'a>> {
    if now >= stale_at(forecast, tz) {
        return None;
    }
    let shift = local_day(tz, now.0) - i64::from(forecast.date.0);
    let locale = locale.unwrap_or(&Locale::FALLBACK);
    let mut shown = false;
    let mut today_day = None;
    let mut rows = [None, None, None];
    for (i, day) in forecast.days.iter().enumerate() {
        if *day == Day::EMPTY {
            continue;
        }
        match usize::try_from(i as i64 - shift) {
            Ok(0) => {
                shown = true;
                today_day = Some(day);
            }
            Ok(n @ 1..=ROWS) => {
                shown = true;
                rows[n - 1] = Some(Row {
                    weekday: locale.weekdays[(forecast.date.weekday() + i) % 7],
                    condition: day.condition,
                    high: Degrees::new(locale, day.high),
                    low: Degrees::new(locale, day.low),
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
        .filter(|r| {
            let (from, until) = reading_shown(tz, r);
            (from..until).contains(&now.0)
        })
        .map(|r| r.degrees);
    let (high, low) = today_day.map_or((None, None), |d| (d.high, d.low));
    Some(View {
        today: Today {
            condition: today_day.and_then(|d| d.condition),
            current: Degrees::new(locale, current),
            high: Degrees::new(locale, high),
            low: Degrees::new(locale, low),
        },
        rows,
    })
}

/// The widget's words. Numbers are written whole with `°` and no unit; a missing one is
/// [`DASH`]. They are written on demand, so building the view allocates nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct View<'a> {
    pub today: Today<'a>,
    /// The days after today, by date: the first is tomorrow. A day the forecast lacks, or
    /// has nothing for, is `None`, and the widget draws no row for it.
    pub rows: [Option<Row<'a>>; ROWS],
}

/// The next days shown after today.
pub const ROWS: usize = 3;

/// Today's figure and its high and low. With no day for today in the forecast, no icon and
/// dashes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Today<'a> {
    pub condition: Option<Condition>,
    /// The current reading while it is recent, else [`DASH`].
    pub current: Degrees<'a>,
    pub high: Degrees<'a>,
    pub low: Degrees<'a>,
}

/// What is written for a missing number.
pub const DASH: &str = "\u{2014}";

/// What is written before a negative number, in every language: U+2212, the true minus.
const MINUS: char = '\u{2212}';

/// One of the next days.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row<'a> {
    /// The locale's short weekday.
    pub weekday: &'a str,
    pub condition: Option<Condition>,
    pub high: Degrees<'a>,
    pub low: Degrees<'a>,
}

/// A temperature as the locale writes it, through [`Display`](fmt::Display): the locale's
/// digits after [`MINUS`] for a negative number, then `°`; [`DASH`] for none. It holds the
/// locale rather than the text, as the locale's strings have no length limit a buffer could
/// be sized by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Degrees<'a> {
    locale: &'a Locale<'a>,
    n: Option<i16>,
}

impl<'a> Degrees<'a> {
    fn new(locale: &'a Locale<'a>, n: Option<i16>) -> Self {
        Self { locale, n }
    }
}

impl fmt::Display for Degrees<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Some(n) = self.n else {
            return out.write_str(DASH);
        };
        if n < 0 {
            out.write_char(MINUS)?;
        }
        // At most five digits, written most significant first without a buffer.
        let n = n.unsigned_abs();
        let mut place = 10_000;
        while place > 1 && n / place == 0 {
            place /= 10;
        }
        while place > 0 {
            let d = usize::from(n / place % 10);
            match self.locale.digits {
                Some(set) => out.write_str(set[d])?,
                None => out.write_char(char::from(b'0' + d as u8))?,
            }
            place /= 10;
        }
        out.write_char('°')
    }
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
    let back = clocks_back_before(tz, now.0, today);
    let date = i64::from(forecast.date.0);
    // The days with something in them, as (index, how many days ahead of today).
    let days = || {
        forecast
            .days
            .iter()
            .enumerate()
            .filter(|(_, d)| **d != Day::EMPTY)
            .map(|(i, _)| (i as i64, date + i as i64 - today))
    };
    if !days().any(|(_, ahead)| (0..=ROWS as i64).contains(&ahead)) {
        // The first day to come into range does so at the midnight that makes it the
        // fourth day ahead at most, and nothing else changes until then.
        let (i, _) = days().find(|(_, ahead)| *ahead > ROWS as i64)?;
        let at = day_starts_after(tz, now.0, date + i - ROWS as i64);
        return Some(UtcSeconds(back.map_or(at, |b| b.min(at))));
    }
    let midnight = day_starts_after(tz, now.0, today + 1);
    let reading = forecast.current.map(|r| {
        let (from, until) = reading_shown(tz, &r);
        if now.0 < from { from } else { until }
    });
    [
        Some(midnight),
        back,
        reading,
        Some(stale_at(forecast, tz).0),
    ]
    .into_iter()
    .flatten()
    .filter(|at| *at > now.0)
    .min()
    .map(UtcSeconds)
}

/// When a current reading is shown, from its first instant to the one after its last. Both
/// are the next local minute boundary, so the reading changes with the clock's minute and
/// not a few seconds after it.
fn reading_shown(tz: &TimeZone, r: &Reading) -> (i64, i64) {
    let from = r.observed.0.saturating_sub(CURRENT_SKEW_S);
    let until = r.observed.0.saturating_add(CURRENT_MAX_AGE_S + 1);
    (minute_after(tz, from), minute_after(tz, until))
}

/// The first local minute boundary at or after `at`.
fn minute_after(tz: &TimeZone, at: i64) -> i64 {
    let offset = i64::from(tz.offset_s_at(UtcMillis(at.saturating_mul(1000))));
    (at.saturating_add(offset) + 59).div_euclid(60) * 60 - offset
}

/// When the forecast goes stale: the first instant of the second local day after its `date`,
/// so it is shown on the day it was built and the day after, and stays stale once that has
/// come. Going by the date means no past instant needs an offset the zone may no longer know.
fn stale_at(forecast: &Forecast, tz: &TimeZone) -> UtcSeconds {
    UtcSeconds(day_starts_after(
        tz,
        i64::MIN,
        i64::from(forecast.date.0) + 2,
    ))
}

/// The first instant after `after` whose local date is `day` or later. A day the clocks skip
/// starts at the change, and a midnight that comes twice counts once `after` is past the
/// first. The offset has two values at most, so each is tried and the earlier instant wins.
fn day_starts_after(tz: &TimeZone, after: i64, day: i64) -> i64 {
    let start = |offset: i32| day.saturating_mul(DAY_S) - i64::from(offset);
    let first = after.saturating_add(1);
    let Some(change) = tz.next else {
        return first.max(start(tz.offset_s));
    };
    let from = change_at(change);
    let before = first.max(start(tz.offset_s));
    let then = first.max(from).max(start(change.offset_s));
    if before < from {
        before.min(then)
    } else {
        then
    }
}

/// The first instant after `after` that is a change of offset taking the local date back
/// to before `today`, if there is one.
fn clocks_back_before(tz: &TimeZone, after: i64, today: i64) -> Option<i64> {
    let at = change_at(tz.next?);
    (at > after && local_day(tz, at) < today).then_some(at)
}

/// The change's instant in whole seconds, rounded up.
fn change_at(change: TimeZoneChange) -> i64 {
    -(-change.at.0).div_euclid(1000)
}

/// The local day holding `at`, in days since the epoch.
fn local_day(tz: &TimeZone, at: i64) -> i64 {
    let offset = tz.offset_s_at(UtcMillis(at.saturating_mul(1000)));
    at.saturating_add(i64::from(offset)).div_euclid(DAY_S)
}

const DAY_S: i64 = 86_400;

#[cfg(test)]
mod tests {
    use protocol::weather::{DAYS_MAX, Date};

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

    fn day(condition: Option<Condition>, high: Option<i16>, low: Option<i16>) -> Day {
        Day {
            condition,
            high,
            low,
        }
    }

    /// The local date written `y-m-d`.
    fn date(y: i64, m: i64, d: i64) -> Date {
        Date((utc(y, m, d, 0, 0) / DAY_S) as i32)
    }

    /// December 2026.
    fn dec(d: i64) -> Date {
        date(2026, 12, d)
    }

    /// `count` sunny days. Day `i` has a high of `10 + i` and a low of `i`.
    fn days(count: i64) -> Vec<Day> {
        (0..count)
            .map(|i| day(Some(Condition::Sunny), Some(10 + i as i16), Some(i as i16)))
            .collect()
    }

    fn forecast(date: Date, days: &[Day], current: Option<Reading>) -> Forecast {
        let mut all = [Day::EMPTY; DAYS_MAX];
        all[..days.len()].copy_from_slice(days);
        Forecast {
            date,
            days: all,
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

    fn weekdays<'a>(v: &View<'a>) -> Vec<Option<&'a str>> {
        v.rows
            .iter()
            .map(|r| r.as_ref().map(|r| r.weekday))
            .collect()
    }

    #[test]
    fn today_is_the_day_of_the_local_date() {
        let days = days(4);
        let f = forecast(dec(9), &days, None);
        let tz = zone(EST);
        // 23:30 on the 10th local is 04:30Z on the 11th: the 10th is today.
        let v = view(&f, None, &tz, at(utc(2026, 12, 11, 4, 30))).unwrap();
        assert_eq!(v.today.high.to_string(), "11°");
        assert_eq!(v.today.low.to_string(), "1°");
        assert_eq!(weekdays(&v), [Some("Fri"), Some("Sat"), None]);
        // Half an hour later it is the 11th, and a forecast made the 10th has it.
        let f = forecast(dec(10), &days, None);
        let v = view(&f, None, &tz, at(utc(2026, 12, 11, 5, 0))).unwrap();
        assert_eq!(v.today.high.to_string(), "11°");
        assert_eq!(v.rows[0].as_ref().unwrap().weekday.to_string(), "Sat");
    }

    #[test]
    fn a_forecast_dated_yesterday_still_has_today() {
        let days = days(4);
        let f = forecast(dec(9), &days, None);
        // 00:30 local on the 10th: the forecast's date, the 9th, is yesterday.
        let v = view(&f, None, &zone(EST), at(utc(2026, 12, 10, 5, 30))).unwrap();
        assert_eq!(
            [v.today.high.to_string(), v.today.low.to_string()],
            ["11°", "1°"]
        );
        assert_eq!(weekdays(&v), [Some("Fri"), Some("Sat"), None]);
        // The third row is the accepted cost. The midnight that starts the 11th is the next
        // change, and also when the forecast goes stale.
        let tz = zone(EST);
        let now = at(utc(2026, 12, 10, 5, 30));
        assert_eq!(changes_at(&f, &tz, now), Some(at(utc(2026, 12, 11, 5, 0))));
        assert_eq!(stale_at(&f, &tz), at(utc(2026, 12, 11, 5, 0)));
    }

    #[test]
    fn a_forecast_dated_ahead_leaves_today_empty() {
        let days = days(4);
        let f = forecast(dec(10), &days, None);
        // The 9th local, with the forecast dated the 10th: tomorrow is its first day.
        let v = view(&f, None, &zone(EST), at(utc(2026, 12, 9, 16, 0))).unwrap();
        assert_eq!(
            v.today,
            Today {
                condition: None,
                current: Degrees::new(&Locale::FALLBACK, None),
                high: Degrees::new(&Locale::FALLBACK, None),
                low: Degrees::new(&Locale::FALLBACK, None)
            }
        );
        assert_eq!(weekdays(&v), [Some("Thu"), Some("Fri"), Some("Sat")]);
        assert_eq!(v.rows[0].as_ref().unwrap().high.to_string(), "10°");
        // Not shown until the day comes into range: the 13th is three days after the 10th.
        let f = forecast(dec(13), &days, None);
        let now = at(utc(2026, 12, 9, 16, 0));
        assert_eq!(view(&f, None, &zone(EST), now), None);
    }

    #[test]
    fn a_day_with_nothing_draws_no_row() {
        let mut days = days(4);
        days[1] = day(None, None, None);
        let f = forecast(dec(9), &days, None);
        let tz = zone(EST);
        let v = view(&f, None, &tz, at(utc(2026, 12, 9, 16, 0))).unwrap();
        assert_eq!(weekdays(&v), [None, Some("Fri"), Some("Sat")]);
        // The same gap as today shows dashes and no icon, and nothing else.
        let v = view(&f, None, &tz, at(utc(2026, 12, 10, 16, 0))).unwrap();
        assert_eq!(
            (
                v.today.condition,
                v.today.high.to_string(),
                v.today.low.to_string()
            ),
            (None, DASH.to_owned(), DASH.to_owned())
        );
        assert_eq!(weekdays(&v), [Some("Fri"), Some("Sat"), None]);
        // A forecast of gaps in range shows nothing.
        let gaps = [day(None, None, None), day(None, None, None)];
        let f = forecast(dec(9), &gaps, None);
        assert_eq!(view(&f, None, &tz, at(utc(2026, 12, 9, 16, 0))), None);
        assert_eq!(changes_at(&f, &tz, at(utc(2026, 12, 9, 16, 0))), None);
    }

    #[test]
    fn midnight_moves_today_along() {
        let days = days(4);
        let f = forecast(dec(9), &days, None);
        let tz = zone(EST);
        let now = at(utc(2026, 12, 10, 20, 0));
        let next = changes_at(&f, &tz, now).unwrap();
        assert_eq!(next, at(utc(2026, 12, 11, 5, 0)));
        assert_ne!(
            view(&f, None, &tz, at(next.0 - 1)),
            view(&f, None, &tz, next)
        );
    }

    /// The clocks go back at 06:00Z on Sunday 2026-11-01. The days are named from the date,
    /// so it does not matter that the zone knows only the new offset, which does not fit
    /// the midnight before the change.
    #[test]
    fn a_fall_back_day_is_named_with_only_the_new_offset_known() {
        let days = [
            day(None, Some(1), Some(0)),
            day(Some(Condition::Rainy), Some(2), Some(1)),
            day(Some(Condition::Snowy), Some(3), Some(2)),
        ];
        let f = forecast(date(2026, 10, 31), &days, None);
        // 03:00 EST on the 1st, after the change: only the new offset is known.
        let now = at(utc(2026, 11, 1, 8, 0));
        let after = zone(EST);
        let before = TimeZone {
            offset_s: EDT,
            next: Some(TimeZoneChange {
                at: protocol::UtcMillis(utc(2026, 11, 1, 6, 0) * 1000),
                offset_s: EST,
            }),
        };
        for tz in [after, before] {
            let v = view(&f, None, &tz, now).unwrap();
            assert_eq!(v.today.high.to_string(), "2°");
            assert_eq!(v.today.condition, Some(Condition::Rainy));
            assert_eq!(v.rows[0].as_ref().unwrap().weekday.to_string(), "Mon");
            // The next midnight is at 05:00Z, which is also when the forecast goes stale.
            assert_eq!(changes_at(&f, &tz, now), Some(at(utc(2026, 11, 2, 5, 0))));
        }
        // Before the change it is still the 31st.
        let v = view(&f, None, &before, at(utc(2026, 11, 1, 3, 0))).unwrap();
        assert_eq!(v.today.high.to_string(), "1°");
    }

    #[test]
    fn the_current_reading_is_shown_while_recent() {
        let days = days(4);
        let tz = zone(EST);
        let now = utc(2026, 12, 9, 18, 0);
        let current = |observed| forecast(dec(9), &days, reading(-3, observed));
        let shown = |f: &Forecast, now| {
            view(f, None, &tz, at(now))
                .unwrap()
                .today
                .current
                .to_string()
        };
        assert_eq!(shown(&current(now - 1800), now), "\u{2212}3°");
        assert_eq!(shown(&current(now - CURRENT_MAX_AGE_S), now), "\u{2212}3°");
        assert_eq!(shown(&current(now - CURRENT_MAX_AGE_S - 1), now), DASH);
        assert_eq!(shown(&current(now + CURRENT_SKEW_S), now), "\u{2212}3°");
        assert_eq!(shown(&current(now + CURRENT_SKEW_S + 1), now), DASH);
        assert_eq!(shown(&forecast(dec(9), &days, None), now), DASH);
    }

    #[test]
    fn the_reading_changes_the_view_when_it_ages_out_or_comes_in() {
        let days = days(4);
        let tz = zone(EST);
        let now = utc(2026, 12, 9, 18, 0);
        let f = forecast(dec(9), &days, reading(5, now - 1800));
        let out = changes_at(&f, &tz, at(now)).unwrap();
        assert_eq!(out.0, now - 1800 + CURRENT_MAX_AGE_S + 60);
        assert_ne!(view(&f, None, &tz, at(out.0 - 1)), view(&f, None, &tz, out));
        // A stamp an hour ahead shows from five minutes before it.
        let f = forecast(dec(9), &days, reading(5, now + 3600));
        let into = changes_at(&f, &tz, at(now)).unwrap();
        assert_eq!(into.0, now + 3600 - CURRENT_SKEW_S);
        assert_ne!(
            view(&f, None, &tz, at(into.0 - 1)),
            view(&f, None, &tz, into)
        );
    }

    #[test]
    fn a_missing_number_is_a_dash_and_an_unknown_condition_has_no_icon() {
        let days = [day(None, None, Some(-12)), day(None, Some(7), None)];
        let f = forecast(dec(9), &days, None);
        let v = view(&f, None, &zone(EST), at(utc(2026, 12, 9, 16, 0))).unwrap();
        assert_eq!(
            v.today,
            Today {
                condition: None,
                current: Degrees::new(&Locale::FALLBACK, None),
                high: Degrees::new(&Locale::FALLBACK, None),
                low: Degrees::new(&Locale::FALLBACK, Some(-12))
            }
        );
        let row = v.rows[0].as_ref().unwrap();
        assert_eq!(
            (row.condition, row.high.to_string(), row.low.to_string()),
            (None, "7°".to_owned(), DASH.to_owned())
        );
    }

    #[test]
    fn fewer_than_four_days_draw_fewer_rows() {
        let days = days(2);
        let f = forecast(dec(9), &days, None);
        let v = view(&f, None, &zone(EST), at(utc(2026, 12, 9, 16, 0))).unwrap();
        assert!(v.rows[0].is_some() && v.rows[1].is_none() && v.rows[2].is_none());
        // Past the last day there is nothing, though the forecast is not yet stale.
        assert_eq!(
            view(&f, None, &zone(EST), at(utc(2026, 12, 10, 16, 0))).map(|v| v.rows[0].is_none()),
            Some(true)
        );
        let one = days[..1].to_vec();
        let f = forecast(dec(9), &one, None);
        assert_eq!(
            view(&f, None, &zone(EST), at(utc(2026, 12, 10, 16, 0))),
            None
        );
    }

    #[test]
    fn a_stale_forecast_shows_nothing() {
        let days = days(4);
        let f = forecast(dec(9), &days, reading(1, utc(2026, 12, 11, 4, 0)));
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
        let days = days(4);
        let tz = zone(EST);
        // 23:00 local on the 10th, a reading from 22:30 ages out at 00:30, after midnight.
        let now = utc(2026, 12, 11, 4, 0);
        let f = forecast(dec(10), &days, reading(1, now - 1800));
        assert_eq!(
            changes_at(&f, &tz, at(now)),
            Some(at(utc(2026, 12, 11, 5, 0)))
        );
        // Stale first: made on the 9th, now the evening of the 10th is the last evening.
        let f = forecast(dec(9), &days, None);
        assert_eq!(
            changes_at(&f, &tz, at(now)),
            Some(at(utc(2026, 12, 11, 5, 0)))
        );
        // A reading that ages out before midnight.
        let f = forecast(dec(10), &days, reading(1, now - CURRENT_MAX_AGE_S + 60));
        assert_eq!(changes_at(&f, &tz, at(now)), Some(at(now + 120)));
    }

    #[test]
    fn digits_come_from_the_locale() {
        let mut locale = Locale::FALLBACK;
        locale.digits = Some(["٠", "١", "٢", "٣", "٤", "٥", "٦", "٧", "٨", "٩"]);
        locale.weekdays = ["a", "b", "c", "d", "e", "f", "g"];
        let days = days(4);
        let f = forecast(dec(9), &days, reading(23, utc(2026, 12, 9, 16, 0)));
        let v = view(&f, Some(&locale), &zone(EST), at(utc(2026, 12, 9, 16, 0))).unwrap();
        assert_eq!(v.today.current.to_string(), "٢٣°");
        assert_eq!(v.rows[0].as_ref().unwrap().weekday.to_string(), "d");
    }

    #[test]
    fn a_reading_ages_out_with_the_minute_not_after_it() {
        let days = days(4);
        let tz = zone(EST);
        // Observed at 09:00:37 local, it is two hours old at 11:00:37 and out at 11:00:38;
        // the minute that shows that is 11:01:00.
        let observed = utc(2026, 12, 9, 14, 0) + 37;
        let f = forecast(dec(9), &days, reading(5, observed));
        let now = at(utc(2026, 12, 9, 15, 30));
        let out = at(utc(2026, 12, 9, 16, 1));
        assert_eq!(changes_at(&f, &tz, now), Some(out));
        assert_eq!(
            view(&f, None, &tz, at(out.0 - 1))
                .unwrap()
                .today
                .current
                .to_string(),
            "5°"
        );
        assert_eq!(
            view(&f, None, &tz, out).unwrap().today.current.to_string(),
            DASH
        );
        // A stamp ahead comes in with a minute too: from 5 minutes before 09:00:37.
        let into = at(utc(2026, 12, 9, 13, 56));
        let f = forecast(dec(9), &days, reading(5, observed));
        assert_eq!(changes_at(&f, &tz, at(utc(2026, 12, 9, 13, 0))), Some(into));
    }

    #[test]
    fn a_negative_temperature_is_written_with_the_true_minus() {
        let days = [day(None, Some(-5), Some(5))];
        let f = forecast(dec(9), &days, None);
        let now = at(utc(2026, 12, 9, 16, 0));
        let v = view(&f, Some(&Locale::FALLBACK), &zone(EST), now).unwrap();
        assert_eq!(
            [v.today.high.to_string(), v.today.low.to_string()],
            ["\u{2212}5°", "5°"]
        );
        let mut locale = Locale::FALLBACK;
        locale.digits = Some(["٠", "١", "٢", "٣", "٤", "٥", "٦", "٧", "٨", "٩"]);
        let v = view(&f, Some(&locale), &zone(EST), now).unwrap();
        assert_eq!(v.today.high.to_string(), "\u{2212}٥°");
    }

    #[test]
    fn every_width_of_number_is_written_whole() {
        for (n, want) in [
            (0, "0°"),
            (7, "7°"),
            (10, "10°"),
            (100, "100°"),
            (104, "104°"),
            (-14, "\u{2212}14°"),
            (i16::MAX, "32767°"),
            (i16::MIN, "\u{2212}32768°"),
        ] {
            assert_eq!(Degrees::new(&Locale::FALLBACK, Some(n)).to_string(), want);
        }
    }

    #[test]
    fn the_view_does_not_change_before_changes_at() {
        let full = days(4);
        let mut gapped = days(4);
        gapped[1] = Day::EMPTY;
        let one = days(1);
        let shapes = [&full[..], &gapped[..], &one[..]];
        // Each zone with the date its change falls on, so the sweep steps across the change.
        let zones = [
            (zone(EST), dec(9)),
            (spring_forward(), date(2026, 9, 6)),
            (fall_back(), date(2026, 4, 5)),
            (half_past_midnight_back(), date(2026, 4, 5)),
            (skipped_day(), date(2026, 12, 30)),
        ];
        for (tz, changes) in zones {
            for back in -3..=1 {
                let date = Date(changes.0 + back);
                for days in shapes {
                    let noon = i64::from(date.0) * DAY_S + 12 * 3600;
                    for current in [None, reading(5, noon + 37), reading(5, noon + DAY_S)] {
                        let f = forecast(date, days, current);
                        let end = noon + 3 * DAY_S;
                        let mut t = noon - 2 * DAY_S;
                        while t < end {
                            let next =
                                changes_at(&f, &tz, at(t)).map_or(t + 600, |c| c.0.min(t + 600));
                            assert!(next > t, "date {} at {t}", date.0);
                            assert_eq!(
                                view(&f, None, &tz, at(next - 1)),
                                view(&f, None, &tz, at(t)),
                                "date {} at {t}",
                                date.0
                            );
                            t = next;
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn clocks_going_back_after_midnight_wake_at_the_second_midnight() {
        let tz = half_past_midnight_back();
        let days = days(4);
        let f = forecast(date(2026, 4, 4), &days, None);
        // Ten minutes after the change it is 23:40 on the 4th, and the 5th starts again at 04:00Z.
        let now = at(utc(2026, 4, 5, 3, 40));
        assert_eq!(
            local_day(&tz, now.0),
            local_day(&tz, utc(2026, 4, 4, 12, 0))
        );
        assert_eq!(changes_at(&f, &tz, now), Some(at(utc(2026, 4, 5, 4, 0))));
        // Going back is itself a change of what is shown: today is the 4th again.
        let before = at(utc(2026, 4, 5, 3, 29));
        assert_eq!(
            changes_at(&f, &tz, before),
            Some(at(utc(2026, 4, 5, 3, 30)))
        );
        assert_ne!(
            view(&f, None, &tz, before),
            view(&f, None, &tz, at(utc(2026, 4, 5, 3, 30)))
        );
    }

    #[test]
    fn a_day_the_clocks_skip_starts_at_the_change() {
        let tz = skipped_day();
        let change = utc(2026, 12, 30, 10, 0);
        let skipped = local_day(&tz, change - 1) + 1;
        assert_eq!(day_starts_after(&tz, i64::MIN, skipped), change);
        assert_eq!(local_day(&tz, change), skipped + 1);
        let days = days(4);
        let f = forecast(date(2026, 12, 28), &days, None);
        // From the 29th the next change is the change itself, and the view agrees.
        let now = at(utc(2026, 12, 30, 9, 0));
        assert_eq!(changes_at(&f, &tz, now), Some(at(change)));
        assert_ne!(
            view(&f, None, &tz, at(change - 1)),
            view(&f, None, &tz, at(change))
        );
        // Staleness takes the same instant when the second day after the date is skipped.
        let f = forecast(date(2026, 12, 28), &days, None);
        assert_eq!(stale_at(&f, &tz), at(change));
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

    /// The clocks go back at 00:30 local, from 00:30 to 23:30 the day before (03:30Z on
    /// the 5th of April, with -3h before and -4h after).
    fn half_past_midnight_back() -> TimeZone {
        TimeZone {
            offset_s: -3 * 3600,
            next: Some(TimeZoneChange {
                at: UtcMillis(utc(2026, 4, 5, 3, 30) * 1000),
                offset_s: -4 * 3600,
            }),
        }
    }

    /// Samoa-style: the clocks jump a whole day ahead at local midnight, from 00:00 on the
    /// 30th of December to 00:00 on the 31st (10:00Z).
    fn skipped_day() -> TimeZone {
        TimeZone {
            offset_s: -10 * 3600,
            next: Some(TimeZoneChange {
                at: UtcMillis(utc(2026, 12, 30, 10, 0) * 1000),
                offset_s: 14 * 3600,
            }),
        }
    }

    #[test]
    fn a_change_at_local_midnight_forward_starts_the_day_at_the_change() {
        let tz = spring_forward();
        let day = local_day(&tz, utc(2026, 9, 6, 12, 0));
        assert_eq!(day_starts_after(&tz, i64::MIN, day), utc(2026, 9, 6, 4, 0));
        assert_eq!(local_day(&tz, utc(2026, 9, 6, 4, 0) - 1), day - 1);
        // From the evening before, the roll is the change, not an hour earlier.
        let days = days(4);
        let f = forecast(date(2026, 9, 5), &days, None);
        let now = at(utc(2026, 9, 6, 2, 0));
        assert_eq!(changes_at(&f, &tz, now), Some(at(utc(2026, 9, 6, 4, 0))));
        assert_ne!(
            view(&f, None, &tz, at(utc(2026, 9, 6, 4, 0) - 1)),
            view(&f, None, &tz, at(utc(2026, 9, 6, 4, 0)))
        );
        // A forecast made the day before goes stale at the end of the day after.
        assert_eq!(
            stale_at(&f, &tz).0,
            day_starts_after(&tz, i64::MIN, day + 1)
        );
    }

    #[test]
    fn a_change_at_local_midnight_back_starts_the_day_after_it() {
        let tz = fall_back();
        let day = local_day(&tz, utc(2026, 4, 5, 12, 0));
        // 00:00 at -4h is 04:00Z; the hour from 03:00Z is 23:00 to 00:00 of the day before.
        assert_eq!(day_starts_after(&tz, i64::MIN, day), utc(2026, 4, 5, 4, 0));
        assert_eq!(local_day(&tz, utc(2026, 4, 5, 4, 0) - 1), day - 1);
        let days = days(4);
        let f = forecast(date(2026, 4, 4), &days, None);
        let now = at(utc(2026, 4, 5, 2, 0));
        assert_eq!(changes_at(&f, &tz, now), Some(at(utc(2026, 4, 5, 4, 0))));
    }

    #[test]
    fn with_no_day_in_range_only_a_coming_day_changes_anything() {
        let tz = zone(EST);
        // Only the 9th, seen on the 10th: nothing shows now, and nothing comes.
        let past = days(1);
        let f = forecast(dec(9), &past, None);
        let now = at(utc(2026, 12, 10, 16, 0));
        assert_eq!(view(&f, None, &tz, now), None);
        assert_eq!(changes_at(&f, &tz, now), None);
        // Only the 13th, seen on the 9th: it is the third day ahead from the 10th, local
        // midnight, so that is when the view changes.
        let later = days(1);
        let f = forecast(dec(13), &later, None);
        let now = at(utc(2026, 12, 9, 16, 0));
        assert_eq!(view(&f, None, &tz, now), None);
        assert_eq!(changes_at(&f, &tz, now), Some(at(utc(2026, 12, 10, 5, 0))));
        assert!(view(&f, None, &tz, at(utc(2026, 12, 10, 5, 0))).is_some());
        // Four days from the 14th, seen on the 9th: the first comes in on the 11th, as the
        // third day ahead, well before the forecast goes stale at the end of the 15th.
        let four = days(4);
        let f = forecast(dec(14), &four, None);
        assert_eq!(changes_at(&f, &tz, now), Some(at(utc(2026, 12, 11, 5, 0))));
    }
}
