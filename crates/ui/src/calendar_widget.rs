//! The calendar widget's texts: what `widgets/calendar.slint` shows now, for each slot that
//! draws one, kept so that a look that changes nothing sets nothing, measures nothing and
//! allocates nothing. Where each part is drawn is `CalendarPlace` of design/tokens.slint.

use std::fmt::Write as _;
use std::rc::Rc;

use localepack::Strings;
use protocol::overview::{BOTTOM_1, BOTTOM_4, MIDDLE_1, MIDDLE_3};
use protocol::{Locale, write_time};
use slint::{ComponentHandle, Model, ModelRc, VecModel};

use crate::App;
use crate::calendar::{self, LINES_MAX, Lead, Line, List, View};
use crate::dashboard::Seen;
use crate::slots::{self, Layout, SLOTS};
use crate::{CalendarDay, CalendarPlace, CalendarRow, CalendarText, Grid, Space};

/// The bytes made at start for a time, a count, a title's and an author's text. A longer text
/// grows a buffer once.
const ROOM: usize = 64;

/// The bytes made at start for what a row's title, a label or a quote holds. The longest quote
/// the built-in English has fits.
const TEXT_ROOM: usize = 256;

/// The most rows a slot holds: a panel keeps a label and a row for each line, and its model
/// has `LINES_MAX` lines.
const ROWS_MAX: usize = LINES_MAX - 1;

/// The widths, in px, of texts in the two styles the widget measures.
pub trait Measure {
    /// The width of `text` in Body, the style of the time column.
    fn body(&self, text: &str) -> f32;
    /// The width of `text` in Body Regular, the style of titles and of the words after them.
    fn body_regular(&self, text: &str) -> f32;
}

impl Measure for App {
    fn body(&self, text: &str) -> f32 {
        self.body_width(text)
    }

    fn body_regular(&self, text: &str) -> f32 {
        self.body_regular_width(text)
    }
}

/// What the calendar widgets show now.
pub struct Shown {
    pack: Option<Strings<'static>>,
    rows: Rows,
    /// The texts of each slot that can hold a calendar.
    panels: [Option<Panel>; SLOTS],
    /// The days of every slot, in the models the app holds.
    days: Days,
    lead: LeadColumn,
    /// Where a time, the words after a title and a count are written before they are compared
    /// with the ones kept.
    lead_text: String,
    until_text: String,
    more_text: String,
    /// What was kept has not reached the app yet.
    dirty: bool,
    /// The models are in the app.
    installed: bool,
}

/// The models of the two days: each has a row for every slot, and the rows of a slot's day
/// are a model of their own.
struct Days {
    today: Rc<VecModel<CalendarDay>>,
    tomorrow: Rc<VecModel<CalendarDay>>,
    today_rows: Rc<VecModel<ModelRc<CalendarRow>>>,
    tomorrow_rows: Rc<VecModel<ModelRc<CalendarRow>>>,
}

impl Days {
    fn new(panels: &[Option<Panel>; SLOTS]) -> Self {
        let each = |pick: fn(&Panel) -> &Rc<VecModel<CalendarRow>>| {
            panels
                .iter()
                .map(|panel| {
                    panel
                        .as_ref()
                        .map_or_else(ModelRc::default, |p| ModelRc::from(pick(p).clone()))
                })
                .collect::<Vec<_>>()
        };
        let blank = || Rc::new(VecModel::from(vec![CalendarDay::default(); SLOTS]));
        Days {
            today: blank(),
            tomorrow: blank(),
            today_rows: Rc::new(VecModel::from(each(|p| &p.today.model))),
            tomorrow_rows: Rc::new(VecModel::from(each(|p| &p.tomorrow.model))),
        }
    }
}

impl Shown {
    /// The widget for a device whose slots hold `rows`, at most [`ROWS_MAX`] each, with the
    /// texts of `pack` where it has them. The texts of every slot that can draw a calendar are
    /// made here, at their cap.
    pub fn with_rows(rows: Rows, pack: Option<Strings<'static>>) -> Self {
        let rows = Rows {
            middle: rows.middle.min(ROWS_MAX),
            bottom: rows.bottom.min(ROWS_MAX),
            ..rows
        };
        let panels: [Option<Panel>; SLOTS] = std::array::from_fn(|slot| {
            let held = rows.of_slot(slot);
            (held > 0 && slots::can_draw(slot, crate::WidgetKind::Calendar))
                .then(|| Panel::new(held, rows.width_of_slot(slot)))
        });
        Shown {
            pack,
            rows,
            days: Days::new(&panels),
            panels,
            lead: LeadColumn::new(),
            lead_text: String::with_capacity(ROOM),
            until_text: String::with_capacity(ROOM),
            more_text: String::with_capacity(ROOM),
            dirty: false,
            installed: false,
        }
    }

