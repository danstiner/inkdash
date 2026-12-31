//! What the weather widget says: today by the clock and the next three days. No drawing.

use std::fmt::{self, Write as _};

use protocol::weather::{
    CURRENT_SHOWN_FOR_S, CURRENT_SKEW_S, Condition, Day, Forecast, Hours, Reading,
};
use protocol::{Locale, TemperatureScale, TimeZone, UtcSeconds};

use crate::days;
use crate::hill::Scale;

/// What the widget says at `now`, or `None` when there is nothing it may show: the forecast
/// is stale, or none of its days with anything in them is today or one of the next three.
///
/// The forecast's day *i* is its `date` plus *i*, and today is the local date at `now`, so
/// the days are placed by date arithmetic alone and named by `Date::weekday` and the
/// locale.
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
    let degrees = |value| Degrees {
        digits: locale.digits.as_ref(),
        value,
    };
    // Today's place in the forecast's days: negative when the forecast is dated ahead.
    let shift = days::today_index(forecast.date, tz, now);
    // The day `ahead` days after today, if the forecast has anything for it, and its weekday.
    let day = |ahead: usize| {
        let i = usize::try_from(shift + ahead as i64).ok()?;
        let day = forecast.days.get(i).filter(|day| **day != Day::EMPTY)?;
        Some((day, locale.weekdays[(forecast.date.weekday() + i) % 7]))
    };
    let rows = std::array::from_fn(|row| {
        day(row + 1).map(|(day, weekday)| Row {
            weekday,
            condition: day.condition,
            high: degrees(day.high),
            low: degrees(day.low),
        })
    });
    let today = day(0).map_or(Day::EMPTY, |(day, _)| *day);
    // The hours are the forecast's first day's.
    let hill = forecast.today.filter(|_| shift == 0).map(|hours| {
        let (low, high) = (hours.degrees.iter().min(), hours.degrees.iter().max());
        let (low, high) = (*low.unwrap_or(&0), *high.unwrap_or(&0));
        let scale = Scale::of(low, high, locale.temperature_scale);
        let low_level = scale.level(f32::from(low)) as u16;
        Hill {
            hours,
            unit: locale.temperature_scale,
            high: (high != low).then(|| degrees(Some(high))),
            low: degrees(Some(low)),
            high_level: (scale.level(f32::from(high)) as u16)
                .min(low_level.saturating_sub(LABELS_APART)),
            low_level,
        }
    });
    if today == Day::EMPTY && rows == [None; ROWS] && hill.is_none() {
        return None;
    }
    Some(View {
        hill,
        today: Today {
            condition: today.condition,
            current: current(forecast, now).map(|value| degrees(Some(value))),
            high: degrees(today.high),
            low: degrees(today.low),
        },
        rows,
    })
}

/// The current reading's degrees while it is shown.
pub(crate) fn current(forecast: &Forecast, now: UtcSeconds) -> Option<i16> {
    let reading = forecast.current.filter(|r| {
        let (from, until) = reading_shown(r);
        (from..until).contains(&now)
    });
    reading.map(|r| r.degrees)
}

/// When the widget next changes by itself, after `now`: the next local midnight, when its days
/// move on; the start and the end of the current reading's time; and going stale. It may name
/// a time at which the view turns out the same, but never one later than a change. `None` when
/// the forecast is stale at `now`.
pub fn changes_at(forecast: &Forecast, tz: &TimeZone, now: UtcSeconds) -> Option<UtcSeconds> {
    let stale = stale_at(forecast, tz);
    if now >= stale {
        return None;
    }
    let midnight = tz.next_day_start(now);
    let readings = forecast.current.iter().flat_map(|r| {
        let (from, until) = reading_shown(r);
        [from, until]
    });
    let next = readings.filter(|at| *at > now).min();
    let at = next.map_or(stale, |at| at.min(stale)).min(midnight);
    debug_assert!(at > now, "{at:?} is not after {now:?}");
    Some(at)
}

