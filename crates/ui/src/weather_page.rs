//! What the weather page says and where its plots' parts are: a forecast's page by the clock.
//! No drawing.

use localepack::Strings;
use protocol::weather::page::{
    ALERTS_MAX, FLAGS_MAX, HOURS_MAX, PAGE_DAYS, PageDay, Readings, STEPS_MAX, Scale,
};
use protocol::weather::{Condition, Forecast};
use protocol::{Locale, TimeZone, UtcSeconds};

use crate::strings::{Key, text};
use crate::weather::{self, Degrees};

pub const HOUR_PX: u16 = 14;
pub const DAY_PX: u16 = 24 * HOUR_PX;
/// The day columns: today and the next four.
pub const DAYS: usize = PAGE_DAYS;

/// The plots' sides: the day columns' too.
pub const LEFT: u16 = 112;
pub const RIGHT: u16 = LEFT + DAYS as u16 * DAY_PX;
/// The row of the temperature scale's highest degree, and how far below it the lowest is. The
/// dots' numbers have the room over and under them.
const SCALE_TOP: u16 = 764;
const SCALE_PX: u16 = 240;
/// Where the bars stand, and how tall a full one is.
pub const BASE_Y: u16 = 1292;
pub const BAR_PX: u16 = 120;
/// The bars' rules, the higher first: at four fifths and two fifths of a full bar.
pub const BAR_RULES: [u16; 2] = [BASE_Y - 96, BASE_Y - 48];
/// How far apart two rules must be for both to have a label.
const LABEL_PX: u16 = 30;

/// A column with fewer hours than this has no dots.
const DOT_HOURS: usize = 6;
const HOUR_S: i64 = 3600;

