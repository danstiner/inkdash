//! The weather page's texts and icons: what `screens/weather.slint` shows now, kept so that a look
//! that changes nothing sets nothing and allocates nothing. Where the fixed parts are is
//! `WeatherPagePlacement` of design/tokens.slint; what follows the data has its px from the view.

use std::fmt::Write as _;

use protocol::weather::Condition;
use protocol::weather::page::READINGS_MAX;
use slint::{ComponentHandle, ModelRc};

use crate::calendar_screen::Rows;
use crate::weather::write_digits;
use crate::weather_page::{BAR_RULES, DAYS, PageView};
use crate::weather_widget::{Icon, Text};
use crate::{
    App, WeatherPageDay, WeatherPageNumber, WeatherPageReading, WeatherPageRule, WeatherPageSnow,
    WeatherPageText, icons,
};

/// The most labels and snowflakes shown; more would be on top of each other.
const RULES_MAX: usize = 12;
const SNOW_MAX: usize = 16;

/// Parts the texts of a row that has several, which are kept as one.
const PART: char = '\n';

/// A chance under this is grey.
const LIKELY: u8 = 30;

/// From a dot's middle up to its number's box when it is over it, and down when it is under.
const OVER: u16 = 60;
const UNDER: u16 = 6;
/// The highest a number's box may be where the plot's name is over it, up to `NAME_END`.
const UNDER_NAME: u16 = 716;
const NAME_END: u16 = 290;

/// What the weather page shows now, for one app.
pub struct Shown {
    now_icon: Icon,
    now: Text,
    caption: Text,
    readings: Rows<(), WeatherPageReading>,
    days: Rows<DayLook, WeatherPageDay>,
    numbers: Rows<(u16, u16, bool), WeatherPageNumber>,
    rules: Rows<(u16, bool), WeatherPageRule>,
    snow: Rows<(u16, u16), WeatherPageSnow>,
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

impl Shown {
    /// The page's texts, made at their cap.
    pub fn new() -> Self {
        Shown {
            now_icon: Icon::default(),
            now: Text::new(),
            caption: Text::new(),
            readings: Rows::new(READINGS_MAX),
            days: Rows::new(DAYS),
            numbers: Rows::new(2 * DAYS),
            rules: Rows::new(RULES_MAX + BAR_RULES.len()),
            snow: Rows::new(SNOW_MAX),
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
        let dots = page.plots.dots.iter().flatten();
        changed |= self.numbers.keep(dots, scratch, |text, dot| {
            let _ = write!(text, "{}", page.degrees(dot.degrees));
            let y = page.plots.y(dot.degrees);
            let top = match dot.high {
                true if dot.x < NAME_END => (y - OVER).max(UNDER_NAME),
                true => y - OVER,
                false => y + UNDER,
            };
            (dot.x, top, dot.high)
        });
        let degrees = page.plots.rules().take(RULES_MAX);
        let degrees = degrees.map(|r| (r.y, Label::Degrees(r.degrees), r.freezing));
        let bars = [page.scale.high, page.scale.low].map(Label::Bar);
        let bars = BAR_RULES.into_iter().zip(bars).map(|(y, l)| (y, l, false));
        changed |= self.rules.keep(
            degrees.chain(bars),
            scratch,
            |text, (y, label, freezing)| {
                match label {
                    Label::Degrees(value) => {
                        let _ = write!(text, "{}", page.degrees(value));
                    }
                    Label::Bar(label) => text.push_str(label),
                }
                (y, freezing)
            },
        );
        let snow = page.plots.snowfalls().take(SNOW_MAX);
        changed |= self.snow.keep(snow, scratch, |_, place| place);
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
            text.set_numbers(ModelRc::from(self.numbers.model.clone()));
            text.set_rules(ModelRc::from(self.rules.model.clone()));
            text.set_snow(ModelRc::from(self.snow.model.clone()));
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
        self.numbers.apply(|text, &(x, y, high)| WeatherPageNumber {
            text: text.into(),
            x: x.into(),
            y: y.into(),
            high,
        });
        self.rules.apply(|text, &(y, freezing)| WeatherPageRule {
            text: text.into(),
            y: y.into(),
            freezing,
        });
        self.snow.apply(|_, &(x, y)| WeatherPageSnow {
            x: x.into(),
            y: y.into(),
        });
        self.dirty = false;
    }
}

impl Default for Shown {
    fn default() -> Self {
        Self::new()
    }
}

/// What a rule's label says.
enum Label<'a> {
    Degrees(i16),
    Bar(&'a str),
}
