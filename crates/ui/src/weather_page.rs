//! What the weather page says and where its hill's parts are: a page the add-on sent, by the
//! clock. No drawing.

use localepack::Strings;
use protocol::weather::page::{ALERTS_MAX, FIGURES_MAX, FLAGS_MAX, Figure, PAGE_DAYS, Page};
use protocol::{List, Locale, TimeZone, UtcSeconds};

use crate::strings::{Key, text};
use crate::weather::Degrees;
use crate::weather_hill::Strip;

pub const HOUR_PX: u16 = 14;
pub const DAY_PX: u16 = 24 * HOUR_PX;
/// An hour of the picked day's own hill, which is as wide as the days'.
pub const DAY_HOUR_PX: u16 = DAYS as u16 * HOUR_PX;
/// The day columns: today and the next four.
pub const DAYS: usize = PAGE_DAYS;

/// The hour marks a day's degrees are written at, under its own hill: every third.
pub const THIRDS: usize = 9;

/// The hill's sides: the day columns' too.
pub const LEFT: u16 = 112;
pub const RIGHT: u16 = LEFT + DAYS as u16 * DAY_PX;

/// The page at one moment.
pub struct PageView<'a> {
    /// The figures of now, as the add-on wrote them.
    pub figures: List<'a, Figure<'a>, FIGURES_MAX>,
    pub days: [DayView<'a>; DAYS],
    /// The days' hours from today, end to end as one hill: as many days as have theirs, with
    /// none before them lacking.
    pub strip: Strip,
    /// The alerts that are not over, the most severe first.
    pub alerts: [Option<AlertView<'a>>; ALERTS_MAX],
    /// The first alert's hours over the hill, from its left to its right.
    pub bracket: Option<(u16, u16)>,
    /// A high or a low with its time: the first `{}` is the degrees, the second the time.
    pub at: &'a str,
    /// When the page next changes by itself.
    pub changes_at: UtcSeconds,
    locale: &'a Locale<'a>,
}

/// An alert. It starts and ends at a minute of a weekday, 0 being Monday.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AlertView<'a> {
    pub name: &'a str,
    pub starts: (u16, usize),
    pub ends: (u16, usize),
    /// What is between the two: `{}` is the end.
    pub until: &'a str,
    pub text: &'a str,
}