/// The page at one moment.
pub struct PageView<'a> {
    /// The condition of the hour in progress.
    pub now_icon: Option<Condition>,
    /// The current reading, by the widget's rule.
    pub now_degrees: Option<Degrees<'a>>,
    pub readings: Readings<'a>,
    pub days: [DayView<'a>; DAYS],
    pub plots: Plots,
    pub scale: Scale<'a>,
    /// The alerts that are not over, the most severe first.
    pub alerts: [Option<AlertView<'a>>; ALERTS_MAX],
    /// The first alert's hours over the temperature plot, from its left to its right.
    pub bracket: Option<(u16, u16)>,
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

/// A day column's words and icons. What the forecast lacks is none or empty.
pub struct DayView<'a> {
    pub weekday: &'a str,
    pub day_of_month: u8,
    pub day: Option<Condition>,
    pub night: Option<Condition>,
    pub chance: Option<u8>,
    pub total: &'a str,
    pub flags: [&'a str; FLAGS_MAX],
}

/// What is drawn in the two plots, in the screen's px.
#[derive(Clone, PartialEq)]
pub struct Plots {
    /// The first `hours` are drawn: each hour's x and degrees.
    pub degrees: [(u16, i16); HOURS_MAX],
    pub hours: usize,
    /// The temperature scale's ends: the lowest and the highest drawn, rounded out to tens.
    pub low: i16,
    pub high: i16,
    /// Where water freezes, when the scale has it.
    pub freezing: Option<i16>,
    pub dots: [Option<Dot>; 2 * DAYS],
    /// The first `step_count` are drawn.
    pub steps: [StepPx; STEPS_MAX],
    pub step_count: usize,
}

/// A column's highest or lowest hour.
#[derive(Clone, Copy, PartialEq)]
pub struct Dot {
    pub x: u16,
    pub degrees: i16,
    pub high: bool,
}

/// A bar, standing on [`BASE_Y`].
#[derive(Clone, Copy, Default, PartialEq)]
pub struct StepPx {
    pub x: u16,
    pub width: u16,
    pub height: u16,
    /// Its panel level.
    pub level: u8,
    pub snow: bool,
}

/// A line across the temperature plot, centred on `y`.
#[derive(Clone, Copy)]
pub struct Rule {
    pub degrees: i16,
    pub y: u16,
    pub freezing: bool,
}

/// The page at `now`, or none when there is nothing to show: the forecast has no page or is
/// stale, or the clock has passed every hour it holds.
pub fn view<'a>(
    forecast: &Forecast<'a>,
    locale: Option<&'a Locale<'a>>,
    pack: Option<Strings<'a>>,
    tz: &TimeZone,
    now: UtcSeconds,
) -> Option<PageView<'a>> {
    // None when the forecast is stale.
    let widget_changes = weather::changes_at(forecast, tz, now)?;
    let page = forecast.page?.read()?;
    let locale = locale.unwrap_or(&Locale::FALLBACK);
    let today = tz.date_at(now);
    let passed = (now.0.saturating_sub(page.first_hour.0) / HOUR_S).max(0);
    let in_progress = page.first_hour + passed * HOUR_S;
    // An hour is placed by its local date and hour, so a day of 23 or 25 hours keeps its column.
    let x_at = |at: UtcSeconds| {
        let column = u16::try_from(tz.date_at(at).days_since(today)).ok()?;
        let hour = tz.minute_of_day_at(at) / 60;
        (usize::from(column) < DAYS).then(|| LEFT + column * DAY_PX + hour * HOUR_PX)
    };

    let mut degrees = [(0, 0); HOURS_MAX];
    let mut hours = 0;
    for (i, value) in page.degrees.iter().enumerate().skip(passed as usize) {
        if let Some(x) = x_at(page.first_hour + i as i64 * HOUR_S) {
            degrees[hours] = (x, value);
            hours += 1;
        }
    }
    let drawn = &degrees[..hours];
    let lowest = drawn.iter().map(|h| h.1).min()?;
    let highest = drawn.iter().map(|h| h.1).max()?;
    let low = lowest.div_euclid(10).saturating_mul(10);
    let high = (highest.saturating_add(9).div_euclid(10) * 10).max(low.saturating_add(10));

    let mut steps = [StepPx::default(); STEPS_MAX];
    let mut step_count = 0;
    let mut start = page.first_step;
    for step in page.steps.iter() {
        let end = start + i64::from(step.hours) * HOUR_S;
        let from = start.max(in_progress);
        start = end;
        if from >= end {
            continue;
        }
        let Some(left) = x_at(from) else { continue };
        // Hourly bars touch; longer ones are 4 px apart.
        let inset = if step.hours > 1 { 2 } else { 0 };
        // Its last hour is placed as its first is, for the clocks may change between them.
        let right = x_at(end + -HOUR_S).map_or(RIGHT, |last| last.max(left) + HOUR_PX - inset);
        steps[step_count] = StepPx {
            x: left + inset,
            width: right - left - inset,
            height: (u16::from(step.height) * BAR_PX + 127) / 255,
            level: step.level,
            snow: step.snow,
        };
        step_count += 1;
    }

    // The page's days start on the forecast's date.
    let shift = today.days_since(forecast.date);
    let days = std::array::from_fn(|column| {
        let date = today.saturating_add(column as i64);
        let day = usize::try_from(shift + column as i64).ok();
        let day = day.and_then(|i| page.days.get(i)).copied();
        let day = day.unwrap_or(PageDay {
            day: None,
            night: None,
            chance: None,
            total: "",
            flags: [""; FLAGS_MAX],
        });
        DayView {
            weekday: locale.weekdays[date.weekday()],
            day_of_month: date.day_of_month(),
            day: day.day,
            night: day.night,
            chance: day.chance,
            total: day.total,
            flags: day.flags,
        }
    });

    let when = |at: UtcSeconds| (tz.minute_of_day_at(at), tz.date_at(at).weekday());
    let held = || page.alerts.iter().filter(|alert| alert.ends > now);
    let mut alerts = [None; ALERTS_MAX];
    for (view, alert) in alerts.iter_mut().zip(held()) {
        *view = Some(AlertView {
            name: alert.name,
            starts: when(alert.starts),
            ends: when(alert.ends),
            until: text(pack, Key::PackCalendarUntil),
            text: alert.text,
        });
    }
    let bracket = held().next().and_then(|alert| {
        let left = x_at(alert.starts.max(in_progress))?;
        Some((
            left,
            x_at(alert.ends + -1).map_or(RIGHT, |last| last + HOUR_PX),
        ))
    });
    let next_over = held().map(|alert| alert.ends).min();

    Some(PageView {
        now_icon: page.condition(passed as usize),
        now_degrees: weather::current(forecast, now).map(|value| Degrees::new(locale, value)),
        readings: page.readings,
        days,
        plots: Plots {
            dots: dots(drawn),
            degrees,
            hours,
            low,
            high,
            freezing: Some(page.freezing).filter(|f| (low..=high).contains(f)),
            steps,
            step_count,
        },
        scale: page.scale,
        alerts,
        bracket,
        changes_at: widget_changes
            .min(in_progress + HOUR_S)
            .min(next_over.unwrap_or(widget_changes)),
        locale,
    })
}