/// The widget's words. Numbers are written whole with `°` and no unit; a missing high or low
/// is [`DASH`], and with no current reading there is no figure at all. They are written on
/// demand, so building the view allocates nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct View<'a> {
    /// Today's hours, when the forecast has them: the widget is then the hill alone.
    pub hill: Option<Hill<'a>>,
    pub today: Today<'a>,
    /// The days after today, by date: the first is tomorrow. A day the forecast lacks, or
    /// has nothing for, is `None`, and the widget draws no row for it.
    pub rows: [Option<Row<'a>>; ROWS],
}

/// The next days shown after today.
pub const ROWS: usize = 3;

/// Today's hours as a hill, and its highest and lowest hour, which stand beside it at their
/// levels: px down the hill's box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hill<'a> {
    pub hours: Hours,
    /// The unit the hours are in, which says where the hill's cuts are.
    pub unit: TemperatureScale,
    /// None when every hour is the same: the low alone says it.
    pub high: Option<Degrees<'a>>,
    pub low: Degrees<'a>,
    pub high_level: u16,
    pub low_level: u16,
}

/// The least px between the two labels' levels, so the labels of a still day are a line apart.
const LABELS_APART: u16 = 38;

/// Today's figure and its high and low. With no day for today in the forecast, no icon, no
/// figure and dashes for the high and low.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Today<'a> {
    pub condition: Option<Condition>,
    /// The current reading while it is shown. With none the widget draws no figure, not a
    /// dash: no reading was sent, or it is older than `CURRENT_SHOWN_FOR_S`.
    pub current: Option<Degrees<'a>>,
    pub high: Degrees<'a>,
    pub low: Degrees<'a>,
}

/// One of the next days.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row<'a> {
    /// The locale's short weekday.
    pub weekday: &'a str,
    pub condition: Option<Condition>,
    pub high: Degrees<'a>,
    pub low: Degrees<'a>,
}

/// A temperature, written when shown through [`Display`](fmt::Display): U+2212 (the true
/// minus, in every language) before a negative value, its digits, then `°`; [`DASH`] for none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Degrees<'a> {
    /// The locale's digit set, for a language that doesn't write 0 to 9; none for ASCII.
    digits: Option<&'a [&'a str; 10]>,
    /// Whole degrees.
    value: Option<i16>,
}

impl<'a> Degrees<'a> {
    pub(crate) fn new(locale: &'a Locale<'a>, value: i16) -> Self {
        Degrees {
            digits: locale.digits.as_ref(),
            value: Some(value),
        }
    }
}

impl fmt::Display for Degrees<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Some(n) = self.value else {
            return out.write_str(DASH);
        };
        if n < 0 {
            out.write_char('\u{2212}')?;
        }
        write_digits(out, n.unsigned_abs(), self.digits)?;
        out.write_char('°')
    }
}

/// Writes `n` in `digits`, ASCII for none.
pub(crate) fn write_digits(
    out: &mut impl fmt::Write,
    n: u16,
    digits: Option<&[&str; 10]>,
) -> fmt::Result {
    // At most five digits, most significant first, with no leading zeros and no buffer.
    for place in [10_000, 1000, 100, 10, 1] {
        if n >= place || place == 1 {
            let d = usize::from(n / place % 10);
            match digits {
                Some(set) => out.write_str(set[d])?,
                None => out.write_char(char::from(b'0' + d as u8))?,
            }
        }
    }
    Ok(())
}

/// What is written for a missing number.
pub const DASH: &str = "\u{2014}";

/// When a current reading is shown, from its first instant to the one after its last. Both
/// are rounded up to a minute boundary, so the reading changes with the clock's minute and
/// not a few seconds after it.
fn reading_shown(r: &Reading) -> (UtcSeconds, UtcSeconds) {
    (
        (r.observed - CURRENT_SKEW_S).minute_at_or_after(),
        (r.observed + (CURRENT_SHOWN_FOR_S + 1)).minute_at_or_after(),
    )
}

/// When the forecast goes stale: see [`days::stale_at`].
fn stale_at(forecast: &Forecast, tz: &TimeZone) -> UtcSeconds {
    days::stale_at(forecast.date, tz)
}

#[cfg(test)]
mod tests {
    use protocol::weather::DAYS_MAX;
    use protocol::{Date, TimeZoneChange};

    use super::*;

    const DAY_S: i64 = 86_400;