/// A day column's words. What the page lacks is none.
pub struct DayView<'a> {
    pub weekday: &'a str,
    /// In full, over the day's own hill.
    pub weekday_long: &'a str,
    pub day_of_month: u8,
    /// The highest and the lowest of its hours.
    pub high_low: Option<(Degrees<'a>, Degrees<'a>)>,
    /// The minutes of the day of the first hour marks as high and as low. The midnight that
    /// ends the day is written as the one that starts it.
    pub high_low_at: (u16, u16),
    /// The degrees at every third hour mark, from midnight to midnight.
    pub thirds: Option<[Degrees<'a>; THIRDS]>,
    pub chance: Option<u8>,
    pub total: &'a str,
    /// What the day is flagged for, such as its air; empty for none.
    pub flags: [&'a str; FLAGS_MAX],
}

/// `page` at `now`. None once the clock has passed every day the page holds.
pub fn view<'a>(
    page: &Page<'a>,
    locale: Option<&'a Locale<'a>>,
    pack: Option<Strings<'a>>,
    tz: &TimeZone,
    now: UtcSeconds,
) -> Option<PageView<'a>> {
    let locale = locale.unwrap_or(&Locale::FALLBACK);
    let today = tz.date_at(now);
    // The page's days start on the day it was made.
    let shift = today.days_since(page.date);
    if shift >= DAYS as i64 {
        return None;
    }
    let held = |column: usize| {
        let day = usize::try_from(shift + column as i64).ok();
        day.and_then(|i| page.days.get(i))
    };
    // The hill is one strip from today, so it ends at the first day without hours, and so do
    // the highs and lows over it.
    let hours = |column: usize| held(column)?.hours;
    let covered = (0..DAYS)
        .take_while(|column| hours(*column).is_some())
        .count();
    let days = std::array::from_fn(|column| {
        let date = today.saturating_add(column as i64);
        let day = held(column);
        let hours = hours(column).filter(|_| column < covered);
        let degrees = |value| Degrees::new(locale, value);
        let high_low = hours.and_then(|hours| {
            let marks = hours.degrees.iter().copied();
            Some((marks.clone().max()?, marks.min()?))
        });
        let at = |value| {
            let mark = hours.and_then(|hours| hours.degrees.iter().position(|d| *d == value));
            60 * mark.unwrap_or(0) as u16
        };
        DayView {
            weekday: locale.weekdays[date.weekday()],
            weekday_long: locale.weekdays_long.as_ref().unwrap_or(&locale.weekdays)[date.weekday()],
            day_of_month: date.day_of_month(),
            high_low: high_low.map(|(high, low)| (degrees(high), degrees(low))),
            high_low_at: high_low.map_or((0, 0), |(high, low)| (at(high), at(low))),
            thirds: hours
                .map(|hours| std::array::from_fn(|third| degrees(hours.degrees[3 * third]))),
            chance: day.and_then(|d| d.chance),
            total: day.map_or("", |d| d.total),
            flags: day.map_or([""; FLAGS_MAX], |d| d.flags),
        }
    });
    let mut strip = Strip::new(locale.temperature_scale);
    for hours in (0..covered).filter_map(hours) {
        strip.push(&hours);
    }

    // An hour is placed by its local date and hour, so a day of 23 or 25 hours keeps its column.
    let x_at = |at: UtcSeconds| {
        let column = u16::try_from(tz.date_at(at).days_since(today)).ok()?;
        let hour = tz.minute_of_day_at(at) / 60;
        (usize::from(column) < DAYS).then(|| LEFT + column * DAY_PX + hour * HOUR_PX)
    };
    let when = |at: UtcSeconds| (tz.minute_of_day_at(at), tz.date_at(at).weekday());
    let lasting = || page.alerts.iter().filter(|alert| alert.ends > now);
    let mut alerts = [None; ALERTS_MAX];
    for (view, alert) in alerts.iter_mut().zip(lasting()) {
        *view = Some(AlertView {
            name: alert.name,
            starts: when(alert.starts),
            ends: when(alert.ends),
            until: text(pack, Key::PackCalendarUntil),
            text: alert.text,
        });
    }
    let bracket = lasting().next().and_then(|alert| {
        let left = x_at(alert.starts.max(tz.day_start(today)))?;
        let right = x_at(alert.ends + -1).map_or(RIGHT, |last| last + HOUR_PX);
        // One that starts after it ends has none.
        (left < right).then_some((left, right))
    });

    let midnight = tz.next_day_start(now);
    let over = lasting().map(|alert| alert.ends).min();
    Some(PageView {
        figures: page.figures,
        days,
        strip,
        alerts,
        bracket,
        at: text(pack, Key::PackWeatherAt),
        changes_at: over.map_or(midnight, |at| at.min(midnight)),
        locale,
    })
}

impl<'a> PageView<'a> {
    pub fn locale(&self) -> &'a Locale<'a> {
        self.locale
    }