    /// [`Self::with_rows`] with the rows the app's slots hold.
    pub fn new(app: &App, pack: Option<Strings<'static>>) -> Self {
        Self::with_rows(Rows::of(app), pack)
    }

    /// Keeps the texts each calendar slot of `layout` shows at `seen.now`, none for a slot with
    /// no calendar to show. Returns whether anything changed. `measure` gives widths: Body for
    /// the time column, which is measured only when the locale's way of writing times is not the
    /// one it was measured for, and Body Regular for a title and the words after it, which are
    /// measured only when they differ from the ones kept. It needs no app, and allocates
    /// nothing when the texts fit the room made at start, the first look included.
    pub fn update(&mut self, seen: &Seen, layout: &Layout, measure: &impl Measure) -> bool {
        let at = seen.state.zip(seen.now.map(|now| now.seconds()));
        let locale = seen.state.and_then(|state| state.locale.as_ref());
        let mut changed = false;
        let mut shown = false;
        for (slot, panel) in self.panels.iter_mut().enumerate() {
            let Some(panel) = panel else { continue };
            let view = at
                .filter(|_| layout.widgets[slot] == crate::WidgetKind::Calendar)
                .and_then(|(state, now)| {
                    let calendar = slots::calendar(state, slot)?;
                    calendar::view(
                        Some(&calendar),
                        &state.context.tz,
                        now,
                        self.pack,
                        self.rows.of_slot(slot),
                        self.rows.quote_rows,
                    )
                });
            shown |= view.is_some();
            let mut writer = Writer {
                locale,
                lead: &mut self.lead_text,
                until: &mut self.until_text,
                more: &mut self.more_text,
                measure,
            };
            changed |= panel.keep(view.as_ref(), &mut writer);
        }
        if shown {
            changed |= self.lead.keep(locale, measure);
        }
        self.dirty |= changed;
        changed
    }

    /// Gives the app the texts `update` kept since the last time. It does nothing when nothing
    /// changed.
    pub fn apply(&mut self, app: &App) {
        let text = app.global::<CalendarText>();
        if !self.installed {
            text.set_today(ModelRc::from(self.days.today.clone()));
            text.set_tomorrow(ModelRc::from(self.days.tomorrow.clone()));
            text.set_today_rows(ModelRc::from(self.days.today_rows.clone()));
            text.set_tomorrow_rows(ModelRc::from(self.days.tomorrow_rows.clone()));
            self.installed = true;
        }
        if !self.dirty {
            return;
        }
        // A new time column moves every title's room.
        let lead = self.lead.stale.then_some(self.lead.width);
        if let Some(width) = lead {
            text.set_lead_width(width);
            self.lead.stale = false;
        }
        let step = self.rows.step;
        for (slot, panel) in self.panels.iter_mut().enumerate() {
            let Some(panel) = panel else { continue };
            let room = panel.width - self.lead.width - step;
            panel
                .today
                .apply(slot, &self.days.today, room, lead.is_some());
            panel
                .tomorrow
                .apply(slot, &self.days.tomorrow, room, lead.is_some());
        }
        self.dirty = false;
    }
}

/// How many rows each kind of slot holds, from its height, and the widths of the rows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rows {
    pub middle: usize,
    pub bottom: usize,
    /// The width, in px, of the rows of a middle slot and of a bottom slot: the slot less the
    /// inset on each side.
    pub middle_width: f32,
    pub bottom_width: f32,
    /// The space, in px, between the time column and a title.
    pub step: f32,
    /// How many rows an empty day's quote and its author take.
    pub quote_rows: usize,
}

impl Rows {
    /// The rows and widths of the app's middle and bottom slots, from its tokens.
    pub fn of(app: &App) -> Rows {
        let (grid, place) = (app.global::<Grid>(), app.global::<CalendarPlace>());
        let rows = |height: f32| {
            usize::try_from(place.invoke_rows(height))
                .unwrap_or(0)
                .min(ROWS_MAX)
        };
        let inset = place.get_inset();
        Rows {
            middle: rows(grid.get_middle_height()),
            bottom: rows(grid.get_bottom_height()),
            middle_width: grid.invoke_span(4) - 2.0 * inset,
            bottom_width: grid.invoke_span(3) - 2.0 * inset,
            step: app.global::<Space>().get_s(),
            quote_rows: usize::try_from(place.get_quote_rows()).unwrap_or(0),
        }
    }

