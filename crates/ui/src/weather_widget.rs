//! The weather widget's texts: what `widgets/weather.slint` shows now, kept so a look that
//! changes nothing sets nothing and allocates nothing. Where each text is drawn is fixed, in
//! `WeatherPlacement` of design/tokens.slint.

use std::fmt::{Display, Write as _};

use protocol::TemperatureScale;
use protocol::weather::{Condition, Hours};
use slint::ComponentHandle;

use crate::weather::{ROWS, View};
use crate::{App, WeatherRow, WeatherText, icons, weather_hill};

/// The bytes made at start for each text: any ASCII number text fits, and a short weekday.
/// A locale whose digits or weekdays are longer grows a buffer once.
const ROOM: usize = 16;

/// Shows the widget pressed while a tap waits for the weather page
/// ([`Navigation::weather_waiting`](crate::navigation::Navigation::weather_waiting)).
pub fn show_opening(app: &App, opening: bool) {
    app.global::<WeatherText>().set_opening(opening);
}

/// What the widget shows now.
pub struct Shown {
    on: bool,
    today_icon: Icon,
    figure: Text,
    high: Text,
    low: Text,
    rows: [Day; ROWS],
    /// The hill's labels and their levels; without a hill the labels are empty.
    hill_high: Text,
    hill_low: Text,
    hill_levels: Option<(u16, u16)>,
    /// The hill's hours and their unit, and whether they have yet to reach the app's painter.
    hours: Option<(Hours, TemperatureScale)>,
    repaint: bool,
    /// Where each number is written before it is compared with the one kept.
    scratch: String,
    /// What was kept has not reached the app yet.
    dirty: bool,
}

impl Shown {
    pub fn new() -> Self {
        Shown {
            on: false,
            today_icon: Icon::default(),
            figure: Text::new(),
            high: Text::new(),
            low: Text::new(),
            rows: [Day::new(), Day::new(), Day::new()],
            hill_high: Text::new(),
            hill_low: Text::new(),
            hill_levels: None,
            hours: None,
            repaint: false,
            scratch: String::with_capacity(ROOM),
            dirty: false,
        }
    }

    /// Keeps the texts of `view`, none when there is no view. Returns whether anything
    /// changed. It needs no app, and allocates nothing when the texts fit the room made at
    /// start.
    pub fn update(&mut self, view: Option<&View>) -> bool {
        let mut scratch = std::mem::take(&mut self.scratch);
        let mut changed = self.on != view.is_some();
        self.on = view.is_some();
        let hill = view.and_then(|v| v.hill.as_ref());
        changed |= self
            .hill_high
            .keep_written(hill.and_then(|h| h.high), &mut scratch);
        changed |= self
            .hill_low
            .keep_written(hill.map(|h| h.low), &mut scratch);
        let levels = hill.map(|h| (h.high_level, h.low_level));
        changed |= self.hill_levels != levels;
        self.hill_levels = levels;
        let hours = hill.map(|h| (h.hours, h.unit));
        if self.hours != hours {
            self.hours = hours;
            (self.repaint, changed) = (true, true);
        }
        // The hill is the widget alone: nothing else has a text.
        let view = view.filter(|_| hill.is_none());
        let today = view.map(|v| &v.today);
        changed |= self.today_icon.keep(today.and_then(|t| t.condition));
        // With no reading there is no figure.
        let figure = today.and_then(|t| t.current);
        changed |= self.figure.keep_written(figure, &mut scratch);
        changed |= self.high.keep_written(today.map(|t| t.high), &mut scratch);
        changed |= self.low.keep_written(today.map(|t| t.low), &mut scratch);
        for (kept, row) in self.rows.iter_mut().zip(view_rows(view)) {
            changed |= kept.weekday.keep(row.map_or("", |r| r.weekday));
            changed |= kept.icon.keep(row.and_then(|r| r.condition));
            changed |= kept.high.keep_written(row.map(|r| r.high), &mut scratch);
            changed |= kept.low.keep_written(row.map(|r| r.low), &mut scratch);
        }
        self.scratch = scratch;
        self.dirty |= changed;
        changed
    }