/// Each column's highest and lowest hour.
fn dots(hours: &[(u16, i16)]) -> [Option<Dot>; 2 * DAYS] {
    let column = |hour: &(u16, i16)| (hour.0 - LEFT) / DAY_PX;
    let mut dots = [None; 2 * DAYS];
    let days = hours.chunk_by(|a, b| column(a) == column(b));
    for (day, pair) in days
        .filter(|day| day.len() >= DOT_HOURS)
        .zip(dots.as_chunks_mut::<2>().0)
    {
        // Whole degrees make a peak several hours wide: the dot is at the middle of the first.
        let dot = |degrees: i16, high| {
            let first = day.iter().position(|h| h.1 == degrees)?;
            let run = day[first..].iter().take_while(|h| h.1 == degrees).count();
            let x = day[first + (run - 1) / 2].0;
            Some(Dot { x, degrees, high })
        };
        let highest = day.iter().map(|h| h.1).max();
        let lowest = day.iter().map(|h| h.1).min();
        pair[0] = highest.and_then(|d| dot(d, true));
        pair[1] = lowest
            .filter(|d| Some(*d) != highest)
            .and_then(|d| dot(d, false));
    }
    dots
}

impl<'a> PageView<'a> {
    pub fn degrees(&self, value: i16) -> Degrees<'a> {
        Degrees::new(self.locale, value)
    }

    pub fn locale(&self) -> Option<&'a Locale<'a>> {
        Some(self.locale)
    }

    /// The house's digits; none for ASCII.
    pub fn digits(&self) -> Option<&'a [&'a str; 10]> {
        self.locale.digits.as_ref()
    }
}

impl Plots {
    /// The row a temperature is at.
    pub fn y(&self, degrees: i16) -> u16 {
        let span = i32::from(self.high) - i32::from(self.low);
        let below = i32::from(self.high) - i32::from(degrees);
        SCALE_TOP + ((below * i32::from(SCALE_PX) + span / 2) / span) as u16
    }