    /// A UTC date and time.
    fn utc(y: i64, m: i64, d: i64, h: i64, min: i64) -> UtcSeconds {
        let y = if m <= 2 { y - 1 } else { y };
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        UtcSeconds(((era * 146_097 + doe - 719_468) * 24 + h) * 3600 + min * 60)
    }

    const EST: TimeZone = TimeZone {
        offset_s: -5 * 3600,
        next: None,
    };

    /// A zone `before` hours from UTC until `at`, and `after` hours from then on.
    fn changing(before: i32, at: UtcSeconds, after: i32) -> TimeZone {
        TimeZone {
            offset_s: before * 3600,
            next: Some(TimeZoneChange {
                at,
                offset_s: after * 3600,
            }),
        }
    }

    /// Santiago in 2026: the clocks go forward at local midnight, from 00:00 to 01:00 on
    /// Sunday the 6th of September (04:00Z, with -4h before and -3h after).
    fn spring_forward() -> TimeZone {
        changing(-4, utc(2026, 9, 6, 4, 0), -3)
    }

    /// The clocks go back at local midnight, from 00:00 to 23:00 the day before.
    fn fall_back() -> TimeZone {
        changing(-3, utc(2026, 4, 5, 3, 0), -4)
    }

    /// The clocks go back at 00:30 local, from 00:30 to 23:30 the day before (03:30Z on
    /// the 5th of April, with -3h before and -4h after).
    fn half_past_midnight_back() -> TimeZone {
        changing(-3, utc(2026, 4, 5, 3, 30), -4)
    }

    /// Samoa-style: the clocks jump a whole day ahead at local midnight, from 00:00 on the
    /// 30th of December to 00:00 on the 31st (10:00Z).
    fn skipped_day() -> TimeZone {
        changing(-10, utc(2026, 12, 30, 10, 0), 14)
    }

    /// The local date written `y-m-d`.
    fn date(y: i64, m: i64, d: i64) -> Date {
        Date((utc(y, m, d, 0, 0).0 / DAY_S) as i32)
    }

    /// December 2026.
    fn dec(d: i64) -> Date {
        date(2026, 12, d)
    }

    fn day(condition: Option<Condition>, high: Option<i16>, low: Option<i16>) -> Day {
        Day {
            condition,
            high,
            low,
        }
    }

    /// `count` sunny days. Day `i` has a high of `10 + i` and a low of `i`.
    /// Instants at the ends of the range do not panic.
    #[test]
    fn extreme_instants_do_not_panic() {
        let far = TimeZone {
            offset_s: -5 * 3600,
            next: Some(TimeZoneChange {
                at: UtcSeconds::MIN,
                offset_s: -4 * 3600,
            }),
        };
        for observed in [i64::MAX, i64::MAX - 100, i64::MIN, i64::MIN + 100].map(UtcSeconds) {
            let f = forecast(Date(20_440), &days(4), reading(3, observed));
            for tz in [EST, far] {
                for now in [i64::MIN, -1, 0, 1_766_000_000, i64::MAX].map(UtcSeconds) {
                    let _ = view_at(&f, &tz, now);
                }
            }
        }
    }

    fn days(count: i16) -> Vec<Day> {
        (0..count)
            .map(|i| day(Some(Condition::Sunny), Some(10 + i), Some(i)))
            .collect()
    }

    fn forecast(date: Date, days: &[Day], current: Option<Reading>) -> Forecast {
        let mut all = [Day::EMPTY; DAYS_MAX];
        all[..days.len()].copy_from_slice(days);
        Forecast {
            today: None,
            date,
            days: all,
            current,
        }
    }

    fn reading(degrees: i16, observed: UtcSeconds) -> Option<Reading> {
        Some(Reading { degrees, observed })
    }