    /// The rows `slot` holds; none for a slot that draws no calendar.
    pub fn of_slot(&self, slot: usize) -> usize {
        if is_middle(slot) {
            self.middle
        } else if is_bottom(slot) {
            self.bottom
        } else {
            0
        }
    }

    /// The width of the rows of `slot`; none for a slot that draws no calendar.
    fn width_of_slot(&self, slot: usize) -> f32 {
        if is_middle(slot) {
            self.middle_width
        } else if is_bottom(slot) {
            self.bottom_width
        } else {
            0.0
        }
    }
}

fn is_middle(slot: usize) -> bool {
    (usize::from(MIDDLE_1.0)..=usize::from(MIDDLE_3.0)).contains(&slot)
}

fn is_bottom(slot: usize) -> bool {
    (usize::from(BOTTOM_1.0)..=usize::from(BOTTOM_4.0)).contains(&slot)
}

/// The text a row's time, the words after its title and a count are written in, and what
/// measures a title and those words.
struct Writer<'a, 'l, M> {
    locale: Option<&'a Locale<'l>>,
    lead: &'a mut String,
    until: &'a mut String,
    more: &'a mut String,
    measure: &'a M,
}

/// The texts of one slot: its two days, made at start for the rows the slot holds.
struct Panel {
    today: Day,
    tomorrow: Day,
    /// The width of the slot's rows, in px.
    width: f32,
}

impl Panel {
    /// A panel for a slot of `rows` rows with `width` px to a row. TOMORROW has two rows fewer
    /// than TODAY at most: TODAY keeps a row, and TOMORROW's label takes one.
    fn new(rows: usize, width: f32) -> Self {
        Panel {
            today: Day::new(rows),
            tomorrow: Day::new(rows.saturating_sub(2)),
            width,
        }
    }

    /// Keeps the days of `view`. Returns whether anything changed.
    fn keep<M: Measure>(
        &mut self,
        view: Option<&View<'_>>,
        writer: &mut Writer<'_, '_, M>,
    ) -> bool {
        let today = view.map(|v| &v.today);
        let tomorrow = view.and_then(|v| v.tomorrow.as_ref());
        self.today.keep(today, writer) | self.tomorrow.keep(tomorrow, writer)
    }
}

/// One day's texts and rows. Its rows are a model made at start with a row for each the day can
/// hold, blank after the ones the day has: a model that gains and loses rows makes Slint redraw
/// far more than the rows.
struct Day {
    shown: bool,
    label: String,
    /// The "+N more" line, which a day has or not.
    more: Maybe,
    /// An empty day's quote and its author.
    quote: Maybe,
    rows: Vec<Row>,
    /// How many of `rows` the day has.
    len: usize,
    /// How many rows at the start of the model hold a row of the day; the rest are blank.
    given: usize,
    /// The day's texts, not its rows, have not been given to the model yet.
    stale: bool,
    model: Rc<VecModel<CalendarRow>>,
}

impl Day {
    fn new(rows: usize) -> Self {
        Day {
            shown: false,
            label: String::with_capacity(ROOM),
            more: Maybe::new(),
            quote: Maybe::new(),
            rows: (0..rows).map(|_| Row::new()).collect(),
            len: 0,
            stale: false,
            model: Rc::new(VecModel::from(vec![CalendarRow::default(); rows])),
            given: 0,
        }
    }

    /// Keeps `list`, or nothing for a day with none. Returns whether anything changed.
    fn keep<M: Measure>(
        &mut self,
        list: Option<&List<'_>>,
        writer: &mut Writer<'_, '_, M>,
    ) -> bool {
        let mut changed = false;
        let mut len = 0;
        let mut has_more = false;
        let mut quote = None;
        for line in list.into_iter().flat_map(List::lines) {
            match line {
                Line::Event(row) => {
                    writer.lead.clear();
                    writer.until.clear();
                    // Writing to a String cannot fail.
                    match row.lead {
                        Lead::None => {}
                        Lead::Start(m) => {
                            let _ = write_time(writer.lead, writer.locale, m, None);
                        }
                        Lead::Until(m) => {
                            writer.until.push(' ');
                            for (i, part) in row.until.split("{}").enumerate() {
                                if i > 0 {
                                    let _ = write_time(writer.until, writer.locale, m, None);
                                }
                                writer.until.push_str(part);
                            }
                        }
                    }
                    if let Some(kept) = self.rows.get_mut(len) {
                        changed |= kept.keep(writer.lead, row.title, writer.until, writer.measure);
                        len += 1;
                    }
                }
                Line::More(count) => {
                    writer.more.clear();
                    let _ = write!(writer.more, "{count}");
                    has_more = true;
                }
                Line::Quote(q) => quote = Some((q.text, q.author)),
            }
        }
        let label = list.map_or("", |list| list.label);
        let more = has_more.then_some((writer.more.as_str(), ""));
        let shown = self.shown != list.is_some();
        let label_changed = self.label != label;
        if shown {
            self.shown = list.is_some();
        }
        if label_changed {
            set(&mut self.label, label);
        }
        let texts = self.more.keep(more) | self.quote.keep(quote);
        if shown || label_changed || texts {
            self.stale = true;
            changed = true;
        }
        if self.len != len {
            self.len = len;
            self.stale = true;
            changed = true;
        }
        changed
    }

