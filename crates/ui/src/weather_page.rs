//! What the weather page says: a page the add-on sent, by the clock. No drawing.

use protocol::weather::page::{PAGE_DAYS, Page};
use protocol::weather::{Condition, Forecast};
use protocol::{Locale, TimeZone, UtcSeconds};

use crate::weather::{self, Degrees};

/// The day columns: today and the next four.
pub const DAYS: usize = PAGE_DAYS;
const HOUR_S: i64 = 3600;

/// The page at one moment.
pub struct PageView<'a> {
    /// The condition of the hour in progress.
    pub now_icon: Option<Condition>,
    /// The current reading, by the widget's rule.
    pub now_degrees: Option<Degrees<'a>>,
    pub days: [DayView<'a>; DAYS],
    /// When the page next changes by itself.
    pub changes_at: UtcSeconds,
    locale: &'a Locale<'a>,
}

/// A day column's words and icons. What the page lacks is none.
pub struct DayView<'a> {
    pub weekday: &'a str,
    pub day_of_month: u8,
    pub day: Option<Condition>,
    pub night: Option<Condition>,
}

/// `page` at `now`, with the reading of the weather widget's `forecast`. None once the clock has
/// passed every hour the page holds.
pub fn view<'a>(
    page: &Page<'a>,
    forecast: Option<&Forecast>,
    locale: Option<&'a Locale<'a>>,
    tz: &TimeZone,
    now: UtcSeconds,
) -> Option<PageView<'a>> {
    let locale = locale.unwrap_or(&Locale::FALLBACK);
    let passed = (now.0.saturating_sub(page.first_hour.0) / HOUR_S).max(0);
    if passed >= page.degrees.len() as i64 {
        return None;
    }
    let today = tz.date_at(now);
    // The page's days start on the day of its first hour, which was in progress when it was
    // made.
    let shift = today.days_since(tz.date_at(page.first_hour));
    let days = std::array::from_fn(|column| {
        let date = today.saturating_add(column as i64);
        let day = usize::try_from(shift + column as i64).ok();
        let day = day.and_then(|i| page.days.get(i));
        DayView {
            weekday: locale.weekdays[date.weekday()],
            day_of_month: date.day_of_month(),
            day: day.and_then(|d| d.day),
            night: day.and_then(|d| d.night),
        }
    });
    // The hours are whole local hours, so a local midnight is one of them.
    let next_hour = page.first_hour + (passed + 1) * HOUR_S;
    let reading = forecast.and_then(|f| weather::changes_at(f, tz, now));
    Some(PageView {
        now_icon: page.condition(passed as usize),
        now_degrees: forecast
            .and_then(|f| weather::current(f, now))
            .map(|value| Degrees::new(locale, value)),
        days,
        changes_at: reading.map_or(next_hour, |at| at.min(next_hour)),
        locale,
    })
}

impl<'a> PageView<'a> {
    /// The house's digits; none for ASCII.
    pub fn digits(&self) -> Option<&'a [&'a str; 10]> {
        self.locale.digits.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use protocol::Date;
    use protocol::weather::Condition::{Rainy, Snowy, Sunny};
    use protocol::weather::page::{PageDay, Scale};

    use super::*;

    /// Thursday 24 December 2026.
    const TODAY: Date = Date(20_811);
    const UTC: TimeZone = TimeZone {
        offset_s: 0,
        next: None,
    };

    fn at(hour: i64, minute: i64) -> UtcSeconds {
        UtcSeconds(i64::from(TODAY.0) * 86_400 + hour * 3600 + minute * 60)
    }

    #[test]
    fn a_held_page_follows_the_clock_until_its_hours_are_over() {
        let day = |day| PageDay {
            day: Some(day),
            night: None,
            chance: None,
            total: "",
            flags: [""; 2],
        };
        // Forty hours from 09:00: two of rain, then sun.
        let mut conditions = [Sunny as u8; 40];
        conditions[..2].fill(Rainy as u8);
        let page = Page {
            first_hour: at(9, 0),
            degrees: [50; 40][..].into(),
            conditions: conditions[..].into(),
            days: [day(Rainy), day(Snowy), day(Sunny), day(Sunny), day(Sunny)],
            first_step: at(9, 0),
            steps: [][..].into(),
            scale: Scale {
                caption: "",
                low: "",
                high: "",
            },
            freezing: 32,
            figures: [][..].into(),
            alerts: [][..].into(),
        };
        let look = |now| {
            view(&page, None, None, &UTC, now).map(|v| {
                let first = &v.days[0];
                let last = v.days[4].day;
                (
                    v.now_icon,
                    first.weekday,
                    first.day_of_month,
                    first.day,
                    last,
                    v.changes_at,
                )
            })
        };
        assert_eq!(
            look(at(9, 41)),
            Some((Some(Rainy), "Thu", 24, Some(Rainy), Some(Sunny), at(10, 0)))
        );
        // The next day: its column is the first, and the fifth has no day of the page's.
        assert_eq!(
            look(at(35, 0)),
            Some((Some(Sunny), "Fri", 25, Some(Snowy), None, at(36, 0)))
        );
        assert!(look(at(49, 0)).is_none());
    }
}