    /// The house's digits; none for ASCII.
    pub fn digits(&self) -> Option<&'a [&'a str; 10]> {
        self.locale.digits.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use protocol::weather::Hours;
    use protocol::weather::page::{Alert, PageDay};
    use protocol::{Date, TimeZone};

    use super::*;

    /// Thursday 24 December 2026.
    const TODAY: Date = Date(20_811);
    const UTC: TimeZone = TimeZone {
        offset_s: 0,
        next: None,
    };

    fn at(date: Date, hour: i64, minute: i64) -> UtcSeconds {
        UtcSeconds(i64::from(date.0) * 86_400 + hour * 3600 + minute * 60)
    }

    /// A page made today whose first `with_hours` days have hours: day *i*'s rise from 10 *i*.
    fn page<'a>(with_hours: usize) -> Page<'a> {
        Page {
            date: TODAY,
            now: None,
            days: std::array::from_fn(|i| PageDay {
                hours: (i < with_hours).then(|| Hours {
                    degrees: std::array::from_fn(|mark| (10 * i + mark) as i16),
                    sky: [0; 24],
                    wind: [0; 24],
                }),
                chance: Some(10 * i as u8),
                total: "",
                flags: [""; 2],
            }),
            figures: [][..].into(),
            alerts: [][..].into(),
        }
    }

    #[test]
    fn an_alert_goes_when_it_is_over_and_the_first_has_the_bracket() {
        let alert = |name, starts, ends| Alert {
            name,
            starts,
            ends,
            text: "",
        };
        let alerts = [
            alert("Storm", at(TODAY, -3, 0), at(TODAY, 11, 30)),
            alert("Wind", at(TODAY, 40, 0), at(TODAY, 300, 0)),
        ];
        let mut page = page(5);
        page.alerts = alerts[..].into();
        let look = |now| view(&page, None, None, &UTC, now).unwrap();
        fn names<'a>(page: &PageView<'a>) -> [&'a str; ALERTS_MAX] {
            page.alerts.map(|a| a.map_or("", |a| a.name))
        }

        // From the day's start, before which it began, to the end of the hour it ends in.
        let storm = look(at(TODAY, 10, 40));
        assert_eq!(names(&storm), ["Storm", "Wind", ""]);
        assert_eq!(storm.alerts[0].unwrap().ends, (11 * 60 + 30, 3));
        assert_eq!(storm.bracket, Some((LEFT, LEFT + 12 * HOUR_PX)));
        assert_eq!(storm.changes_at, at(TODAY, 11, 30));
        // The next one ends past the page's days.
        let wind = look(at(TODAY, 11, 30));
        assert_eq!(names(&wind), ["Wind", "", ""]);
        assert_eq!(wind.bracket, Some((LEFT + 40 * HOUR_PX, RIGHT)));
        assert_eq!(wind.changes_at, at(TODAY, 24, 0));

        let backwards = [alert("Backwards", at(TODAY, 30, 0), at(TODAY, 12, 0))];
        page.alerts = backwards[..].into();
        let backwards = view(&page, None, None, &UTC, at(TODAY, 10, 0));
        assert_eq!(backwards.unwrap().bracket, None);
    }

    #[test]
    fn a_held_page_follows_the_clock_until_its_days_are_over() {
        // The fifth day has no hours.
        let page = page(4);
        let look = |now| {
            view(&page, None, None, &UTC, now).map(|v| {
                let high_low = |day: &DayView| day.high_low.map(|(h, l)| format!("{h}/{l}"));
                let first = &v.days[0];
                (
                    (first.weekday, first.day_of_month, first.chance),
                    high_low(first),
                    high_low(&v.days[3]),
                    v.strip.hours(),
                )
            })
        };
        let high_low = |text: &str| Some(text.to_string());
        assert_eq!(
            look(at(TODAY, 9, 41)),
            Some((
                ("Thu", 24, Some(0)),
                high_low("24\u{b0}/0\u{b0}"),
                high_low("54\u{b0}/30\u{b0}"),
                96
            ))
        );
        // The next day: its column is the first, and the fourth is the day without hours.
        assert_eq!(
            look(at(TODAY, 35, 0)),
            Some((
                ("Fri", 25, Some(10)),
                high_low("34\u{b0}/10\u{b0}"),
                None,
                72
            ))
        );
        assert!(look(at(TODAY, 5 * 24, 0)).is_none());
        // A day without hours ends the hill, and the days after it have no high and low.
        let mut gap = page;
        gap.days[1].hours = None;
        let gap = view(&gap, None, None, &UTC, at(TODAY, 9, 41)).unwrap();
        assert_eq!(
            (gap.strip.hours(), gap.days[3].high_low.is_some()),
            (24, false)
        );
    }
}