    /// Gives the models what was kept since the last time: the day's row of `days` and its
    /// rows. `room` is what a title has, in px; every row is given again when `relaid`, the time
    /// column having moved the room.
    fn apply(&mut self, slot: usize, days: &VecModel<CalendarDay>, room: f32, relaid: bool) {
        if self.stale {
            days.set_row_data(slot, self.slint());
            self.stale = false;
        }
        for (at, row) in self.rows.iter_mut().enumerate() {
            if at < self.len {
                if row.stale || relaid || at >= self.given {
                    self.model.set_row_data(at, row.slint(room));
                    row.stale = false;
                }
            } else if at < self.given {
                self.model.set_row_data(at, CalendarRow::default());
            }
        }
        self.given = self.len;
    }

    fn slint(&self) -> CalendarDay {
        CalendarDay {
            shown: self.shown,
            rows: self.len as i32,
            label: self.label.as_str().into(),
            more: self.more.text.as_str().into(),
            more_shown: self.more.on,
            quote: self.quote.text.as_str().into(),
            author: self.quote.author.as_str().into(),
            quote_shown: self.quote.on,
        }
    }
}

/// Writes `new` into `kept`, in the room it has.
fn set(kept: &mut String, new: &str) {
    kept.clear();
    kept.push_str(new);
}

/// A text and an author that a day has or not, kept in the room made at start.
struct Maybe {
    on: bool,
    text: String,
    author: String,
}

impl Maybe {
    fn new() -> Self {
        Maybe {
            on: false,
            text: String::with_capacity(TEXT_ROOM),
            author: String::with_capacity(ROOM),
        }
    }

    /// Keeps `new`, none for a text the day does not have. Returns whether it changed.
    fn keep(&mut self, new: Option<(&str, &str)>) -> bool {
        let (text, author) = new.unwrap_or(("", ""));
        if self.on == new.is_some() && self.text == text && self.author == author {
            return false;
        }
        self.on = new.is_some();
        set(&mut self.text, text);
        set(&mut self.author, author);
        true
    }
}

/// An event's row kept, with the widths of its title and the words after it, which are
/// measured when the texts change and not again.
struct Row {
    lead: String,
    title: String,
    suffix: String,
    title_width: f32,
    suffix_width: f32,
    /// The model has not been given this row yet.
    stale: bool,
}

impl Row {
    fn new() -> Self {
        Row {
            lead: String::with_capacity(ROOM),
            title: String::with_capacity(TEXT_ROOM),
            suffix: String::with_capacity(ROOM),
            title_width: 0.0,
            suffix_width: 0.0,
            stale: false,
        }
    }

    /// Keeps the row if it differs from the row kept, measuring the texts that changed. Returns
    /// whether it did.
    fn keep(&mut self, lead: &str, title: &str, suffix: &str, measure: &impl Measure) -> bool {
        let mut changed = false;
        if self.lead != lead {
            set(&mut self.lead, lead);
            changed = true;
        }
        if self.title != title {
            set(&mut self.title, title);
            self.title_width = measure.body_regular(title);
            changed = true;
        }
        if self.suffix != suffix {
            set(&mut self.suffix, suffix);
            self.suffix_width = if suffix.is_empty() {
                0.0
            } else {
                measure.body_regular(suffix)
            };
            changed = true;
        }
        self.stale |= changed;
        changed
    }