    /// A rule at every ten of the scale, and one at freezing, which takes the place of a ten
    /// whose label it would touch.
    pub fn rules(&self) -> impl Iterator<Item = Rule> + '_ {
        let rule = |degrees, freezing| Rule {
            degrees,
            y: self.y(degrees),
            freezing,
        };
        let freezing = self.freezing.map(|f| rule(f, true));
        (self.low..=self.high)
            .step_by(10)
            .map(move |ten| rule(ten, false))
            .filter(move |ten| freezing.is_none_or(|f| f.y.abs_diff(ten.y) >= LABEL_PX))
            .chain(freezing)
    }

    /// The top middle of the first bar of each run of snow.
    pub fn snowfalls(&self) -> impl Iterator<Item = (u16, u16)> + '_ {
        let steps = &self.steps[..self.step_count];
        steps.iter().enumerate().filter_map(|(i, step)| {
            let starts = step.snow && (i == 0 || !steps[i - 1].snow);
            starts.then_some((step.x + step.width / 2, BASE_Y - step.height))
        })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use protocol::weather::page::{Alert, Packed, Page, PageDay, Scale, Step};
    use protocol::weather::{DAYS_MAX, Day};
    use protocol::{Date, TimeZoneChange};

    use super::*;

    const DAY_S: i64 = 86_400;
    /// Thursday 24 December 2026.
    const TODAY: Date = Date(20_811);
    const UTC: TimeZone = TimeZone {
        offset_s: 0,
        next: None,
    };

    fn at(date: Date, hour: i64, minute: i64) -> UtcSeconds {
        UtcSeconds(i64::from(date.0) * DAY_S + hour * 3600 + minute * 60)
    }

    /// What `with` makes of the view at `now` of `degrees` and `steps`, both from `first`.
    fn viewed<R>(
        first: UtcSeconds,
        degrees: &[i16],
        steps: &[Step],
        zone: &TimeZone,
        now: UtcSeconds,
        with: impl FnOnce(Option<PageView<'_>>) -> R,
    ) -> R {
        warned(first, degrees, steps, &[], zone, now, with)
    }

    /// As `viewed`, with `alerts`.
    fn warned<R>(
        first: UtcSeconds,
        degrees: &[i16],
        steps: &[Step],
        alerts: &[Alert<'_>],
        zone: &TimeZone,
        now: UtcSeconds,
        with: impl FnOnce(Option<PageView<'_>>) -> R,
    ) -> R {
        let page = Page {
            first_hour: first,
            degrees: degrees.into(),
            conditions: &vec![Condition::Rainy as u8; degrees.len()],
            // Each day's chance is its number.
            days: std::array::from_fn(|i| PageDay {
                day: None,
                night: None,
                chance: Some(i as u8),
                total: "",
                flags: [""; 2],
            }),
            first_step: first,
            steps: steps.into(),
            scale: Scale {
                caption: "",
                low: "",
                high: "",
            },
            freezing: 32,
            readings: [][..].into(),
            alerts: alerts.into(),
        };
        let mut bytes = Vec::new();
        let forecast = Forecast {
            date: zone.date_at(first),
            days: [Day::EMPTY; DAYS_MAX],
            current: None,
            page: Packed::write(&page, &mut bytes),
        };
        with(view(&forecast, None, None, zone, now))
    }

    /// The plots of `degrees` and `steps`, both from the start of today.
    pub(crate) fn plots(degrees: &[i16], steps: &[Step]) -> Plots {
        let start = at(TODAY, 0, 0);
        viewed(start, degrees, steps, &UTC, start, |page| {
            page.unwrap().plots
        })
    }

    #[test]
    fn an_alert_goes_when_it_is_over_and_the_first_has_the_bracket() {
        let first = at(TODAY, 9, 0);
        let alert = |name, starts, ends| Alert {
            name,
            starts,
            ends,
            text: "",
        };
        let storm = alert("Storm", at(TODAY, 6, 0), at(TODAY, 11, 30));
        let wind = alert("Wind", at(TODAY, 40, 0), at(TODAY, 300, 0));
        let look = |now, with: fn(PageView<'_>)| {
            let with = |page: Option<PageView<'_>>| with(page.unwrap());
            warned(first, &[40; 48], &[], &[storm, wind], &UTC, now, with);
        };
        // From the hour in progress to the end of the hour it ends in.
        look(at(TODAY, 10, 40), |page| {
            assert_eq!(
                page.alerts.map(|a| a.map_or("", |a| a.name)),
                ["Storm", "Wind", ""]
            );
            assert_eq!(page.alerts[0].unwrap().ends, (11 * 60 + 30, 3));
            assert_eq!(
                page.bracket,
                Some((LEFT + 10 * HOUR_PX, LEFT + 12 * HOUR_PX))
            );
            assert_eq!(page.changes_at, at(TODAY, 11, 0));
        });
        look(at(TODAY, 11, 10), |page| {
            assert_eq!(page.changes_at, at(TODAY, 11, 30));
        });
        // The next one ends past the page's days.
        look(at(TODAY, 11, 30), |page| {
            assert_eq!(
                page.alerts.map(|a| a.map_or("", |a| a.name)),
                ["Wind", "", ""]
            );
            assert_eq!(page.bracket, Some((LEFT + 40 * HOUR_PX, RIGHT)));
        });
    }

    #[test]
    fn hours_the_clock_has_passed_are_dropped() {
        let first = at(TODAY, 9, 0);
        let hour = Step {
            hours: 1,
            height: 255,
            level: 6,
            snow: false,
        };
        let six = Step { hours: 6, ..hour };
        let look = |now, with: fn(Option<PageView<'_>>)| {
            viewed(first, &[40; 10], &[hour, six, hour], &UTC, now, with);
        };
        look(at(TODAY, 13, 20), |page| {
            let page = page.unwrap();
            assert_eq!(page.plots.degrees[0], (112 + 13 * 14, 40));
            assert_eq!(page.plots.hours, 6);
            assert_eq!(page.changes_at, at(TODAY, 14, 0));
            // The six hours from 10:00 are drawn from 13:00 to their end.
            let steps = &page.plots.steps[..page.plots.step_count];
            let places: Vec<_> = steps.iter().map(|s| (s.x, s.width, s.height)).collect();
            assert_eq!(
                places,
                [
                    (112 + 13 * 14 + 2, 3 * 14 - 4, 120),
                    (112 + 16 * 14, 14, 120)
                ]
            );
        });
        look(at(TODAY, 18, 59), |page| assert!(page.is_some()));
        look(at(TODAY, 19, 0), |page| assert!(page.is_none()));
    }

    #[test]
    fn dots_are_each_columns_highest_and_lowest_hour() {
        // Today from 09:00, highest from 15:00 to 17:00 and lowest at 23:00; all of tomorrow,
        // lowest at 05:00 and 06:00; five hours of the day after.
        let mut degrees = vec![47, 47, 48, 48, 48, 48, 49, 49, 49, 48, 48, 48, 47, 47, 46];
        degrees.extend([
            44, 42, 41, 40, 40, 39, 39, 40, 41, 42, 43, 45, 46, 48, 50, 49,
        ]);
        degrees.extend([48; 8]);
        degrees.extend([47, 46, 45, 44, 43]);
        viewed(
            at(TODAY, 9, 0),
            &degrees,
            &[],
            &UTC,
            at(TODAY, 9, 0),
            |page| {
                let dots = page.unwrap().plots.dots;
                let dots: Vec<_> = dots
                    .iter()
                    .flatten()
                    .map(|d| (d.x, d.degrees, d.high))
                    .collect();
                assert_eq!(
                    dots,
                    [
                        (112 + 16 * 14, 49, true),
                        (112 + 23 * 14, 46, false),
                        (448 + 14 * 14, 50, true),
                        (448 + 5 * 14, 39, false),
                    ]
                );
            },
        );
    }

    #[test]
    fn a_day_of_twenty_five_hours_keeps_its_column() {
        // New York on 2026-11-01: 02:00 EDT is 01:00 EST again, at 06:00Z.
        let day = Date(20_758);
        let zone = TimeZone {
            offset_s: -4 * 3600,
            next: Some(TimeZoneChange {
                at: at(day, 6, 0),
                offset_s: -5 * 3600,
            }),
        };
        let midnight = at(day, 4, 0);
        let six = Step {
            hours: 6,
            height: 255,
            level: 6,
            snow: false,
        };
        viewed(midnight, &[40; 26], &[six; 2], &zone, midnight, |page| {
            let plots = page.unwrap().plots;
            let x = |hour: usize| plots.degrees[hour].0;
            assert_eq!([x(0), x(1), x(2), x(3)], [112, 126, 126, 140]);
            assert_eq!([x(24), x(25)], [112 + 23 * 14, 448]);
            // The first six hours end at 05:00 by the clock, where the next six start.
            let steps = [plots.steps[0], plots.steps[1]].map(|s| (s.x, s.width));
            assert_eq!(steps, [(114, 5 * 14 - 4), (112 + 5 * 14 + 2, 6 * 14 - 4)]);
        });
    }

    #[test]
    fn after_midnight_the_days_move_one_column() {
        let first = at(TODAY, 0, 0);
        viewed(first, &[40; 30], &[], &UTC, at(TODAY, 24, 5), |page| {
            let page = page.unwrap();
            let days = page.days.map(|day| (day.day_of_month, day.chance));
            assert_eq!(
                days,
                [
                    (25, Some(1)),
                    (26, Some(2)),
                    (27, Some(3)),
                    (28, Some(4)),
                    (29, None)
                ]
            );
        });
    }

    #[test]
    fn the_scale_is_rounded_out_to_tens_and_freezing_shows_only_in_range() {
        let scale = |low, high| {
            let now = at(TODAY, 0, 0);
            viewed(now, &[low, high], &[], &UTC, now, |page| {
                let plots = page.unwrap().plots;
                let rules: Vec<_> = plots.rules().map(|r| r.degrees).collect();
                (plots.low, plots.high, plots.freezing, rules)
            })
        };
        // The rule at 30 gives way to freezing, whose label would be over its own.
        assert_eq!(scale(34, 49), (30, 50, Some(32), vec![40, 50, 32]));
        assert_eq!(scale(41, 58), (40, 60, None, vec![40, 50, 60]));
        assert_eq!(scale(-14, -3), (-20, 0, None, vec![-20, -10, 0]));
        // Every hour the same, on a ten.
        assert_eq!(scale(50, 50), (50, 60, None, vec![50, 60]));
    }
}
