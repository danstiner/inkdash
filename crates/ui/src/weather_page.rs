//! What the weather page says and where its plots' parts are: a page the add-on sent, by the
//! clock. No drawing.

use localepack::Strings;
use protocol::weather::page::{
    ALERTS_MAX, FIGURES_MAX, FLAGS_MAX, Figure, HEIGHT_FULL, HEIGHT_OVER, HOURS_MAX, PAGE_DAYS,
    Page, STEPS_MAX, Scale,
};
use protocol::weather::{Condition, Forecast};
use protocol::{List, Locale, TemperatureScale, TimeZone, UtcSeconds};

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
pub(crate) const SCALE_TOP: u16 = 634;
pub(crate) const SCALE_PX: u16 = 330;
/// Where the bars stand, and how tall a full one is.
pub const BASE_Y: u16 = 1292;
pub const BAR_PX: u16 = 160;
/// The bars' rules, the higher first: at four fifths and two fifths of a full bar.
pub const BAR_RULES: [u16; 2] = [BASE_Y - BAR_PX * 4 / 5, BASE_Y - BAR_PX * 2 / 5];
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
    /// The figures beside it, as the add-on wrote them.
    pub figures: List<'a, Figure<'a>, FIGURES_MAX>,
    pub days: [DayView<'a>; DAYS],
    pub plots: Plots,
    pub scale: Scale<'a>,
    /// When the page next changes by itself.
    /// The alerts that are not over, the most severe first.
    pub alerts: [Option<AlertView<'a>>; ALERTS_MAX],
    /// The first alert's hours over the temperature plot, from its left to its right.
    pub bracket: Option<(u16, u16)>,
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

/// A day column's words and icons. What the page lacks is none.
pub struct DayView<'a> {
    pub weekday: &'a str,
    pub day_of_month: u8,
    pub day: Option<Condition>,
    pub night: Option<Condition>,
    pub chance: Option<u8>,
    pub total: &'a str,
    /// What the day is flagged for, such as its air; empty for none.
    pub flags: [&'a str; FLAGS_MAX],
}

/// What is drawn in the two plots, in the screen's px.
#[derive(Clone, PartialEq)]
pub struct Plots {
    /// The first `hours` are drawn: each hour's x and degrees.
    pub degrees: [(u16, i16); HOURS_MAX],
    pub hours: usize,
    /// The temperature scale's ends: the lowest and the highest drawn, rounded out to `every`.
    pub low: i16,
    pub high: i16,
    /// The degrees between two of the scale's rules.
    pub every: u8,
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
    /// The wire's, 0 to 9.
    pub shade: u8,
    pub snow: bool,
    /// It would go over the plot's top: drawn cut off.
    pub over: bool,
}

/// A line across the temperature plot, centred on `y`.
#[derive(Clone, Copy)]
pub struct Rule {
    pub degrees: i16,
    pub y: u16,
    pub freezing: bool,
}

/// `page` at `now`, with the reading of the weather widget's `forecast`. None once the clock has
/// passed every hour the page holds.
pub fn view<'a>(
    page: &Page<'a>,
    forecast: Option<&Forecast>,
    locale: Option<&'a Locale<'a>>,
    pack: Option<Strings<'a>>,
    tz: &TimeZone,
    now: UtcSeconds,
) -> Option<PageView<'a>> {
    let locale = locale.unwrap_or(&Locale::FALLBACK);
    let passed = (now.0.saturating_sub(page.first_hour.0) / HOUR_S).max(0);
    if passed >= page.degrees.len() as i64 {
        return None;
    }
    let today = tz.date_at(now);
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
    // A Celsius degree is nearly two of Fahrenheit's: its rules are twice as close.
    let every: i16 = match locale.temperature_scale {
        TemperatureScale::Celsius => 5,
        TemperatureScale::Fahrenheit => 10,
    };
    let low = lowest.div_euclid(every).saturating_mul(every);
    let high = highest.saturating_add(every - 1).div_euclid(every) * every;
    let high = high.max(low.saturating_add(every));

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
        let full = u16::from(HEIGHT_FULL);
        steps[step_count] = StepPx {
            x: left + inset,
            width: right - left - inset,
            height: (u16::from(step.height).min(full) * BAR_PX + full / 2) / full,
            shade: step.shade,
            snow: step.snow,
            over: step.height == HEIGHT_OVER,
        };
        step_count += 1;
    }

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
            chance: day.and_then(|d| d.chance),
            total: day.map_or("", |d| d.total),
            flags: day.map_or([""; FLAGS_MAX], |d| d.flags),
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
        let right = x_at(alert.ends + -1).map_or(RIGHT, |last| last + HOUR_PX);
        // One that starts after it ends has none.
        (left < right).then_some((left, right))
    });

    // The hours are whole local hours, so a local midnight is one of them.
    let next_hour = in_progress + HOUR_S;
    let reading = forecast.and_then(|f| weather::changes_at(f, tz, now));
    let changes_at = reading.map_or(next_hour, |at| at.min(next_hour));
    let over = held().map(|alert| alert.ends).min();
    Some(PageView {
        now_icon: page.condition(passed as usize),
        now_degrees: forecast
            .and_then(|f| weather::current(f, now))
            .map(|value| Degrees::new(locale, value)),
        figures: page.figures,
        days,
        plots: Plots {
            dots: dots(drawn),
            degrees,
            hours,
            low,
            high,
            every: every as u8,
            freezing: Some(locale.temperature_scale.freezing())
                .filter(|f| (low..=high).contains(f)),
            steps,
            step_count,
        },
        scale: page.scale,
        alerts,
        bracket,
        changes_at: over.map_or(changes_at, |at| at.min(changes_at)),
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

    pub fn locale(&self) -> &'a Locale<'a> {
        self.locale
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

    /// A rule at every step of the scale, and one at freezing, which takes the place of a rule
    /// whose label it would touch.
    pub fn rules(&self) -> impl Iterator<Item = Rule> + '_ {
        let rule = |degrees, freezing| Rule {
            degrees,
            y: self.y(degrees),
            freezing,
        };
        let freezing = self.freezing.map(|f| rule(f, true));
        (self.low..=self.high)
            .step_by(self.every.into())
            .map(move |step| rule(step, false))
            .filter(move |step| freezing.is_none_or(|f| f.y.abs_diff(step.y) >= LABEL_PX))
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
    use protocol::weather::Condition::{Rainy, Snowy, Sunny};
    use protocol::weather::page::{Alert, PageDay, Step};
    use protocol::{Date, TimeZoneChange};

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

    /// A page of `degrees` and `steps`, both from `first`, of rain. Its days are rain, snow,
    /// then sun.
    fn page<'a>(
        first: UtcSeconds,
        degrees: &'a [i16],
        conditions: &'a [u8],
        steps: &'a [Step],
    ) -> Page<'a> {
        let day = |day| PageDay {
            hours: None,
            day: Some(day),
            night: None,
            chance: None,
            total: "",
            flags: [""; 2],
        };
        Page {
            date: Date(0),
            now: None,
            first_hour: first,
            degrees: degrees.into(),
            conditions: conditions.into(),
            days: [day(Rainy), day(Snowy), day(Sunny), day(Sunny), day(Sunny)],
            first_step: first,
            steps: steps.into(),
            scale: Scale {
                caption: "",
                low: "",
                high: "",
            },
            figures: [][..].into(),
            alerts: [][..].into(),
        }
    }

    /// The plots at `now` of a Fahrenheit page from `first`.
    fn plots_at(
        first: UtcSeconds,
        degrees: &[i16],
        steps: &[Step],
        zone: &TimeZone,
        now: UtcSeconds,
    ) -> Option<Plots> {
        let conditions = vec![Rainy as u8; degrees.len()];
        let page = page(first, degrees, &conditions, steps);
        view(&page, None, None, None, zone, now).map(|page| page.plots)
    }

    /// The plots of `degrees` and `steps`, both from the start of today.
    pub(crate) fn plots(degrees: &[i16], steps: &[Step]) -> Plots {
        let start = at(TODAY, 0, 0);
        plots_at(start, degrees, steps, &UTC, start).unwrap()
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
            alert("Storm", at(TODAY, 6, 0), at(TODAY, 11, 30)),
            alert("Wind", at(TODAY, 40, 0), at(TODAY, 300, 0)),
        ];
        let conditions = [Sunny as u8; 48];
        let mut page = page(at(TODAY, 9, 0), &[40; 48], &conditions, &[]);
        page.alerts = alerts[..].into();
        let look = |now| view(&page, None, None, None, &UTC, now).unwrap();
        fn names<'a>(page: &PageView<'a>) -> [&'a str; ALERTS_MAX] {
            page.alerts.map(|a| a.map_or("", |a| a.name))
        }

        // From the hour in progress to the end of the hour it ends in.
        let storm = look(at(TODAY, 10, 40));
        assert_eq!(names(&storm), ["Storm", "Wind", ""]);
        assert_eq!(storm.alerts[0].unwrap().ends, (11 * 60 + 30, 3));
        let bracket = (LEFT + 10 * HOUR_PX, LEFT + 12 * HOUR_PX);
        assert_eq!(storm.bracket, Some(bracket));
        assert_eq!(storm.changes_at, at(TODAY, 11, 0));
        assert_eq!(look(at(TODAY, 11, 10)).changes_at, at(TODAY, 11, 30));
        // The next one ends past the page's days.
        let wind = look(at(TODAY, 11, 30));
        assert_eq!(names(&wind), ["Wind", "", ""]);
        assert_eq!(wind.bracket, Some((LEFT + 40 * HOUR_PX, RIGHT)));

        let backwards = [alert("Backwards", at(TODAY, 30, 0), at(TODAY, 12, 0))];
        page.alerts = backwards[..].into();
        assert_eq!(
            view(&page, None, None, None, &UTC, at(TODAY, 10, 0))
                .unwrap()
                .bracket,
            None
        );
    }

    #[test]
    fn a_held_page_follows_the_clock_until_its_hours_are_over() {
        // Forty hours from 09:00: two of rain, then sun.
        let mut conditions = [Sunny as u8; 40];
        conditions[..2].fill(Rainy as u8);
        let page = page(at(TODAY, 9, 0), &[50; 40], &conditions, &[]);
        let look = |now| {
            view(&page, None, None, None, &UTC, now).map(|v| {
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
            look(at(TODAY, 9, 41)),
            Some((
                Some(Rainy),
                "Thu",
                24,
                Some(Rainy),
                Some(Sunny),
                at(TODAY, 10, 0)
            ))
        );
        // The next day: its column is the first, and the fifth has no day of the page's.
        assert_eq!(
            look(at(TODAY, 35, 0)),
            Some((Some(Sunny), "Fri", 25, Some(Snowy), None, at(TODAY, 36, 0)))
        );
        assert!(look(at(TODAY, 49, 0)).is_none());
    }

    #[test]
    fn hours_the_clock_has_passed_are_not_drawn() {
        let hour = Step {
            hours: 1,
            height: HEIGHT_FULL,
            shade: 4,
            snow: false,
        };
        let six = Step {
            hours: 6,
            height: HEIGHT_OVER,
            ..hour
        };
        let half = Step {
            height: 127,
            ..hour
        };
        let first = at(TODAY, 9, 0);
        let now = at(TODAY, 13, 20);
        let plots = plots_at(first, &[40; 10], &[hour, six, half], &UTC, now).unwrap();
        assert_eq!(plots.degrees[0], (112 + 13 * 14, 40));
        assert_eq!(plots.hours, 6);
        // The six hours from 10:00 are drawn from 13:00 to their end, cut off at the plot's
        // height.
        let steps = &plots.steps[..plots.step_count];
        let places: Vec<_> = steps
            .iter()
            .map(|s| (s.x, s.width, s.height, s.over))
            .collect();
        assert_eq!(
            places,
            [
                (112 + 13 * 14 + 2, 3 * 14 - 4, BAR_PX, true),
                (112 + 16 * 14, 14, BAR_PX / 2, false)
            ]
        );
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
        let first = at(TODAY, 9, 0);
        let plots = plots_at(first, &degrees, &[], &UTC, first).unwrap();
        let dots: Vec<_> = plots
            .dots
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
            height: HEIGHT_FULL,
            shade: 4,
            snow: false,
        };
        let plots = plots_at(midnight, &[40; 26], &[six; 2], &zone, midnight).unwrap();
        let x = |hour: usize| plots.degrees[hour].0;
        assert_eq!([x(0), x(1), x(2), x(3)], [112, 126, 126, 140]);
        assert_eq!([x(24), x(25)], [112 + 23 * 14, 448]);
        // The first six hours end at 05:00 by the clock, where the next six start.
        let steps = [plots.steps[0], plots.steps[1]].map(|s| (s.x, s.width));
        assert_eq!(steps, [(114, 5 * 14 - 4), (112 + 5 * 14 + 2, 6 * 14 - 4)]);
    }

    #[test]
    fn the_scale_is_rounded_out_and_freezing_shows_only_in_range() {
        use TemperatureScale::{Celsius, Fahrenheit};
        let scale = |low, high, temperature_scale| {
            let now = at(TODAY, 0, 0);
            let degrees = [low, high];
            let page = page(now, &degrees, &[Rainy as u8; 2], &[]);
            let locale = Locale {
                temperature_scale,
                ..Locale::FALLBACK
            };
            let plots = view(&page, None, Some(&locale), None, &UTC, now);
            let plots = plots.unwrap().plots;
            let rules: Vec<_> = plots.rules().map(|r| r.degrees).collect();
            (plots.low, plots.high, plots.freezing, rules)
        };
        // Fahrenheit: a rule at every ten. Freezing is two degrees from 30, far enough for
        // both labels.
        assert_eq!(
            scale(34, 49, Fahrenheit),
            (30, 50, Some(32), vec![30, 40, 50, 32])
        );
        assert_eq!(scale(41, 58, Fahrenheit), (40, 60, None, vec![40, 50, 60]));
        // Every hour the same, on a ten.
        assert_eq!(scale(50, 50, Fahrenheit), (50, 60, None, vec![50, 60]));
        // Celsius: at every five, and freezing is one of them.
        assert_eq!(scale(-3, 6, Celsius), (-5, 10, Some(0), vec![-5, 5, 10, 0]));
    }
}
