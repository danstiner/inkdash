//! The weather page's texts and icons: what `screens/weather.slint` shows now, kept so that a look
//! that changes nothing sets nothing and allocates nothing. Where the fixed parts are is
//! `WeatherPagePlacement` of design/tokens.slint; what follows the data has its px from the view.

use std::fmt::Write as _;

use protocol::weather::page::{ALERTS_MAX, FIGURES_MAX};
use protocol::{TemperatureScale, write_time};
use slint::{ComponentHandle, ModelRc, SharedString};

use crate::calendar_screen::Rows;
use crate::weather::write_digits;
use crate::weather_hill::{self, Strip};
use crate::weather_page::{DAYS, PageView, THIRDS};
use crate::{
    App, WeatherPageAlert, WeatherPageDay, WeatherPageFigure, WeatherPageOwn, WeatherPageText,
};

/// Parts the texts of a row that has several, which are kept as one.
const PART: char = '\n';

/// A chance under this is grey.
const LIKELY: u8 = 30;

/// What the weather page shows now, for one app.
pub struct Shown {
    figures: Rows<(), WeatherPageFigure>,
    /// Each day's chance is worth reading: it is ink, not grey.
    days: Rows<bool, WeatherPageDay>,
    /// What each day has when it is the picked one: its name, and its high and its low with
    /// their times.
    own: Rows<(), WeatherPageOwn>,
    /// Under the picked day's hill, at every third hour: the times, none without a hill, and
    /// each day's degrees, day after day.
    hours: Rows<(), SharedString>,
    thirds: Rows<(), SharedString>,
    alerts: Rows<(), WeatherPageAlert>,
    bracket: Option<(u16, u16)>,
    /// The days' hours the hill is of, and whether the painter has yet to be given them.
    strip: Strip,
    repaint: bool,
    /// Where a text is written before it is compared with the one kept.
    scratch: String,
    /// What was kept has not reached the app yet.
    dirty: bool,
    /// The models are in the app.
    installed: bool,
}

impl Shown {
    /// The page's texts, made at their cap.
    pub fn new() -> Self {
        Shown {
            figures: Rows::new(FIGURES_MAX),
            days: Rows::new(DAYS),
            own: Rows::new(DAYS),
            hours: Rows::new(THIRDS),
            thirds: Rows::new(DAYS * THIRDS),
            alerts: Rows::new(ALERTS_MAX),
            bracket: None,
            strip: Strip::new(TemperatureScale::Celsius),
            repaint: false,
            scratch: String::with_capacity(64),
            dirty: false,
            installed: false,
        }
    }

