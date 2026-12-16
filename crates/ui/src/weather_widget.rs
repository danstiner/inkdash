//! The weather widget's texts and columns: what `widgets/weather.slint` shows now, kept so a
//! look that changes nothing sets nothing and allocates nothing.

use std::fmt::Write as _;

use protocol::weather::Condition;
use slint::ComponentHandle;

use crate::weather::{ROWS, View};
use crate::{App, WeatherRow, WeatherText, icons};

/// The least gap between the columns, in px, before the columns are rounded to whole pixels,
/// which can take up to 1 px off a gap. Under it the rows run past the slot's right edge into
/// the screen's margin; nothing shrinks, elides or moves left.
pub const GAP_MIN: f32 = 1.0;

/// The bytes made at start for each text: any ASCII number text fits, and a short weekday.
/// A locale whose digits or weekdays are longer grows a buffer once.
const ROOM: usize = 16;

/// What the widget shows now, with the widths of its texts.
pub struct Shown {
    /// The slot's width, today's texts' left edge and a row icon's width, in px, from the
    /// app's tokens.
    slot: f32,
    today_left: f32,
    mark: f32,
    on: bool,
    today_icon: Icon,
    figure: Text,
    high_low: Text,
    rows: [Day; ROWS],
    /// Where each number is written before it is compared with the one kept.
    scratch: String,
    /// What was kept has not reached the app yet.
    dirty: bool,
}

impl Shown {
    pub fn new(slot: f32, today_left: f32, mark: f32) -> Self {
        Shown {
            slot,
            today_left,
            mark,
            on: false,
            today_icon: Icon::default(),
            figure: Text::new(ROOM),
            high_low: Text::new(2 * ROOM),
            rows: [Day::new(), Day::new(), Day::new()],
            scratch: String::with_capacity(2 * ROOM),
            dirty: false,
        }
    }

    /// The widget for the app's Top 2, four columns wide (`the_weather_s_slot_is_four_columns_wide`).
    pub fn of(app: &App) -> Self {
        let (grid, size) = (app.global::<crate::Grid>(), app.global::<crate::Size>());
        let today_left = app.global::<WeatherText>().get_today_left();
        Self::new(grid.invoke_span(4), today_left, size.get_mark())
    }

    /// Keeps the texts of `view`, none when there is no view. Returns whether anything
    /// changed. It needs no app, and allocates nothing when the texts fit the room made at
    /// start.
    pub fn update(&mut self, view: Option<&View>) -> bool {
        let mut scratch = std::mem::take(&mut self.scratch);
        let mut changed = self.on != view.is_some();
        self.on = view.is_some();
        let today = view.map(|v| &v.today);
        changed |= self.today_icon.keep(today.and_then(|t| t.condition));
        scratch.clear();
        // With no reading there is no figure, and today's column is as wide as its high and low.
        if let Some(current) = today.and_then(|t| t.current) {
            let _ = write!(scratch, "{current}");
        }
        changed |= self.figure.keep(&scratch);
        scratch.clear();
        // Today's high and low are written like a row's: no spaces around the slash.
        if let Some(t) = today {
            let _ = write!(scratch, "{}/{}", t.high, t.low);
        }
        changed |= self.high_low.keep(&scratch);
        for (kept, row) in self.rows.iter_mut().zip(view_rows(view)) {
            changed |= kept.weekday.keep(row.map_or("", |r| r.weekday));
            changed |= kept.icon.keep(row.and_then(|r| r.condition));
            scratch.clear();
            if let Some(r) = row {
                let _ = write!(scratch, "{}", r.high);
            }
            changed |= kept.high.keep(&scratch);
            scratch.clear();
            if let Some(r) = row {
                let _ = write!(scratch, "/{}", r.low);
            }
            changed |= kept.rest.keep(&scratch);
        }
        self.scratch = scratch;
        self.dirty |= changed;
        changed
    }