    /// The row for a title with `room` px to its right edge. A title is cut short with an
    /// ellipsis only when it is wider than the room, which for a row with words after it is
    /// what the words leave. The box of a title that has words after it is as wide as the title,
    /// or as the room when that is less, so the words follow it closely and whole. A box is a
    /// whole number of pixels.
    fn slint(&self, room: f32) -> CalendarRow {
        let suffix = self.suffix_width.ceil();
        let title_room = if self.suffix.is_empty() {
            room
        } else {
            room - suffix
        }
        .max(0.0);
        let title_width = if self.suffix.is_empty() {
            title_room
        } else {
            self.title_width.ceil().min(title_room)
        };
        CalendarRow {
            lead: self.lead.as_str().into(),
            title: self.title.as_str().into(),
            suffix: self.suffix.as_str().into(),
            title_width,
            elide: self.title_width > title_room,
        }
    }
}

/// The width of the time column, measured for the way the locale writes times.
struct LeadColumn {
    /// What the width was measured for: the patterns, the periods and the digits.
    key: String,
    scratch: String,
    width: f32,
    /// The app has not been given this width yet.
    stale: bool,
}

impl LeadColumn {
    fn new() -> Self {
        LeadColumn {
            key: String::with_capacity(ROOM * 2),
            scratch: String::with_capacity(ROOM * 2),
            width: 0.0,
            stale: false,
        }
    }

    /// Measures the column again if `locale` writes times differently from the one measured
    /// last. Returns whether the width changed.
    fn keep(&mut self, locale: Option<&Locale<'_>>, measure: &impl Measure) -> bool {
        let mut key = std::mem::take(&mut self.scratch);
        write_key(&mut key, locale);
        if key == self.key && self.width > 0.0 {
            self.scratch = key;
            return false;
        }
        let width = widest_lead(locale, &|text| measure.body(text));
        std::mem::swap(&mut self.key, &mut key);
        self.scratch = key;
        let changed = width != self.width;
        self.width = width;
        self.stale |= changed;
        changed
    }
}

/// What makes a locale write times as it does.
fn write_key(out: &mut String, locale: Option<&Locale<'_>>) {
    out.clear();
    let Some(locale) = locale else { return };
    let _ = write!(out, "{}|", locale.time.pattern);
    for period in locale.time.periods.iter() {
        let _ = write!(out, "{}={};", period.from, period.label);
    }
    for digit in locale.digits.iter().flatten() {
        let _ = write!(out, "{digit},");
    }
}

/// The bytes of the buffer a time is measured in. A time that does not fit is measured cut
/// short.
const TIME_ROOM: usize = 128;

/// How many of the widest minutes, and of the widest hours, are measured whole.
const CANDIDATES: usize = 3;

/// What is added to the widest time measured, in px, for the kerning of the times that are not
/// measured. Whole, so that a width that is a whole number of pixels stays one.
const KERNING_MARGIN: f32 = 2.0;

/// How far above a whole number a width may be and still round down to it: the two platforms
/// that measure it differ by less than this.
const ROUNDING_TOLERANCE: f32 = 0.01;

/// The width, in px, of the widest time `locale` writes in Body, up to a whole pixel. Nothing
/// is allocated.
///
/// The digits' advances pick the widest minutes and the widest hours. Those few times are
/// measured whole, so the kerning between their characters is in the width, and so is the
/// start of each period, so every label is in one. The rest of the times, which differ from
/// these only by kerning, are covered by a margin.
fn widest_lead(locale: Option<&Locale<'_>>, measure: &impl Fn(&str) -> f32) -> f32 {
    let digits: [&str; 10] =
        std::array::from_fn(|d| match locale.and_then(|l| l.digits.as_ref()) {
            Some(set) => set[d],
            None => ASCII_DIGITS[d],
        });
    let advances: [f32; 10] = std::array::from_fn(|d| measure(digits[d]));
    // The advances of the digits a text holds.
    let digits_width = |text: &str| -> f32 {
        (0..10)
            .map(|d| advances[d] * text.matches(digits[d]).count() as f32)
            .sum()
    };
    let mut text = Text::new();
    let minutes = widest_by(60, |m| digits_width(lead_text(&mut text, locale, m)));
    let hours = widest_by(24, |h| {
        digits_width(lead_text(&mut text, locale, h * 60 + minutes[0]))
    });
    let mut widest = 0.0f32;
    for hour in hours {
        widest = widest.max(measure(lead_text(
            &mut text,
            locale,
            hour * 60 + minutes[0],
        )));
    }
    for minute in minutes {
        widest = widest.max(measure(lead_text(
            &mut text,
            locale,
            hours[0] * 60 + minute,
        )));
    }
    for period in locale.into_iter().flat_map(|l| l.time.periods.iter()) {
        widest = widest.max(measure(lead_text(&mut text, locale, period.from)));
        widest = widest.max(measure(lead_text(
            &mut text,
            locale,
            period.from / 60 * 60 + 59,
        )));
    }
    (widest + KERNING_MARGIN - ROUNDING_TOLERANCE).ceil()
}