    /// Gives the app the texts `update` kept since the last time. It does nothing when
    /// nothing changed.
    pub fn apply(&mut self, app: &App) {
        if !self.dirty {
            return;
        }
        let set = app.global::<WeatherText>();
        set.set_shown(self.on);
        set.set_hill(self.hill_levels.is_some());
        if std::mem::take(&mut self.repaint)
            && let Some((hours, unit)) = &self.hours
        {
            weather_hill::hold(app, hours, *unit);
        }
        let (high, low) = self.hill_levels.unwrap_or_default();
        set.set_hill_high_y(f32::from(high));
        set.set_hill_low_y(f32::from(low));
        if self.hill_high.stale {
            set.set_hill_high(self.hill_high.text.as_str().into());
        }
        if self.hill_low.stale {
            set.set_hill_low(self.hill_low.text.as_str().into());
        }
        if self.today_icon.stale {
            set.set_icon(self.today_icon.name().into());
        }
        if self.figure.stale {
            set.set_figure(self.figure.text.as_str().into());
        }
        if self.high.stale {
            set.set_high(self.high.text.as_str().into());
        }
        if self.low.stale {
            set.set_low(self.low.text.as_str().into());
        }
        for (k, row) in self.rows.iter().enumerate() {
            if row.stale() {
                let row = row.slint();
                match k {
                    0 => set.set_row_1(row),
                    1 => set.set_row_2(row),
                    _ => set.set_row_3(row),
                }
            }
        }
        self.settle();
    }

    /// Everything kept has reached the app.
    fn settle(&mut self) {
        self.today_icon.stale = false;
        let hill = [&mut self.hill_high, &mut self.hill_low];
        for text in [&mut self.figure, &mut self.high, &mut self.low]
            .into_iter()
            .chain(hill)
        {
            text.stale = false;
        }
        for row in &mut self.rows {
            row.icon.stale = false;
            for text in [&mut row.weekday, &mut row.high, &mut row.low] {
                text.stale = false;
            }
        }
        self.dirty = false;
    }
}

impl Default for Shown {
    fn default() -> Self {
        Self::new()
    }
}

/// The rows of `view`, as many as the widget has.
fn view_rows<'a, 'v>(
    view: Option<&'v View<'a>>,
) -> impl Iterator<Item = Option<&'v crate::weather::Row<'a>>> {
    (0..ROWS).map(move |k| view.and_then(|v| v.rows[k].as_ref()))
}

/// A text kept.
pub(crate) struct Text {
    pub(crate) text: String,
    /// The app has not been given this text yet.
    stale: bool,
}

impl Text {
    pub(crate) fn new() -> Self {
        Text {
            text: String::with_capacity(ROOM),
            stale: false,
        }
    }

    /// Keeps `new` if it differs from the text kept. Returns whether it did.
    pub(crate) fn keep(&mut self, new: &str) -> bool {
        if self.text == new {
            return false;
        }
        self.text.clear();
        self.text.push_str(new);
        self.stale = true;
        true
    }

    /// Keeps what `value` writes, nothing for none, as `keep` does. It is written to
    /// `scratch` first.
    pub(crate) fn keep_written(
        &mut self,
        value: Option<impl Display>,
        scratch: &mut String,
    ) -> bool {
        scratch.clear();
        if let Some(value) = value {
            let _ = write!(scratch, "{value}");
        }
        self.keep(scratch)
    }
}

/// A condition kept, drawn as an icon.
#[derive(Default)]
pub(crate) struct Icon {
    condition: Option<Condition>,
    stale: bool,
}

impl Icon {
    pub(crate) fn keep(&mut self, new: Option<Condition>) -> bool {
        if self.condition == new {
            return false;
        }
        self.condition = new;
        self.stale = true;
        true
    }

    /// The icon's name; empty for none.
    pub(crate) fn name(&self) -> &'static str {
        self.condition.map_or("", icons::weather)
    }
}

/// One of the rows kept.
struct Day {
    weekday: Text,
    icon: Icon,
    high: Text,
    low: Text,
}

impl Day {
    fn new() -> Self {
        Day {
            weekday: Text::new(),
            icon: Icon::default(),
            high: Text::new(),
            low: Text::new(),
        }
    }

    fn stale(&self) -> bool {
        self.weekday.stale || self.icon.stale || self.high.stale || self.low.stale
    }

