//! The calendar widget's lines: what `widgets/calendar.slint` shows now, for each slot that
//! draws one, kept so that a look that changes nothing sets nothing and allocates nothing. Where
//! each part is drawn is `CalendarPlace` of design/tokens.slint.

use std::fmt::Write as _;
use std::rc::Rc;

use localepack::Strings;
use protocol::overview::{BOTTOM_1, BOTTOM_4, MIDDLE_1, MIDDLE_3};
use protocol::{DashState, Locale, UtcSeconds, write_time};
use slint::{ComponentHandle, Model, ModelRc, VecModel};

use crate::App;
use crate::calendar::{self, LINES_MAX, Lead, Line, List, View};
use crate::dashboard::Seen;
use crate::slots::{self, Layout, SLOTS};
use crate::{CalendarKind, CalendarLine, CalendarPlace, CalendarText, Grid};

/// The bytes made at start for a time, a count, a title's and an author's text. A longer text
/// grows a buffer once.
const ROOM: usize = 64;

/// The bytes made at start for what a line's text holds: a title, a label or a quote. The
/// longest quote the built-in English has fits.
const TEXT_ROOM: usize = 256;

/// The most rows a slot holds: a panel keeps a line for its label and each row, and its model
/// has `LINES_MAX` lines.
const ROWS_MAX: usize = LINES_MAX - 1;

/// What the calendar widgets show now.
pub struct Shown {
    pack: Option<Strings<'static>>,
    rows: Rows,
    /// The lines of each slot that can hold a calendar.
    panels: [Option<Panel>; SLOTS],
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

impl Shown {
    /// The widget for a device whose slots hold `rows`, at most [`ROWS_MAX`] each, with the
    /// texts of `pack` where it has them. The lines of every slot that can draw a calendar are
    /// made here, at their cap.
    pub fn with_rows(rows: Rows, pack: Option<Strings<'static>>) -> Self {
        let rows = Rows {
            middle: rows.middle.min(ROWS_MAX),
            bottom: rows.bottom.min(ROWS_MAX),
        };
        Shown {
            pack,
            rows,
            panels: std::array::from_fn(|slot| {
                let rows = rows.of_slot(slot);
                (rows > 0 && slots::can_draw(slot, crate::WidgetKind::Calendar))
                    .then(|| Panel::new(rows))
            }),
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

    /// Measures the time column for the locale of `state`, so that a later [`Self::update`] for
    /// the same locale measures nothing. `measure` is the one `update` takes.
    pub fn measure_lead(&mut self, state: Option<&DashState<'_>>, measure: impl Fn(&str) -> f32) {
        let locale = state.and_then(|state| state.locale.as_ref());
        self.dirty |= self.lead.keep(locale, &measure);
    }

    /// Keeps the lines each calendar slot of `layout` shows at `seen.now`, none for a slot with
    /// no calendar to show. Returns whether anything changed. `measure` gives the width, in px,
    /// of a text in Body; it is called only when the locale's way of writing times
    /// is not the one the time column was measured for. It needs no app, and allocates nothing
    /// when the texts fit the room made at start, the first look included.
    pub fn update(&mut self, seen: &Seen, layout: &Layout, measure: impl Fn(&str) -> f32) -> bool {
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
                    )
                });
            shown |= view.is_some();
            let mut writer = Writer {
                locale,
                lead: &mut self.lead_text,
                until: &mut self.until_text,
                more: &mut self.more_text,
            };
            changed |= panel.keep(view.as_ref(), &mut writer);
        }
        if shown {
            changed |= self.lead.keep(locale, &measure);
        }
        self.dirty |= changed;
        changed
    }

    /// When the lines next change by themselves after `seen.now`, over every calendar slot;
    /// none when no slot has a calendar to show.
    pub fn changes_at(&self, seen: &Seen) -> Option<UtcSeconds> {
        let state = seen.state?;
        let now = seen.now?.seconds();
        (0..SLOTS)
            .filter(|&slot| self.panels[slot].is_some())
            .filter_map(|slot| {
                let calendar = slots::calendar(state, slot)?;
                calendar::changes_at(
                    Some(&calendar),
                    &state.context.tz,
                    now,
                    self.rows.of_slot(slot),
                )
            })
            .min()
    }

    /// Gives the app the lines `update` kept since the last time. It does nothing when nothing
    /// changed.
    pub fn apply(&mut self, app: &App) {
        let text = app.global::<CalendarText>();
        if !self.installed {
            let models: Vec<ModelRc<CalendarLine>> = self
                .panels
                .iter()
                .map(|panel| panel.as_ref().map_or_else(ModelRc::default, Panel::model))
                .collect();
            text.set_slots(ModelRc::new(VecModel::from(models)));
            self.installed = true;
        }
        if !self.dirty {
            return;
        }
        if self.lead.stale {
            text.set_lead_width(self.lead.width);
            self.lead.stale = false;
        }
        for panel in self.panels.iter_mut().flatten() {
            panel.apply();
        }
        self.dirty = false;
    }
}