/// Writes into `text` the time at `minute` of the day and gives it back. A time too long for the buffer is cut short.
fn lead_text<'t>(text: &'t mut Text, locale: Option<&Locale<'_>>, minute: u16) -> &'t str {
    text.clear();
    let _ = write_time(text, locale, minute % (24 * 60), None);
    text.as_str()
}

const ASCII_DIGITS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];

/// The `CANDIDATES` values below `count` with the greatest `score`, the greatest first; of
/// equal scores the later is first. Nothing is allocated.
fn widest_by(count: u16, mut score: impl FnMut(u16) -> f32) -> [u16; CANDIDATES] {
    let mut best = [(f32::NEG_INFINITY, 0u16); CANDIDATES];
    for value in 0..count {
        let entry = (score(value), value);
        if let Some(at) = best.iter().position(|(s, _)| entry.0 >= *s) {
            best[at..].rotate_right(1);
            best[at] = entry;
        }
    }
    best.map(|(_, value)| value)
}

/// A string on the stack, made to write a time into.
struct Text {
    bytes: [u8; TIME_ROOM],
    len: usize,
}

impl Text {
    fn new() -> Self {
        Text {
            bytes: [0; TIME_ROOM],
            len: 0,
        }
    }

    fn clear(&mut self) {
        self.len = 0;
    }

    fn as_str(&self) -> &str {
        // Only whole characters are written, so the bytes are UTF-8.
        std::str::from_utf8(&self.bytes[..self.len]).unwrap_or("")
    }
}

impl std::fmt::Write for Text {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        let end = self.len + text.len();
        let room = self.bytes.get_mut(self.len..end).ok_or(std::fmt::Error)?;
        room.copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use protocol::{DashState, UtcMillis};

    use super::*;
    use crate::dashboard::sample_state;

    const ROWS: Rows = Rows {
        middle: 13,
        bottom: 2,
        middle_width: 544.0,
        bottom_width: 388.0,
        step: 16.0,
        quote_rows: 5,
    };

    /// Ten pixels for each character.
    fn by_chars(text: &str) -> f32 {
        10.0 * text.chars().count() as f32
    }

    /// Measures by characters and counts the measures.
    #[derive(Default)]
    struct Chars {
        body: Cell<usize>,
        regular: Cell<usize>,
    }

    impl Chars {
        fn count(&self) -> usize {
            self.body.get() + self.regular.get()
        }
    }

    impl Measure for Chars {
        fn body(&self, text: &str) -> f32 {
            self.body.set(self.body.get() + 1);
            by_chars(text)
        }

        fn body_regular(&self, text: &str) -> f32 {
            self.regular.set(self.regular.get() + 1);
            by_chars(text)
        }
    }

    fn seen_at<'a>(state: &'a DashState<'a>, minutes: i64) -> Seen<'a> {
        Seen {
            state: Some(state),
            now: Some(UtcMillis(minutes * 60_000)),
            offline: false,
            updating: false,
        }
    }

    /// The texts kept for `slot`, one per line as `label |text`, `event lead|title+words`,
    /// `more |text` or `quote |text`, with `+` before the label of TOMORROW.
    fn lines(shown: &Shown, slot: usize) -> Vec<String> {
        let panel = shown.panels[slot].as_ref().expect("a calendar slot");
        let mut lines = Vec::new();
        for (day, gap) in [(&panel.today, ""), (&panel.tomorrow, "+")] {
            if !day.shown {
                continue;
            }
            lines.push(format!("{gap}label |{}", day.label));
            for row in &day.rows[..day.len] {
                lines.push(format!("event {}|{}{}", row.lead, row.title, row.suffix));
            }
            if day.more.on {
                lines.push(format!("more |{}", day.more.text));
            }
            if day.quote.on {
                lines.push(format!("quote |{}", day.quote.text));
            }
        }
        lines
    }

    fn shown_at(state: &DashState<'_>, minutes: i64) -> Shown {
        let mut shown = Shown::with_rows(ROWS, None);
        let layout = Layout::of(Some(state));
        assert!(shown.update(&seen_at(state, minutes), &layout, &Chars::default()));
        shown
    }

    /// A row of `title` and `suffix` kept with `by_chars` widths.
    fn row_of(title: &str, suffix: &str) -> Row {
        let mut row = Row::new();
        row.keep("", title, suffix, &Chars::default());
        row
    }