    /// Keeps what `page` shows. Returns whether anything changed. Nothing is allocated when the
    /// texts fit the room made at start, the first look included.
    pub fn update(&mut self, page: &PageView<'_>) -> bool {
        let scratch = &mut self.scratch;
        // Writing to a String cannot fail.
        let mut changed = self
            .figures
            .keep(page.figures.iter(), scratch, |text, figure| {
                let _ = write!(text, "{}{PART}{}", figure.label, figure.value);
            });
        changed |= self.days.keep(&page.days, scratch, |text, day| {
            let _ = write!(text, "{} ", day.weekday);
            let _ = write_digits(text, day.day_of_month.into(), page.digits());
            text.push(PART);
            if let Some((high, low)) = day.high_low {
                let _ = write!(text, "{high}{PART}{low}");
            } else {
                text.push(PART);
            }
            text.push(PART);
            if let Some(chance) = day.chance {
                let _ = write_digits(text, chance.into(), page.digits());
                text.push('%');
            }
            let _ = write!(text, "{PART}{}", day.total);
            for flag in day.flags {
                let _ = write!(text, "{PART}{flag}");
            }
            day.chance.is_some_and(|c| c >= LIKELY)
        });
        let time = |text: &mut String, minute| {
            let _ = write_time(text, Some(page.locale()), minute, None);
        };
        // A day without hours has no hill of its own, and nothing over it.
        changed |= self.own.keep(&page.days, scratch, |text, day| {
            let Some((high, low)) = day.high_low else {
                return;
            };
            let _ = write!(text, "{} ", day.weekday_long);
            let _ = write_digits(text, day.day_of_month.into(), page.digits());
            for (degrees, minute) in [(high, day.high_low_at.0), (low, day.high_low_at.1)] {
                let mut parts = page.at.splitn(3, "{}");
                let mut part = || parts.next().unwrap_or_default();
                let _ = write!(text, "{PART}{}{degrees}{}", part(), part());
                time(text, minute);
                text.push_str(part());
            }
        });
        let labels = if page.strip.hours() > 0 { THIRDS } else { 0 };
        changed |= self.hours.keep(0..labels as u16, scratch, |text, third| {
            time(text, third * 180);
        });
        let thirds = page
            .days
            .iter()
            .flat_map(|day| (0..THIRDS).map(move |third| day.thirds.map(|thirds| thirds[third])));
        changed |= self.thirds.keep(thirds, scratch, |text, degrees| {
            if let Some(degrees) = degrees {
                let _ = write!(text, "{degrees}");
            }
        });
        // Its text, which may have line breaks of its own, is the last part.
        let alerts = page.alerts.iter().flatten();
        changed |= self.alerts.keep(alerts, scratch, |text, alert| {
            let time = |text: &mut String, (minute, weekday)| {
                let _ = write_time(text, Some(page.locale()), minute, Some(weekday));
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
        if self.strip != page.strip {
            self.strip.clone_from(&page.strip);
            (self.repaint, changed) = (true, true);
        }
        self.dirty |= changed;
        changed
    }

    /// Gives the app what `update` kept since the last time. It does nothing when nothing
    /// changed.
    pub fn apply(&mut self, app: &App) {
        let text = app.global::<WeatherPageText>();
        if !self.installed {
            text.set_figures(ModelRc::from(self.figures.model.clone()));
            text.set_days(ModelRc::from(self.days.model.clone()));
            text.set_alerts(ModelRc::from(self.alerts.model.clone()));
            text.set_own(ModelRc::from(self.own.model.clone()));
            text.set_hours(ModelRc::from(self.hours.model.clone()));
            text.set_thirds(ModelRc::from(self.thirds.model.clone()));
            self.installed = true;
        }
        if !self.dirty {
            return;
        }
        if std::mem::take(&mut self.repaint) {
            weather_hill::hold_page(app, &self.strip);
        }
        // Slint compares: a text set to what it is redraws nothing.
        self.figures.apply(|text, ()| {
            let mut parts = text.split(PART).map(Into::into);
            WeatherPageFigure {
                label: parts.next().unwrap_or_default(),
                value: parts.next().unwrap_or_default(),
            }
        });
        self.alerts.apply(|text, ()| {
            let mut parts = text.splitn(3, PART).map(Into::into);
            let mut part = || parts.next().unwrap_or_default();
            WeatherPageAlert {
                name: part(),
                times: part(),
                text: part(),
            }
        });
        // Its alert is over: another that takes its place later must not open by itself.
        if !text.get_opened() {
            text.set_open(-1);
        }
        let (left, right) = self.bracket.unwrap_or_default();
        text.set_bracket_x(f32::from(left));
        text.set_bracket_width(f32::from(right - left));
        self.days.apply(|text, likely| {
            let mut parts = text.split(PART).map(Into::into);
            let mut part = || parts.next().unwrap_or_default();
            WeatherPageDay {
                name: part(),
                high: part(),
                low: part(),
                chance: part(),
                total: part(),
                flag_1: part(),
                flag_2: part(),
                likely: *likely,
            }
        });
        self.own.apply(|text, ()| {
            let mut parts = text.split(PART).map(Into::into);
            let mut part = || parts.next().unwrap_or_default();
            WeatherPageOwn {
                name: part(),
                high: part(),
                low: part(),
            }
        });
        self.hours.apply(|text, ()| text.into());
        self.thirds.apply(|text, ()| text.into());
        // A picked day that has lost its hours has no hill of its own: today's is shown.
        if usize::try_from(text.get_picked()).map_or(true, |day| 24 * day >= self.strip.hours()) {
            text.set_picked(0);
        }
        self.dirty = false;
    }
}

impl Default for Shown {
    fn default() -> Self {
        Self::new()
    }
}