    fn degrees(value: Option<i16>) -> Degrees<'static> {
        Degrees {
            digits: None,
            value,
        }
    }

    /// The view with no locale.
    fn view_at(f: &Forecast, tz: &TimeZone, now: UtcSeconds) -> Option<View<'static>> {
        view(f, None, tz, now)
    }

    fn weekdays<'a>(v: &View<'a>) -> [Option<&'a str>; ROWS] {
        v.rows.map(|row| row.map(|row| row.weekday))
    }

    /// Today's figure as the widget writes it: nothing when no reading is shown.
    fn figure(v: &View) -> String {
        v.today.current.map(|c| c.to_string()).unwrap_or_default()
    }

    /// Today's high and low.
    fn high_low(v: &View) -> [String; 2] {
        [v.today.high.to_string(), v.today.low.to_string()]
    }

    #[test]
    fn today_is_the_day_of_the_local_date() {
        let f = forecast(dec(9), &days(4), None);
        // 23:30 on the 10th local is 04:30Z on the 11th: the 10th is today.
        let v = view_at(&f, &EST, utc(2026, 12, 11, 4, 30)).unwrap();
        assert_eq!(high_low(&v), ["11°", "1°"]);
        assert_eq!(weekdays(&v), [Some("Fri"), Some("Sat"), None]);
        // Half an hour later it is the 11th, and a forecast made the 10th has it.
        let f = forecast(dec(10), &days(4), None);
        let v = view_at(&f, &EST, utc(2026, 12, 11, 5, 0)).unwrap();
        assert_eq!(v.today.high.to_string(), "11°");
        assert_eq!(v.rows[0].unwrap().weekday, "Sat");
        // The 9th ends at 05:00Z on the 10th: the second before it is still the 9th.
        let f = forecast(dec(9), &days(4), None);
        let midnight = utc(2026, 12, 10, 5, 0);
        let before = view_at(&f, &EST, midnight - 1).unwrap();
        let after = view_at(&f, &EST, midnight).unwrap();
        assert_eq!(before.today.high.to_string(), "10°");
        assert_eq!(after.today.high.to_string(), "11°");
    }

    #[test]
    fn a_forecast_dated_yesterday_still_has_today() {
        let f = forecast(dec(9), &days(4), None);
        // 00:30 local on the 10th: the forecast's date, the 9th, is yesterday.
        let now = utc(2026, 12, 10, 5, 30);
        let v = view_at(&f, &EST, now).unwrap();
        assert_eq!(high_low(&v), ["11°", "1°"]);
        assert_eq!(weekdays(&v), [Some("Fri"), Some("Sat"), None]);
        // The third row is the accepted cost. The forecast goes stale at the midnight that
        // starts the 11th.
        assert_eq!(stale_at(&f, &EST), utc(2026, 12, 11, 5, 0));
    }

    #[test]
    fn a_forecast_dated_ahead_leaves_today_empty() {
        // The 9th local, with the forecast dated the 10th: tomorrow is its first day.
        let now = utc(2026, 12, 9, 16, 0);
        let v = view_at(&forecast(dec(10), &days(4), None), &EST, now).unwrap();
        assert_eq!(
            v.today,
            Today {
                condition: None,
                current: None,
                high: degrees(None),
                low: degrees(None)
            }
        );
        assert_eq!(weekdays(&v), [Some("Thu"), Some("Fri"), Some("Sat")]);
        assert_eq!(v.rows[0].unwrap().high.to_string(), "10°");
        // Not shown until the day comes into range: the 13th is three days after the 10th.
        assert_eq!(view_at(&forecast(dec(13), &days(4), None), &EST, now), None);
    }

    #[test]
    fn the_hill_is_of_the_forecasts_first_day_with_its_labels_a_line_apart() {
        let hours = |degrees| Hours {
            degrees,
            sky: [0; 24],
            wind: [0; 24],
        };
        let fahrenheit = Locale {
            temperature_scale: TemperatureScale::Fahrenheit,
            ..Locale::FALLBACK
        };
        let view = |f: &Forecast, now| view(f, Some(&fahrenheit), &EST, now).unwrap();
        let mut drizzle = [51; 25];
        drizzle[14] = 52;
        let days = [day(Some(Condition::Rainy), Some(52), Some(51)); 2];
        let mut f = forecast(dec(30), &days, None);
        f.today = Some(hours(drizzle));
        let hill = view(&f, utc(2026, 12, 30, 17, 0)).hill;
        let hill = hill.expect("the day's hours are its hill");
        assert_eq!(hill.high.unwrap().to_string(), "52\u{b0}");
        assert_eq!(hill.low.to_string(), "51\u{b0}");
        // A degree apart is 6 px on the scale.
        assert_eq!(hill.low_level - hill.high_level, LABELS_APART);

        // A still day has one label, and the day after has no hours: the rows come back.
        f.today = Some(hours([50; 25]));
        let still = view(&f, utc(2026, 12, 30, 17, 0)).hill;
        assert_eq!(still.unwrap().high, None);
        let tomorrow = view(&f, utc(2026, 12, 31, 17, 0));
        assert_eq!(tomorrow.hill, None);
    }

    #[test]
    fn a_day_with_nothing_draws_no_row() {
        let mut days = days(4);
        days[1] = Day::EMPTY;
        let f = forecast(dec(9), &days, None);
        let v = view_at(&f, &EST, utc(2026, 12, 9, 16, 0)).unwrap();
        assert_eq!(weekdays(&v), [None, Some("Fri"), Some("Sat")]);
        // The same gap as today shows dashes and no icon, and nothing else.
        let v = view_at(&f, &EST, utc(2026, 12, 10, 16, 0)).unwrap();
        assert_eq!(v.today.condition, None);
        assert_eq!(high_low(&v), [DASH, DASH]);
        assert_eq!(weekdays(&v), [Some("Fri"), Some("Sat"), None]);
        // A forecast with nothing in any day shows nothing.
        let f = forecast(dec(9), &[], None);
        assert_eq!(view_at(&f, &EST, utc(2026, 12, 9, 16, 0)), None);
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
        let now = utc(2026, 11, 1, 8, 0);
        let before = changing(-4, utc(2026, 11, 1, 6, 0), -5);
        for tz in [EST, before] {
            let v = view_at(&f, &tz, now).unwrap();
            assert_eq!(v.today.high.to_string(), "2°");
            assert_eq!(v.today.condition, Some(Condition::Rainy));
            assert_eq!(v.rows[0].unwrap().weekday, "Mon");
            // The forecast goes stale at the next midnight, at 05:00Z.
            assert_eq!(stale_at(&f, &tz), utc(2026, 11, 2, 5, 0));
        }
        // Before the change it is still the 31st.
        let v = view_at(&f, &before, utc(2026, 11, 1, 3, 0)).unwrap();
        assert_eq!(v.today.high.to_string(), "1°");
    }

    #[test]
    fn the_current_reading_is_shown_while_recent_and_nothing_stands_in_for_it() {
        let now = utc(2026, 12, 9, 18, 0);
        let current = |current| {
            let f = forecast(dec(9), &days(4), current);
            figure(&view_at(&f, &EST, now).unwrap())
        };
        let observed = |at| current(reading(-3, at));
        assert_eq!(observed(now - 1800), "\u{2212}3°");
        assert_eq!(observed(now - CURRENT_SHOWN_FOR_S), "\u{2212}3°");
        assert_eq!(observed(now - CURRENT_SHOWN_FOR_S - 1), "");
        assert_eq!(observed(now + CURRENT_SKEW_S), "\u{2212}3°");
        assert_eq!(observed(now + CURRENT_SKEW_S + 1), "");
        assert_eq!(current(None), "");
    }

    #[test]
    fn the_reading_changes_the_view_when_it_ages_out_or_comes_in() {
        let now = utc(2026, 12, 9, 18, 0);
        // A reading that is half an hour short of its limit.
        let f = forecast(
            dec(9),
            &days(4),
            reading(5, now + 1800 - CURRENT_SHOWN_FOR_S),
        );
        let out = now + 1800 + 60;
        assert_eq!(view_at(&f, &EST, out - 1), view_at(&f, &EST, now));
        assert_ne!(view_at(&f, &EST, out - 1), view_at(&f, &EST, out));
        // A stamp an hour ahead shows from five minutes before it.
        let f = forecast(dec(9), &days(4), reading(5, now + 3600));
        let into = now + 3600 - CURRENT_SKEW_S;
        assert_eq!(view_at(&f, &EST, into - 1), view_at(&f, &EST, now));
        assert_ne!(view_at(&f, &EST, into - 1), view_at(&f, &EST, into));
    }

    #[test]
    fn a_missing_number_is_a_dash_and_an_unknown_condition_has_no_icon() {
        let days = [day(None, None, Some(-12)), day(None, Some(7), None)];
        let f = forecast(dec(9), &days, None);
        let v = view_at(&f, &EST, utc(2026, 12, 9, 16, 0)).unwrap();
        assert_eq!(
            v.today,
            Today {
                condition: None,
                current: None,
                high: degrees(None),
                low: degrees(Some(-12))
            }
        );
        let row = v.rows[0].unwrap();
        assert_eq!(row.condition, None);
        assert_eq!([row.high.to_string(), row.low.to_string()], ["7°", DASH]);
    }

    #[test]
    fn fewer_than_four_days_draw_fewer_rows() {
        let f = forecast(dec(9), &days(2), None);
        let v = view_at(&f, &EST, utc(2026, 12, 9, 16, 0)).unwrap();
        assert_eq!(weekdays(&v), [Some("Thu"), None, None]);
        // On the last day there is no row, though there is still a view.
        let v = view_at(&f, &EST, utc(2026, 12, 10, 16, 0)).unwrap();
        assert_eq!(weekdays(&v), [None, None, None]);
    }

    #[test]
    fn a_stale_forecast_shows_nothing() {
        let f = forecast(dec(9), &days(4), reading(1, utc(2026, 12, 11, 4, 0)));
        // Made on the 9th: shown through the 10th, stale from local midnight on the 11th.
        let stale = utc(2026, 12, 11, 5, 0);
        assert!(view_at(&f, &EST, stale - 1).is_some());
        assert_eq!(view_at(&f, &EST, stale), None);
    }

    const ARABIC: [&str; 10] = ["٠", "١", "٢", "٣", "٤", "٥", "٦", "٧", "٨", "٩"];

    #[test]
    fn digits_come_from_the_locale() {
        let mut locale = Locale::FALLBACK;
        locale.digits = Some(ARABIC);
        locale.weekdays = ["a", "b", "c", "d", "e", "f", "g"];
        let now = utc(2026, 12, 9, 16, 0);
        let f = forecast(dec(9), &days(4), reading(23, now));
        let v = view(&f, Some(&locale), &EST, now).unwrap();
        assert_eq!(figure(&v), "٢٣°");
        assert_eq!(v.rows[0].unwrap().weekday, "d");
    }

    #[test]
    fn a_negative_temperature_is_written_with_the_true_minus() {
        let f = forecast(dec(9), &[day(None, Some(-5), Some(5))], None);
        let now = utc(2026, 12, 9, 16, 0);
        let v = view(&f, Some(&Locale::FALLBACK), &EST, now).unwrap();
        assert_eq!(high_low(&v), ["\u{2212}5°", "5°"]);
        let mut locale = Locale::FALLBACK;
        locale.digits = Some(ARABIC);
        let v = view(&f, Some(&locale), &EST, now).unwrap();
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
            assert_eq!(degrees(Some(n)).to_string(), want);
        }
    }

    #[test]
    fn a_reading_ages_out_with_the_minute_not_after_it() {
        // Observed at 09:00:37 local, it is twelve hours old at 21:00:37 and out at 21:00:38;
        // the minute that shows that is 21:01:00.
        let f = forecast(dec(9), &days(4), reading(5, utc(2026, 12, 9, 14, 0) + 37));
        let current = |now| figure(&view_at(&f, &EST, now).unwrap());
        let out = utc(2026, 12, 10, 2, 1);
        assert_eq!(current(out - 1), "5°");
        assert_eq!(current(out), "");
        // A stamp ahead comes in with a minute too: from 5 minutes before 09:00:37.
        let into = utc(2026, 12, 9, 13, 56);
        assert_eq!(current(into - 1), "");
        assert_eq!(current(into), "5°");
    }

    /// The dashboard looks again at the end of each local minute and at no other time.
    #[test]
    fn the_view_changes_only_at_the_end_of_a_local_minute() {
        let mut gapped = days(4);
        gapped[1] = Day::EMPTY;
        let shapes = [days(4), gapped, days(1)];
        // Each zone with the date its change falls on, so the sweep steps across the change.
        let zones = [
            (EST, dec(9)),
            (spring_forward(), date(2026, 9, 6)),
            (fall_back(), date(2026, 4, 5)),
            (half_past_midnight_back(), date(2026, 4, 5)),
            (skipped_day(), date(2026, 12, 30)),
        ];
        for (tz, changes) in zones {
            for back in -3..=1 {
                let date = changes.saturating_add(back);
                let noon = UtcSeconds(i64::from(date.0) * DAY_S + 12 * 3600);
                for days in &shapes {
                    for current in [None, reading(5, noon + 37), reading(5, noon + DAY_S)] {
                        let f = forecast(date, days, current);
                        // The zones are whole hours from UTC, so each step starts a minute.
                        let mut t = noon - 2 * DAY_S;
                        while t < noon + 3 * DAY_S {
                            let first = view_at(&f, &tz, t);
                            for s in [1, 30, 59] {
                                assert_eq!(
                                    view_at(&f, &tz, t + s),
                                    first,
                                    "date {} at {t}",
                                    date.0
                                );
                            }
                            t = t + 60;
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn clocks_going_back_after_midnight_go_back_to_the_day_before() {
        let tz = half_past_midnight_back();
        let f = forecast(date(2026, 4, 4), &days(4), None);
        // The 5th starts again at 04:00Z.
        let again = utc(2026, 4, 5, 4, 0);
        assert_ne!(view_at(&f, &tz, again - 1), view_at(&f, &tz, again));
        // Going back is itself a change of what is shown: today is the 4th again.
        let back = utc(2026, 4, 5, 3, 30);
        assert_ne!(view_at(&f, &tz, back - 60), view_at(&f, &tz, back));
    }

    #[test]
    fn a_day_the_clocks_skip_starts_at_the_change() {
        let tz = skipped_day();
        let change = utc(2026, 12, 30, 10, 0);
        let f = forecast(date(2026, 12, 28), &days(4), None);
        // The view changes at the change itself.
        assert_ne!(view_at(&f, &tz, change - 1), view_at(&f, &tz, change));
        // Staleness takes the same instant when the second day after the date is skipped.
        assert_eq!(stale_at(&f, &tz), change);
    }

    #[test]
    fn a_change_at_local_midnight_forward_starts_the_day_at_the_change() {
        let tz = spring_forward();
        let change = utc(2026, 9, 6, 4, 0);
        // The roll is the change, not an hour earlier.
        let f = forecast(date(2026, 9, 5), &days(4), None);
        let evening = utc(2026, 9, 6, 2, 0);
        assert_eq!(view_at(&f, &tz, change - 1), view_at(&f, &tz, evening));
        assert_ne!(view_at(&f, &tz, change - 1), view_at(&f, &tz, change));
        // A forecast made the day before goes stale at the end of the day after.
        assert_eq!(stale_at(&f, &tz), utc(2026, 9, 7, 3, 0));
    }

    #[test]
    fn a_change_at_local_midnight_back_starts_the_day_after_it() {
        let tz = fall_back();
        // 00:00 at -4h is 04:00Z; the hour from 03:00Z is 23:00 to 00:00 of the day before.
        let midnight = utc(2026, 4, 5, 4, 0);
        let f = forecast(date(2026, 4, 4), &days(4), None);
        let evening = utc(2026, 4, 5, 2, 0);
        assert_eq!(view_at(&f, &tz, midnight - 1), view_at(&f, &tz, evening));
        assert_ne!(view_at(&f, &tz, midnight - 1), view_at(&f, &tz, midnight));
    }

    #[test]
    fn with_no_day_in_range_nothing_shows_until_a_day_comes_into_it() {
        // Only the 9th, seen on the 10th: nothing shows.
        let f = forecast(dec(9), &days(1), None);
        assert_eq!(view_at(&f, &EST, utc(2026, 12, 10, 16, 0)), None);
        // Only the 13th, seen on the 9th: it is the third day ahead from the 10th, local
        // midnight, so that is when the view comes, whatever the reading.
        let now = utc(2026, 12, 9, 16, 0);
        let midnight = utc(2026, 12, 10, 5, 0);
        for current in [None, reading(5, now)] {
            let f = forecast(dec(13), &days(1), current);
            assert_eq!(view_at(&f, &EST, now), None);
            assert_eq!(view_at(&f, &EST, midnight - 1), None);
            assert!(view_at(&f, &EST, midnight).is_some());
        }
    }
}