/// How many rows each kind of slot holds, from its height.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rows {
    pub middle: usize,
    pub bottom: usize,
}

impl Rows {
    /// The rows the app's middle and bottom slots hold, from its tokens.
    pub fn of(app: &App) -> Rows {
        let (grid, place) = (app.global::<Grid>(), app.global::<CalendarPlace>());
        let rows = |height: f32| {
            usize::try_from(place.invoke_rows(height))
                .unwrap_or(0)
                .min(ROWS_MAX)
        };
        Rows {
            middle: rows(grid.get_middle_height()),
            bottom: rows(grid.get_bottom_height()),
        }
    }

    /// The rows `slot` holds; none for a slot that draws no calendar.
    pub fn of_slot(&self, slot: usize) -> usize {
        let range = |first: protocol::SlotId, last: protocol::SlotId| {
            usize::from(first.0)..=usize::from(last.0)
        };
        if range(MIDDLE_1, MIDDLE_3).contains(&slot) {
            self.middle
        } else if range(BOTTOM_1, BOTTOM_4).contains(&slot) {
            self.bottom
        } else {
            0
        }
    }
}

/// The text a line's lead, the words after its title and a count are written in.
struct Writer<'a, 'l> {
    locale: Option<&'a Locale<'l>>,
    lead: &'a mut String,
    until: &'a mut String,
    more: &'a mut String,
}

/// The lines of one slot: a model made at start with a row for each line it can hold.
struct Panel {
    model: Rc<VecModel<CalendarLine>>,
    kept: Vec<Kept>,
}

impl Panel {
    /// A panel for a slot of `rows` rows: its model has a row for each line a list can hold,
    /// and a line is kept for each the slot can show, its two labels sharing the rows.
    fn new(rows: usize) -> Self {
        Panel {
            model: Rc::new(VecModel::from(vec![CalendarLine::default(); LINES_MAX])),
            kept: (0..=rows).map(|_| Kept::new()).collect(),
        }
    }

    fn model(&self) -> ModelRc<CalendarLine> {
        ModelRc::from(self.model.clone())
    }

    /// Keeps the lines of `view`: TODAY and its lines, then TOMORROW and its lines. Lines past
    /// the last kept are cleared. Returns whether anything changed.
    fn keep(&mut self, view: Option<&View<'_>>, writer: &mut Writer<'_, '_>) -> bool {
        let mut at = 0;
        let mut changed = false;
        let lists = view.into_iter().flat_map(|v| {
            // TOMORROW is set apart.
            [(Some(&v.today), false), (v.tomorrow.as_ref(), true)]
        });
        for (list, gap) in lists {
            let Some(list) = list else { continue };
            changed |= self.keep_list(list, gap, &mut at, writer);
        }
        for kept in self.kept.iter_mut().skip(at) {
            changed |= kept.keep(&LineText::NONE);
        }
        changed
    }

    /// Keeps `list` from line `at`, which moves past it. `gap` is whether the space before
    /// TOMORROW goes above its label.
    fn keep_list(
        &mut self,
        list: &List<'_>,
        gap: bool,
        at: &mut usize,
        writer: &mut Writer<'_, '_>,
    ) -> bool {
        let mut changed = false;
        let mut put = |line: LineText<'_>, at: &mut usize| {
            if let Some(kept) = self.kept.get_mut(*at) {
                changed |= kept.keep(&line);
                *at += 1;
            }
        };
        put(
            LineText {
                kind: CalendarKind::Label,
                text: list.label,
                gap,
                ..LineText::NONE
            },
            at,
        );
        for line in list.lines() {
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
                    put(
                        LineText {
                            kind: CalendarKind::Event,
                            lead: writer.lead,
                            text: row.title,
                            suffix: writer.until,
                            ..LineText::NONE
                        },
                        at,
                    );
                }
                Line::More(more) => {
                    writer.more.clear();
                    let _ = write!(writer.more, "{more}");
                    put(
                        LineText {
                            kind: CalendarKind::More,
                            text: writer.more,
                            ..LineText::NONE
                        },
                        at,
                    );
                }
                Line::Quote(quote) => put(
                    LineText {
                        kind: CalendarKind::Quote,
                        text: quote.text,
                        author: quote.author,
                        ..LineText::NONE
                    },
                    at,
                ),
            }
        }
        changed
    }

    /// Gives the model the lines kept since the last time.
    fn apply(&mut self) {
        for (row, kept) in self.kept.iter_mut().enumerate() {
            if kept.stale {
                self.model.set_row_data(row, kept.slint());
                kept.stale = false;
            }
        }
    }
}

