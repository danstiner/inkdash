//! The weather page's texts and icons: what `screens/weather.slint` shows now, kept so that a look
//! that changes nothing sets nothing and allocates nothing. Where the fixed parts are is
//! `WeatherPagePlacement` of design/tokens.slint; what follows the data has its px from the view.

use std::fmt::Write as _;
use std::rc::Rc;

use protocol::weather::Condition;
use protocol::weather::page::{ALERTS_MAX, READINGS_MAX};
use protocol::write_time;
use slint::{ComponentHandle, ModelRc};

use crate::calendar_screen::Rows;
use crate::weather::write_digits;
use crate::weather_page::{BAR_RULES, DAYS, Dot, PageView, Rule};
use crate::weather_plots::Held;
use crate::weather_widget::{Icon, Text};
use crate::{
    App, WeatherPageAlert, WeatherPageDay, WeatherPageMark, WeatherPageReading, WeatherPageSnow,
    WeatherPageText, icons,
};

/// The most labels and snowflakes shown; more would be on top of each other.
const RULES_MAX: usize = 12;
const SNOW_MAX: usize = 16;

/// The most lines of an alert's text its pop-up shows: with one more its box, which is centred,
/// would be over the alert bar.
const ALERT_LINES_MAX: u32 = 14;

/// Parts the texts of a row that has several, which are kept as one.
const PART: char = '\n';

/// A chance under this is grey.
const LIKELY: u8 = 30;

/// From a dot's middle up to its number's box when it is over it, and down when it is under.
const OVER: u16 = 60;
const UNDER: u16 = 6;
/// From a number's box down to over its digits and to under them, clear of a line there.
const DIGITS_TOP: u16 = 9;
const DIGITS_END: u16 = 46;
/// From a rule up to its label's box.
const RISE: u16 = 24;

/// What the weather page shows now, for one app.
pub struct Shown {
    now_icon: Icon,
    now: Text,
    caption: Text,
    readings: Rows<(), WeatherPageReading>,
    days: Rows<DayLook, WeatherPageDay>,
    marks: Rows<MarkLook, WeatherPageMark>,
    snow: Rows<(u16, u16), WeatherPageSnow>,
    alerts: Rows<(), WeatherPageAlert>,
    bracket: Option<(u16, u16)>,
    /// What the painter draws.
    plots: Rc<Held>,
    /// Where a text is written before it is compared with the one kept.
    scratch: String,
    /// What was kept has not reached the app yet.
    dirty: bool,
    /// The models are in the app.
    installed: bool,
}

/// What a day column has besides its texts.
#[derive(Default, PartialEq)]
struct DayLook {
    day: Option<Condition>,
    night: Option<Condition>,
    likely: bool,
}

/// Where a number or a label is, and how it looks.
#[derive(Default, PartialEq)]
struct MarkLook {
    x: u16,
    y: u16,
    strong: bool,
    rule: bool,
}

impl Shown {
    /// The page's texts, made at their cap.
    pub fn new() -> Self {
        Shown {
            now_icon: Icon::default(),
            now: Text::new(),
            caption: Text::new(),
            readings: Rows::new(READINGS_MAX),
            days: Rows::new(DAYS),
            marks: Rows::new(2 * DAYS + RULES_MAX + BAR_RULES.len()),
            snow: Rows::new(SNOW_MAX),
            alerts: Rows::new(ALERTS_MAX),
            bracket: None,
            plots: Rc::default(),
            scratch: String::with_capacity(64),
            dirty: false,
            installed: false,
        }
    }

