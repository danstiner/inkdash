//! The weather page's texts and icons: what `screens/weather.slint` shows now, kept so that a look
//! that changes nothing sets nothing and allocates nothing. Where each part is is
//! `WeatherPagePlacement` of design/tokens.slint.

use std::fmt::Write as _;

use protocol::weather::Condition;
use slint::{ComponentHandle, ModelRc};

use crate::calendar_screen::Rows;
use crate::weather::write_digits;
use crate::weather_page::{DAYS, PageView};
use crate::weather_widget::{Icon, Text};
use crate::{App, WeatherPageDay, WeatherPageText, icons};

/// What the weather page shows now, for one app.
pub struct Shown {
    now_icon: Icon,
    now: Text,
    days: Rows<(Option<Condition>, Option<Condition>), WeatherPageDay>,
    /// Where a text is written before it is compared with the one kept.
    scratch: String,
    /// What was kept has not reached the app yet.
    dirty: bool,
    /// The model is in the app.
    installed: bool,
}

impl Shown {
    /// The page's texts, made at their cap.
    pub fn new() -> Self {
        Shown {
            now_icon: Icon::default(),
            now: Text::new(),
            days: Rows::new(DAYS),
            scratch: String::with_capacity(32),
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
        changed |= self.days.keep(&page.days, scratch, |text, day| {
            // Writing to a String cannot fail.
            let _ = write!(text, "{} ", day.weekday);
            let _ = write_digits(text, day.day_of_month.into(), page.digits());
            (day.day, day.night)
        });
        self.dirty |= changed;
        changed
    }

    /// Gives the app what `update` kept since the last time. It does nothing when nothing
    /// changed.
    pub fn apply(&mut self, app: &App) {
        let text = app.global::<WeatherPageText>();
        if !self.installed {
            text.set_days(ModelRc::from(self.days.model.clone()));
            self.installed = true;
        }
        if !self.dirty {
            return;
        }
        // Slint compares: a text set to what it is redraws nothing.
        text.set_now_icon(self.now_icon.name().into());
        text.set_now(self.now.text.as_str().into());
        let icon = |condition: Option<Condition>| condition.map_or("", icons::weather).into();
        self.days.apply(|text, &(day, night)| WeatherPageDay {
            name: text.into(),
            day: icon(day),
            night: icon(night),
        });
        self.dirty = false;
    }
}

impl Default for Shown {
    fn default() -> Self {
        Self::new()
    }
}