    fn slint(&self) -> WeatherRow {
        WeatherRow {
            weekday: self.weekday.text.as_str().into(),
            icon: self.icon.name().into(),
            high: self.high.text.as_str().into(),
            low: self.low.text.as_str().into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use protocol::weather::{DAYS_MAX, Day as ForecastDay, Forecast, Reading};
    use protocol::{Date, Locale, TimeZone, UtcSeconds};

    use super::*;
    use crate::weather::view;

    /// A forecast of `date` 0 with a high and low for each of the four days, and a reading.
    fn forecast(reading: Option<Reading>) -> Forecast {
        let day = |n: i16| ForecastDay {
            condition: Some(Condition::Sunny),
            high: Some(20 + n),
            low: Some(10 + n),
        };
        let mut days = [ForecastDay::EMPTY; DAYS_MAX];
        for (n, d) in days.iter_mut().enumerate() {
            *d = day(n as i16);
        }
        Forecast {
            today: None,
            date: Date(0),
            days,
            current: reading,
        }
    }

    fn reading(degrees: i16, observed: i64) -> Option<Reading> {
        Some(Reading {
            degrees,
            observed: UtcSeconds(observed),
        })
    }

    /// The view of `forecast` at `hour` of its first day, in a home at UTC.
    fn at_hour(forecast: &Forecast, hour: i64) -> Option<crate::weather::View<'static>> {
        let tz = TimeZone {
            offset_s: 0,
            next: None,
        };
        view(
            forecast,
            Some(&Locale::FALLBACK),
            &tz,
            UtcSeconds(hour * 3600),
        )
    }

    /// The texts that have not reached the app, by name.
    fn stale(s: &Shown) -> Vec<&'static str> {
        let mut found = Vec::new();
        for (name, is) in [
            ("icon", s.today_icon.stale),
            ("figure", s.figure.stale),
            ("high", s.high.stale),
            ("low", s.low.stale),
        ] {
            if is {
                found.push(name);
            }
        }
        if s.rows.iter().any(Day::stale) {
            found.push("rows");
        }
        found
    }

    #[test]
    fn the_same_view_twice_changes_nothing_the_second_time() {
        let f = forecast(reading(23, 9 * 3600));
        let v = at_hour(&f, 10).unwrap();
        let mut s = Shown::new();
        assert!(s.update(Some(&v)));
        assert!(!s.update(Some(&v)));
        assert_eq!(s.figure.text, "23°");
        assert_eq!((s.high.text.as_str(), s.low.text.as_str()), ("20°", "10°"));
        let last = &s.rows[2];
        assert_eq!(
            (last.high.text.as_str(), last.low.text.as_str()),
            ("23°", "13°")
        );
    }

    #[test]
    fn with_no_reading_there_is_no_figure() {
        let mut s = Shown::new();
        s.update(at_hour(&forecast(None), 10).as_ref());
        assert_eq!(s.figure.text, "");
        assert_eq!((s.high.text.as_str(), s.low.text.as_str()), ("20°", "10°"));
    }

    #[test]
    fn a_reading_that_ages_out_changes_only_the_figure() {
        let f = forecast(reading(23, 9 * 3600));
        let mut s = Shown::new();
        s.update(at_hour(&f, 10).as_ref());
        s.settle();
        assert!(s.update(at_hour(&f, 22).as_ref()));
        assert_eq!(stale(&s), ["figure"]);
        assert_eq!(s.figure.text, "");
    }

    #[test]
    fn no_view_clears_everything_once() {
        let f = forecast(reading(23, 9 * 3600));
        let mut s = Shown::new();
        assert!(!s.update(None));
        s.update(at_hour(&f, 10).as_ref());
        assert!(s.update(None));
        assert!(!s.update(None));
        assert!(!s.on);
        let texts = [&s.figure, &s.high, &s.low];
        assert!(texts.iter().all(|t| t.text.is_empty()));
        assert!(s.rows.iter().all(|r| r.weekday.text.is_empty()
            && r.high.text.is_empty()
            && r.low.text.is_empty()
            && r.icon.condition.is_none()));
        assert_eq!(s.today_icon.condition, None);
    }
}