/// What a line says, to compare with the line kept.
struct LineText<'a> {
    kind: CalendarKind,
    lead: &'a str,
    text: &'a str,
    suffix: &'a str,
    author: &'a str,
    gap: bool,
}

impl LineText<'_> {
    /// A line with nothing in it.
    const NONE: LineText<'static> = LineText {
        kind: CalendarKind::None,
        lead: "",
        text: "",
        suffix: "",
        author: "",
        gap: false,
    };
}

/// A line kept.
struct Kept {
    kind: CalendarKind,
    lead: String,
    text: String,
    suffix: String,
    author: String,
    gap: bool,
    /// The model has not been given this line yet.
    stale: bool,
}

impl Kept {
    fn new() -> Self {
        Kept {
            kind: CalendarKind::None,
            lead: String::with_capacity(ROOM),
            text: String::with_capacity(TEXT_ROOM),
            suffix: String::with_capacity(ROOM),
            author: String::with_capacity(ROOM),
            gap: false,
            stale: false,
        }
    }

    /// Keeps `line` if it differs from the line kept. Returns whether it did.
    fn keep(&mut self, line: &LineText<'_>) -> bool {
        let same = self.kind == line.kind
            && self.lead == line.lead
            && self.text == line.text
            && self.suffix == line.suffix
            && self.author == line.author
            && self.gap == line.gap;
        if same {
            return false;
        }
        self.kind = line.kind;
        self.gap = line.gap;
        for (kept, new) in [
            (&mut self.lead, line.lead),
            (&mut self.text, line.text),
            (&mut self.suffix, line.suffix),
            (&mut self.author, line.author),
        ] {
            kept.clear();
            kept.push_str(new);
        }
        self.stale = true;
        true
    }