    #[test]
    fn a_title_that_fits_has_no_ellipsis_and_one_too_long_has() {
        // Ten characters are 100 px.
        let fits = row_of("0123456789", "").slint(100.0);
        assert!(!fits.elide);
        assert_eq!(fits.title_width, 100.0);
        let long = row_of("0123456789a", "").slint(100.0);
        assert!(long.elide);
        assert_eq!(long.title_width, 100.0);
    }

    #[test]
    fn a_title_before_words_has_its_own_width_and_gives_way_to_them() {
        // " until 1pm" is 100 px.
        let words = " until 1pm";
        let short = row_of("Shift", words).slint(300.0);
        assert!(!short.elide);
        assert_eq!(short.title_width, 50.0);
        let exact = row_of("0123456789012345", words).slint(260.0);
        assert!(!exact.elide);
        assert_eq!(exact.title_width, 160.0);
        // Only 160 px are left for the title.
        let long = row_of("01234567890123456", words).slint(260.0);
        assert!(long.elide);
        assert_eq!(long.title_width, 160.0);
        // The words are at the end of the box, so they start where the title's box ends.
        assert_eq!(long.suffix, words);
    }

    #[test]
    fn a_row_keeps_its_widths_until_its_texts_change() {
        let measure = Chars::default();
        let mut row = Row::new();
        assert!(row.keep("", "Shift", " until 1pm", &measure));
        assert_eq!(measure.regular.get(), 2);
        assert!(!row.keep("", "Shift", " until 1pm", &measure));
        assert!(row.keep("9:00", "Shift", " until 1pm", &measure));
        assert_eq!(measure.regular.get(), 2);
        assert!(row.keep("9:00", "Shift", "", &measure));
        assert_eq!(measure.regular.get(), 2);
    }

    #[test]
    fn a_slot_holds_the_rows_its_band_gives() {
        let of = |slot| ROWS.of_slot(slot);
        assert_eq!([of(0), of(1)], [0, 0]);
        assert_eq!([of(2), of(3), of(4)], [13, 13, 13]);
        assert_eq!([of(5), of(6), of(7), of(8)], [2, 2, 2, 2]);
        assert_eq!(of(9), 0);
    }

    #[test]
    fn the_lines_are_the_days_labels_and_rows_with_a_gap_before_tomorrow() {
        let state = sample_state();
        let shown = shown_at(&state, 9 * 60 + 41);
        assert_eq!(
            lines(&shown, 2),
            [
                "label |Today",
                "event |Garden club",
                "event 8:30 am|Standup",
                "event 10:15 am|Dentist",
                "event 12:45 pm|Lunch with Marta",
                "event 2:30 pm|Coffee with Jo",
                "event 4:30 pm|Parent evening",
                "event 10:00 pm|Night shift",
                "+label |Tomorrow",
                "event |Ines visiting",
                "event |Night shift until 10:30 am",
                "event 9:00 am|Design review",
                "event 6:30 pm|Dinner at Marta's",
            ]
        );
    }

    #[test]
    fn an_event_that_began_earlier_has_no_time_and_the_words_after_its_title() {
        let mut state = sample_state();
        let shown = shown_at(&state, 9 * 60 + 41);
        let panel = shown.panels[2].as_ref().expect("a calendar slot");
        let kept = &panel.tomorrow.rows[1];
        assert_eq!(
            (
                kept.lead.as_str(),
                kept.title.as_str(),
                kept.suffix.as_str()
            ),
            ("", "Night shift", " until 10:30 am")
        );
        // A 24-hour home writes the time its way.
        state.locale = Some(protocol::Locale::FALLBACK);
        let shown = shown_at(&state, 9 * 60 + 41);
        assert_eq!(lines(&shown, 2)[10], "event |Night shift until 10:30");
    }

    #[test]
    fn a_slot_that_draws_no_calendar_keeps_nothing() {
        let state = sample_state();
        let shown = shown_at(&state, 9 * 60 + 41);
        for slot in [0, 1, 3, 4, 5, 8] {
            let kept = shown.panels[slot]
                .as_ref()
                .map_or(0, |_| lines(&shown, slot).len());
            assert_eq!(kept, 0, "slot {slot}");
        }
        assert!(shown.panels[0].is_none() && shown.panels[1].is_none());
    }