    /// Gives the app what `update` kept since the last time: measures the texts that
    /// changed, places the columns and sets the texts. It does nothing when nothing changed.
    pub fn apply(&mut self, app: &App) {
        if !self.dirty {
            return;
        }
        let headline = |t: &str| app.headline_width(t);
        let body = |t: &str| app.body_secondary_width(t);
        self.figure.measure(headline);
        self.high_low.measure(body);
        let mut widths = Widths {
            figure: self.figure.width,
            high_low: self.high_low.width,
            weekday: 0.0,
            high: 0.0,
            rest: 0.0,
        };
        for row in &mut self.rows {
            row.weekday.measure(body);
            row.high.measure(body);
            row.rest.measure(body);
            widths.weekday = widths.weekday.max(row.weekday.width);
            widths.high = widths.high.max(row.high.width);
            widths.rest = widths.rest.max(row.rest.width);
        }
        let at = layout(self.slot, self.today_left, self.mark, &widths);
        let set = app.global::<WeatherText>();
        set.set_shown(self.on);
        if self.today_icon.stale {
            set.set_icon(self.today_icon.name().into());
        }
        if self.figure.stale {
            set.set_figure(self.figure.text.as_str().into());
        }
        if self.high_low.stale {
            set.set_high_low(self.high_low.text.as_str().into());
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
        set.set_today_end(at.today_end);
        set.set_weekday_x(at.weekday_x);
        set.set_rows_icon_x(at.rows_icon_x);
        set.set_slash_x(at.slash_x);
        self.settle();
    }

    /// Everything kept has reached the app.
    fn settle(&mut self) {
        self.today_icon.stale = false;
        self.figure.stale = false;
        self.high_low.stale = false;
        for row in &mut self.rows {
            row.icon.stale = false;
            for text in [&mut row.weekday, &mut row.high, &mut row.rest] {
                text.stale = false;
            }
        }
        self.dirty = false;
    }
}

/// The rows of `view`, as many as the widget has.
fn view_rows<'a, 'v>(
    view: Option<&'v View<'a>>,
) -> impl Iterator<Item = Option<&'v crate::weather::Row<'a>>> {
    (0..ROWS).map(move |k| view.and_then(|v| v.rows[k].as_ref()))
}

/// The widths of the texts that set the columns, in px. A text that is not shown is 0.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Widths {
    /// Today's figure, in Headline.
    pub figure: f32,
    /// Today's high and low line.
    pub high_low: f32,
    /// The widest weekday of the rows shown, and the widest high, and the widest slash with
    /// its low.
    pub weekday: f32,
    pub high: f32,
    pub rest: f32,
}

/// Where the columns start, in whole px from the slot's left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    /// Where today's texts end.
    pub today_end: f32,
    pub weekday_x: f32,
    pub rows_icon_x: f32,
    pub slash_x: f32,
    /// The room left in the slot once every text and icon has its width, in px; under three
    /// gaps of [`GAP_MIN`] it is too little.
    pub spare: f32,
    /// Whether the three gaps, each a third of `spare`, are at least [`GAP_MIN`]: then the
    /// last column ends on the slot's right edge.
    pub fits: bool,
}

/// The columns: today's texts start at `today_left` and end at the widest of the two, then
/// the weekdays, the rows' icons (`mark` wide) and the rows' numbers follow, set apart by
/// three equal gaps. The gaps are never under [`GAP_MIN`]; when that does not leave room, the
/// rows run past `slot`.
///
/// Positions are accumulated in fractions and each is rounded, so text and icons sit on
/// whole pixels.
pub fn layout(slot: f32, today_left: f32, mark: f32, w: &Widths) -> Layout {
    let today_end = today_left + w.figure.max(w.high_low);
    let spare = slot - today_end - w.weekday - mark - w.high - w.rest;
    let gap = (spare / 3.0).max(GAP_MIN);
    let weekday_x = today_end + gap;
    let rows_icon_x = weekday_x + w.weekday + gap;
    let slash_x = rows_icon_x + mark + gap + w.high;
    Layout {
        today_end: today_end.round(),
        weekday_x: weekday_x.round(),
        rows_icon_x: rows_icon_x.round(),
        slash_x: slash_x.round(),
        spare,
        fits: spare / 3.0 >= GAP_MIN,
    }
}

/// A text kept, and its width once measured.
struct Text {
    text: String,
    width: f32,
    /// The app has not been given this text and its width yet.
    stale: bool,
}

impl Text {
    fn new(room: usize) -> Self {
        Text {
            text: String::with_capacity(room),
            width: 0.0,
            stale: false,
        }
    }

    /// Keeps `new` if it differs from the text kept. Returns whether it did.
    fn keep(&mut self, new: &str) -> bool {
        if self.text == new {
            return false;
        }
        self.text.clear();
        self.text.push_str(new);
        self.stale = true;
        true
    }

    /// Measures a text that changed. Nothing is 0 wide without asking.
    fn measure(&mut self, width_of: impl Fn(&str) -> f32) {
        if self.stale {
            self.width = if self.text.is_empty() {
                0.0
            } else {
                width_of(&self.text)
            };
        }
    }
}

/// A condition kept, drawn as an icon.
#[derive(Default)]
struct Icon {
    condition: Option<Condition>,
    stale: bool,
}

impl Icon {
    fn keep(&mut self, new: Option<Condition>) -> bool {
        if self.condition == new {
            return false;
        }
        self.condition = new;
        self.stale = true;
        true
    }

    /// The icon's name; empty for none.
    fn name(&self) -> &'static str {
        self.condition.map_or("", icons::weather)
    }
}

/// One of the rows kept.
struct Day {
    weekday: Text,
    icon: Icon,
    high: Text,
    rest: Text,
}

impl Day {
    fn new() -> Self {
        Day {
            weekday: Text::new(ROOM),
            icon: Icon::default(),
            high: Text::new(ROOM),
            rest: Text::new(ROOM),
        }
    }

    fn stale(&self) -> bool {
        self.weekday.stale || self.icon.stale || self.high.stale || self.rest.stale
    }