    /// Keeps what `page` shows. Returns whether anything changed. Nothing is allocated when the
    /// texts fit the room made at start, the first look included.
    pub fn update(&mut self, page: &PageView<'_>) -> bool {
        let scratch = &mut self.scratch;
        let mut changed = self.now_icon.keep(page.now_icon);
        changed |= self.now.keep_written(page.now_degrees, scratch);
        changed |= self.caption.keep(page.scale.caption);
        // Writing to a String cannot fail.
        changed |= self
            .readings
            .keep(page.readings.iter(), scratch, |text, reading| {
                let _ = write!(text, "{}{PART}{}", reading.label, reading.value);
            });
        changed |= self.days.keep(&page.days, scratch, |text, day| {
            let _ = write!(text, "{} ", day.weekday);
            let _ = write_digits(text, day.day_of_month.into(), page.digits());
            text.push(PART);
            if let Some(chance) = day.chance {
                let _ = write_digits(text, chance.into(), page.digits());
                text.push('%');
            }
            let _ = write!(text, "{PART}{}", day.total);
            for flag in day.flags {
                let _ = write!(text, "{PART}{flag}");
            }
            DayLook {
                day: day.day,
                night: day.night,
                likely: day.chance.is_some_and(|c| c >= LIKELY),
            }
        });
        let dots = page.plots.dots.iter().flatten().map(Mark::Number);
        let degrees = page.plots.rules().take(RULES_MAX).map(Mark::Degrees);
        let bars = [page.scale.high, page.scale.low];
        let bars = BAR_RULES.into_iter().zip(bars).map(Mark::Bar);
        let marks = dots.chain(degrees).chain(bars);
        changed |= self.marks.keep(marks, scratch, |text, mark| match mark {
            Mark::Number(&Dot { x, degrees, high }) => {
                let _ = write!(text, "{}", page.degrees(degrees));
                let y = page.plots.y(degrees);
                let y = if high { y - OVER } else { y + UNDER };
                // The freezing line is black and would cross the digits.
                let line = page.plots.freezing.map(|f| page.plots.y(f));
                let crossed = line.filter(|line| (y + DIGITS_TOP..y + DIGITS_END).contains(line));
                MarkLook {
                    x,
                    y: match crossed {
                        Some(line) if high => line - DIGITS_END,
                        Some(line) => line - DIGITS_TOP,
                        None => y,
                    },
                    strong: high,
                    rule: false,
                }
            }
            Mark::Degrees(rule) => {
                let _ = write!(text, "{}", page.degrees(rule.degrees));
                MarkLook {
                    x: 0,
                    y: rule.y - RISE,
                    strong: rule.freezing,
                    rule: true,
                }
            }
            Mark::Bar((y, label)) => {
                text.push_str(label);
                MarkLook {
                    x: 0,
                    y: y - RISE,
                    strong: false,
                    rule: true,
                }
            }
        });
        let snow = page.plots.snowfalls().take(SNOW_MAX);
        changed |= self.snow.keep(snow, scratch, |_, place| place);
        // Its text, which may have line breaks of its own, is the last part.
        let alerts = page.alerts.iter().flatten();
        changed |= self.alerts.keep(alerts, scratch, |text, alert| {
            let time = |text: &mut String, (minute, weekday)| {
                let _ = write_time(text, page.locale(), minute, Some(weekday));
            };
            let _ = write!(text, "{}{PART}", alert.name);
            time(text, alert.starts);
            let (before, after) = alert.until.split_once("{}").unwrap_or((alert.until, ""));
            text.push_str(before);
            time(text, alert.ends);
            let _ = write!(text, "{after}{PART}{}", alert.text);
        });
        changed |= self.bracket != page.bracket;
        self.bracket = page.bracket;
        if self.plots.plots.borrow().as_ref() != Some(&page.plots) {
            self.plots.plots.replace(Some(page.plots.clone()));
            self.plots.notify.reset();
            changed = true;
        }
        self.dirty |= changed;
        changed
    }

    /// Gives the app what `update` kept since the last time. It does nothing when nothing
    /// changed.
    pub fn apply(&mut self, app: &App) {
        let text = app.global::<WeatherPageText>();
        if !self.installed {
            text.set_readings(ModelRc::from(self.readings.model.clone()));
            text.set_days(ModelRc::from(self.days.model.clone()));
            text.set_marks(ModelRc::from(self.marks.model.clone()));
            text.set_snow(ModelRc::from(self.snow.model.clone()));
            text.set_alerts(ModelRc::from(self.alerts.model.clone()));
            text.set_plots(ModelRc::from(self.plots.clone()));
            self.installed = true;
        }
        if !self.dirty {
            return;
        }
        // Slint compares: a text set to what it is redraws nothing.
        text.set_now_icon(self.now_icon.name().into());
        text.set_now(self.now.text.as_str().into());
        text.set_caption(self.caption.text.as_str().into());
        self.readings.apply(|text, ()| {
            let mut parts = text.split(PART).map(Into::into);
            WeatherPageReading {
                label: parts.next().unwrap_or_default(),
                value: parts.next().unwrap_or_default(),
            }
        });
        let icon = |condition: Option<Condition>| condition.map_or("", icons::weather).into();
        self.days.apply(|text, look| {
            let mut parts = text.split(PART).map(Into::into);
            let mut part = || parts.next().unwrap_or_default();
            WeatherPageDay {
                name: part(),
                chance: part(),
                total: part(),
                flag_1: part(),
                flag_2: part(),
                day: icon(look.day),
                night: icon(look.night),
                likely: look.likely,
            }
        });
        self.marks.apply(|text, look| WeatherPageMark {
            text: text.into(),
            x: look.x.into(),
            y: look.y.into(),
            strong: look.strong,
            rule: look.rule,
        });
        self.snow.apply(|_, &(x, y)| WeatherPageSnow {
            x: x.into(),
            y: y.into(),
        });
        self.alerts.apply(|text, ()| {
            let mut parts = text.splitn(3, PART);
            let mut part = || parts.next().unwrap_or_default();
            let (name, times, text) = (part(), part(), part());
            WeatherPageAlert {
                name: name.into(),
                times: times.into(),
                lines: app.alert_lines(text).min(ALERT_LINES_MAX) as i32,
                text: text.into(),
            }
        });
        // Its alert is over: another that takes its place later must not open by itself.
        if !text.get_opened() {
            text.set_open(-1);
        }
        let (left, right) = self.bracket.unwrap_or_default();
        text.set_bracket_x(left.into());
        text.set_bracket_width((right - left).into());
        self.dirty = false;
    }
}

impl Default for Shown {
    fn default() -> Self {
        Self::new()
    }
}

/// What has a number or a label in the plots.
enum Mark<'a> {
    Number(&'a Dot),
    Degrees(Rule),
    Bar((u16, &'a str)),
}