    #[test]
    fn the_same_state_again_changes_nothing_and_measures_nothing() {
        let state = sample_state();
        let measure = Chars::default();
        let mut shown = Shown::with_rows(ROWS, None);
        let layout = Layout::of(Some(&state));
        let seen = seen_at(&state, 9 * 60 + 41);
        assert!(shown.update(&seen, &layout, &measure));
        let first = (measure.body.get(), measure.regular.get());
        assert!(first.0 > 0 && first.1 > 0);
        assert!(!shown.update(&seen_at(&state, 9 * 60 + 42), &layout, &measure));
        assert_eq!((measure.body.get(), measure.regular.get()), first);
        // Showing it again for a page turn measures nothing either.
        assert!(!shown.update(&seen, &layout, &measure));
        assert_eq!(measure.count(), first.0 + first.1);
    }

    #[test]
    fn the_time_column_is_measured_again_for_a_locale_that_writes_times_otherwise() {
        let mut state = sample_state();
        let measure = Chars::default();
        let mut shown = Shown::with_rows(ROWS, None);
        let layout = Layout::of(Some(&state));
        shown.update(&seen_at(&state, 9 * 60 + 41), &layout, &measure);
        let (first, width) = (measure.body.get(), shown.lead.width);
        // A 24-hour home writes shorter times.
        state.locale = Some(protocol::Locale::FALLBACK);
        let layout = Layout::of(Some(&state));
        assert!(shown.update(&seen_at(&state, 9 * 60 + 41), &layout, &measure));
        assert!(measure.body.get() > first);
        assert!(shown.lead.width < width);
    }

    #[test]
    fn the_widest_time_has_the_widest_hour_and_the_longest_label() {
        let state = sample_state();
        let locale = state.locale.as_ref();
        // "12:45 pm" and "10:45 pm" are the longest the 12-hour home writes: eight characters.
        assert_eq!(widest_lead(locale, &by_chars), 80.0 + KERNING_MARGIN);
        // The 24-hour fallback writes five.
        assert_eq!(widest_lead(None, &by_chars), 50.0 + KERNING_MARGIN);
    }

    #[test]
    fn the_widest_minutes_are_found_by_the_digits_advances() {
        // Zeros are wide, so 00 is the widest minute and 00:00 the widest time.
        let measure = |text: &str| {
            text.chars()
                .map(|c| if c == '0' { 20.0 } else { 10.0 })
                .sum::<f32>()
        };
        // Four zeros are 80 and the colon 10.
        assert_eq!(widest_lead(None, &measure), 90.0 + KERNING_MARGIN);
    }

    #[test]
    fn no_time_is_wider_than_the_column_whatever_the_kerning_between_its_digits() {
        // Every digit is 10 wide, and 4 and 7 kern to 2 wider than they are: the digits' advances
        // do not find 09:47-like minutes, and the margin covers them.
        let measure = |text: &str| {
            10.0 * text.chars().count() as f32 + if text.contains("47") { 2.0 } else { 0.0 }
        };
        let state = sample_state();
        for locale in [None, state.locale.as_ref()] {
            let column = widest_lead(locale, &measure);
            let mut text = Text::new();
            let widest = (0..24 * 60)
                .map(|minute| measure(lead_text(&mut text, locale, minute)))
                .fold(0.0, f32::max);
            assert!(column >= widest && column < widest + 1.0 + KERNING_MARGIN);
        }
    }

    #[test]
    fn a_width_that_is_a_whole_number_of_pixels_rounds_the_same_either_side_of_it() {
        let wide = |extra: f32| move |text: &str| 10.0 * text.chars().count() as f32 + extra;
        let whole = widest_lead(None, &wide(0.0));
        assert_eq!(widest_lead(None, &wide(0.001)), whole);
        assert_eq!(widest_lead(None, &wide(-0.001)), whole);
    }

    #[test]
    fn the_column_is_measured_by_a_few_texts() {
        let measured = Cell::new(0);
        let measure = |text: &str| {
            measured.set(measured.get() + 1);
            by_chars(text)
        };
        let state = sample_state();
        widest_lead(state.locale.as_ref(), &measure);
        assert!(measured.get() < 30, "{} measures", measured.get());
    }

    #[test]
    fn a_state_with_no_calendar_in_a_slot_clears_its_lines() {
        let mut state = sample_state();
        let mut shown = shown_at(&state, 9 * 60 + 41);
        assert!(!lines(&shown, 2).is_empty());
        state.slots = Vec::new().into();
        let layout = Layout::of(Some(&state));
        assert!(shown.update(&seen_at(&state, 9 * 60 + 41), &layout, &Chars::default()));
        assert!(lines(&shown, 2).is_empty());
    }
}