    fn slint(&self) -> WeatherRow {
        WeatherRow {
            weekday: self.weekday.text.as_str().into(),
            icon: self.icon.name().into(),
            high: self.high.text.as_str().into(),
            rest: self.rest.text.as_str().into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use protocol::weather::{DAYS_MAX, Date, Day as ForecastDay, Forecast, Reading};
    use protocol::{Locale, TimeZone, UtcSeconds};

    use super::*;
    use crate::weather::view;

    const SLOT: f32 = 560.0;
    const TODAY_LEFT: f32 = 107.0;
    const MARK: f32 = 32.0;

    fn widths(figure: f32, high_low: f32, weekday: f32, high: f32, rest: f32) -> Widths {
        Widths {
            figure,
            high_low,
            weekday,
            high,
            rest,
        }
    }

    #[test]
    fn the_three_gaps_are_equal_and_the_last_column_ends_at_the_slot() {
        let w = widths(104.3, 140.7, 71.9, 66.1, 86.4);
        let at = layout(SLOT, TODAY_LEFT, MARK, &w);
        assert!(at.fits);
        let gaps = [
            at.weekday_x - at.today_end,
            at.rows_icon_x - at.weekday_x - w.weekday,
            at.slash_x - at.rows_icon_x - MARK - w.high,
        ];
        for gap in gaps {
            assert!((gap - at.spare / 3.0).abs() <= 1.0, "{gap} of {at:?}");
        }
        assert!((at.slash_x + w.rest - SLOT).abs() <= 1.0, "{at:?}");
    }

    #[test]
    fn without_room_the_gaps_stay_at_the_least_and_the_rows_run_past_the_slot() {
        let w = widths(120.0, 200.0, 80.0, 70.0, 90.0);
        let at = layout(SLOT, TODAY_LEFT, MARK, &w);
        assert!(!at.fits);
        assert_eq!(
            [
                at.weekday_x - at.today_end,
                at.rows_icon_x - at.weekday_x - w.weekday,
                at.slash_x - at.rows_icon_x - MARK - w.high,
            ],
            [GAP_MIN; 3]
        );
        assert!(at.slash_x + w.rest > SLOT);
    }

    #[test]
    fn every_position_is_a_whole_number() {
        for step in 0..40 {
            let n = step as f32 * 0.37;
            let at = layout(
                SLOT,
                TODAY_LEFT,
                MARK,
                &widths(90.0 + n, 150.0 + n, 61.3, 55.7, 73.1),
            );
            for x in [at.today_end, at.weekday_x, at.rows_icon_x, at.slash_x] {
                assert_eq!(x.fract(), 0.0, "{at:?}");
            }
        }
    }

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

    fn shown() -> Shown {
        Shown::new(SLOT, TODAY_LEFT, MARK)
    }

    /// The texts that have not reached the app, by name.
    fn stale(s: &Shown) -> Vec<&'static str> {
        let mut found = Vec::new();
        for (name, is) in [
            ("icon", s.today_icon.stale),
            ("figure", s.figure.stale),
            ("high-low", s.high_low.stale),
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
        let mut s = shown();
        assert!(s.update(Some(&v)));
        assert!(!s.update(Some(&v)));
        assert_eq!(s.figure.text, "23°");
        assert_eq!(s.high_low.text, "20°/10°");
        assert_eq!(s.rows[2].rest.text, "/13°");
    }

    #[test]
    fn with_no_reading_there_is_no_figure_and_the_high_and_low_set_todays_width() {
        let mut s = shown();
        s.update(at_hour(&forecast(None), 10).as_ref());
        assert_eq!(s.figure.text, "");
        assert_eq!(s.high_low.text, "20°/10°");
        let w = widths(0.0, 140.7, 71.9, 66.1, 86.4);
        let at = layout(SLOT, TODAY_LEFT, MARK, &w);
        assert_eq!(at.today_end, (TODAY_LEFT + w.high_low).round());
    }

    #[test]
    fn a_reading_that_ages_out_changes_only_the_figure() {
        let f = forecast(reading(23, 9 * 3600));
        let mut s = shown();
        s.update(at_hour(&f, 10).as_ref());
        s.settle();
        assert!(s.update(at_hour(&f, 22).as_ref()));
        assert_eq!(stale(&s), ["figure"]);
        assert_eq!(s.figure.text, "");
    }

    #[test]
    fn no_view_clears_everything_once() {
        let f = forecast(reading(23, 9 * 3600));
        let mut s = shown();
        assert!(!s.update(None));
        s.update(at_hour(&f, 10).as_ref());
        assert!(s.update(None));
        assert!(!s.update(None));
        assert!(!s.on);
        let texts = [&s.figure, &s.high_low];
        assert!(texts.iter().all(|t| t.text.is_empty()));
        assert!(s.rows.iter().all(|r| r.weekday.text.is_empty()
            && r.high.text.is_empty()
            && r.rest.text.is_empty()
            && r.icon.condition.is_none()));
        assert_eq!(s.today_icon.condition, None);
    }
}