    fn slint(&self) -> CalendarLine {
        CalendarLine {
            kind: self.kind,
            lead: self.lead.as_str().into(),
            text: self.text.as_str().into(),
            suffix: self.suffix.as_str().into(),
            author: self.author.as_str().into(),
            gap: self.gap,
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
    fn keep(&mut self, locale: Option<&Locale<'_>>, measure: &impl Fn(&str) -> f32) -> bool {
        let mut key = std::mem::take(&mut self.scratch);
        write_key(&mut key, locale);
        if key == self.key && self.width > 0.0 {
            self.scratch = key;
            return false;
        }
        let width = widest_lead(locale, measure);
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

    use protocol::UtcMillis;

    use super::*;
    use crate::dashboard::{next_change, sample_state};

    const ROWS: Rows = Rows {
        middle: 13,
        bottom: 2,
    };

    /// Ten pixels for each character.
    fn by_chars(text: &str) -> f32 {
        10.0 * text.chars().count() as f32
    }

    fn seen_at<'a>(state: &'a DashState<'a>, minutes: i64) -> Seen<'a> {
        Seen {
            state: Some(state),
            now: Some(UtcMillis(minutes * 60_000)),
            offline: false,
            updating: false,
        }
    }

    /// The text of each line kept for `slot`, as `kind lead|text`, with `+` before it for a gap
    /// and the words after a title following it.
    fn lines(shown: &Shown, slot: usize) -> Vec<String> {
        let panel = shown.panels[slot].as_ref().expect("a calendar slot");
        panel
            .kept
            .iter()
            .filter(|k| k.kind != CalendarKind::None)
            .map(|k| {
                let kind = format!("{:?}", k.kind).to_lowercase();
                let gap = if k.gap { "+" } else { "" };
                format!("{gap}{kind} {}|{}{}", k.lead, k.text, k.suffix)
            })
            .collect()
    }

    fn shown_at(state: &DashState<'_>, minutes: i64) -> Shown {
        let mut shown = Shown::with_rows(ROWS, None);
        let layout = Layout::of(Some(state));
        assert!(shown.update(&seen_at(state, minutes), &layout, by_chars));
        shown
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
        let kept = &panel.kept[10];
        assert_eq!(
            (kept.lead.as_str(), kept.text.as_str(), kept.suffix.as_str()),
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
            let kept = shown.panels[slot].as_ref().map_or(0, |p| {
                p.kept
                    .iter()
                    .filter(|k| k.kind != CalendarKind::None)
                    .count()
            });
            assert_eq!(kept, 0, "slot {slot}");
        }
        assert!(shown.panels[0].is_none() && shown.panels[1].is_none());
    }

    #[test]
    fn the_same_state_again_changes_nothing_and_measures_nothing() {
        let state = sample_state();
        let measured = Cell::new(0);
        let measure = |text: &str| {
            measured.set(measured.get() + 1);
            by_chars(text)
        };
        let mut shown = Shown::with_rows(ROWS, None);
        let layout = Layout::of(Some(&state));
        let seen = seen_at(&state, 9 * 60 + 41);
        assert!(shown.update(&seen, &layout, measure));
        let first = measured.get();
        assert!(first > 0);
        assert!(!shown.update(&seen_at(&state, 9 * 60 + 42), &layout, measure));
        assert_eq!(measured.get(), first);
    }

    #[test]
    fn the_time_column_is_measured_again_for_a_locale_that_writes_times_otherwise() {
        let mut state = sample_state();
        let measured = Cell::new(0);
        let measure = |text: &str| {
            measured.set(measured.get() + 1);
            by_chars(text)
        };
        let mut shown = Shown::with_rows(ROWS, None);
        let layout = Layout::of(Some(&state));
        shown.update(&seen_at(&state, 9 * 60 + 41), &layout, measure);
        let (first, width) = (measured.get(), shown.lead.width);
        // A 24-hour home writes shorter times.
        state.locale = Some(protocol::Locale::FALLBACK);
        let layout = Layout::of(Some(&state));
        assert!(shown.update(&seen_at(&state, 9 * 60 + 41), &layout, measure));
        assert!(measured.get() > first);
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
        assert!(shown.update(&seen_at(&state, 9 * 60 + 41), &layout, by_chars));
        assert!(lines(&shown, 2).is_empty());
    }

    #[test]
    fn the_calendars_change_where_the_shortest_slot_needs_its_rows() {
        // The sample calendar in Middle 1 changes only at midnight; the same calendar in a
        // bottom slot, which holds two rows, changes when an event is over.
        let mut state = sample_state();
        let calendar = slots::calendar(&state, 2).unwrap();
        state.slots = vec![
            protocol::Slot {
                id: protocol::overview::MIDDLE_1,
                widget: protocol::Widget::Calendar(calendar),
            },
            protocol::Slot {
                id: protocol::overview::BOTTOM_1,
                widget: protocol::Widget::Calendar(calendar),
            },
        ]
        .into();
        let shown = Shown::with_rows(ROWS, None);
        let at = |minutes: i64| shown.changes_at(&seen_at(&state, minutes));
        let hour = |h: i64| Some(UtcSeconds(h * 3_600));
        // The Standup ended at 09:00, so the next change is when the Dentist's hour is over.
        assert_eq!(at(9 * 60 + 41), hour(11));
        // After the Dentist's hour, it is the Lunch's.
        assert_eq!(at(11 * 60 + 5), hour(14));
        // With nothing to show, there is no change.
        let empty = DashState {
            slots: Vec::new().into(),
            ..state
        };
        assert_eq!(shown.changes_at(&seen_at(&empty, 9 * 60)), None);
    }

    #[test]
    fn the_dashboard_changes_at_the_minute_or_the_calendar_whichever_is_first() {
        let mut state = sample_state();
        let calendar = slots::calendar(&state, 2).unwrap();
        state.slots = vec![protocol::Slot {
            id: protocol::overview::BOTTOM_1,
            widget: protocol::Widget::Calendar(calendar),
        }]
        .into();
        let shown = Shown::with_rows(ROWS, None);
        let next = |seconds: i64| {
            let seen = Seen {
                now: Some(UtcMillis(seconds * 1000)),
                ..seen_at(&state, 0)
            };
            next_change(&seen, &shown)
        };
        // Mid-minute, the minute ends first.
        assert_eq!(next(10 * 3_600 + 20), Some(UtcSeconds(10 * 3_600 + 60)));
        // The last minute before 11:00 ends where the calendar changes.
        assert_eq!(next(11 * 3_600 - 30), Some(UtcSeconds(11 * 3_600)));
        // Never later than the calendar.
        for seconds in [9 * 3_600 + 41 * 60, 10 * 3_600, 13 * 3_600 + 59] {
            let calendar_at = shown
                .changes_at(&Seen {
                    now: Some(UtcMillis(seconds * 1000)),
                    ..seen_at(&state, 0)
                })
                .unwrap();
            assert!(next(seconds).unwrap() <= calendar_at);
        }
        // No state, no change.
        assert_eq!(next_change(&Seen::default(), &shown), None);
    }
}
