//! The calendar page's texts: what `screens/calendar.slint` shows now, kept so that a look that
//! changes nothing sets nothing and allocates nothing. Where each part is drawn is
//! `CalendarPagePlace` of design/tokens.slint.

use std::fmt::Write as _;
use std::rc::Rc;

use localepack::Strings;
use protocol::{ClockFormat, DashState, Locale, UtcSeconds};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use crate::App;
use crate::calendar_page::{self, BARS_MAX, BLOCKS_MAX, Block, Body, COLUMNS, Page};
use crate::slots;
use crate::{
    CalendarPageBar, CalendarPageBlock, CalendarPageColumn, CalendarPagePlace, CalendarPageText,
};

/// The bytes made at start for a name, a title, a count and an hour. A longer text grows its
/// buffer once.
const ROOM: usize = 64;

/// The most hours the grid shows.
const HOURS_MAX: usize = 24;

/// The most boxes the grid shows: a day's, in each column.
const BOXES_MAX: usize = COLUMNS * BLOCKS_MAX;

/// The grid's room and the height of a line, px, from the tokens: what
/// [`calendar_page::view`](crate::calendar_page::view) is given.
pub fn room_and_line(app: &App) -> (u16, u16) {
    let place = app.global::<CalendarPagePlace>();
    (place.get_grid_room() as u16, place.get_line() as u16)
}

/// What [`Shown::look`] saw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    /// The texts differ from the ones kept before.
    pub changed: bool,
    /// When the page next looks different by itself.
    pub due: UtcSeconds,
}

/// What the calendar page shows now.
pub struct Shown {
    columns: [Column; COLUMNS],
    hours: Vec<Kept>,
    /// How many of `hours` the grid has.
    hours_len: usize,
    hour_px: u16,
    bars: Vec<Bar>,
    bars_len: usize,
    more: [Kept; COLUMNS],
    boxes: Vec<Boxed>,
    boxes_len: usize,
    /// The now line's px below the grid's top, if today has one.
    now_y: Option<u16>,
    /// The first and last column that has its day, or -1 for none.
    rules: (i32, i32),
    models: Models,
    /// Where an hour's digits are written before they are mapped, and where a count is.
    ascii: String,
    scratch: String,
    /// What was kept has not reached the app yet.
    dirty: bool,
}

/// The models the app holds, made at start with room for everything the page can show.
struct Models {
    columns: Rc<VecModel<CalendarPageColumn>>,
    hours: Rc<VecModel<SharedString>>,
    bars: Rc<VecModel<CalendarPageBar>>,
    more: Rc<VecModel<SharedString>>,
    boxes: Rc<VecModel<CalendarPageBlock>>,
}

impl Shown {
    /// The page's texts, made at their cap.
    pub fn new() -> Self {
        Shown {
            columns: std::array::from_fn(|_| Column::new()),
            hours: (0..HOURS_MAX).map(|_| Kept::new()).collect(),
            hours_len: 0,
            hour_px: 0,
            bars: (0..BARS_MAX).map(|_| Bar::new()).collect(),
            bars_len: 0,
            more: std::array::from_fn(|_| Kept::new()),
            boxes: (0..BOXES_MAX).map(|_| Boxed::new()).collect(),
            boxes_len: 0,
            now_y: None,
            rules: (-1, -1),
            models: Models {
                columns: Rc::new(VecModel::from(vec![CalendarPageColumn::default(); COLUMNS])),
                hours: Rc::new(VecModel::from(Vec::with_capacity(HOURS_MAX))),
                bars: Rc::new(VecModel::from(Vec::with_capacity(BARS_MAX))),
                more: Rc::new(VecModel::from(vec![SharedString::default(); COLUMNS])),
                boxes: Rc::new(VecModel::from(Vec::with_capacity(BOXES_MAX))),
            },
            ascii: String::with_capacity(ROOM),
            scratch: String::with_capacity(ROOM),
            dirty: false,
        }
    }

    /// Keeps what the page of the calendar in `slot` shows at `now`, for a device whose
    /// grid has `room` px and lines of `line` px (see [`room_and_line`]). Returns `None`, and
    /// keeps nothing, when the slot holds no calendar the page may show: the page is then to
    /// close. Otherwise, whether anything changed, and when the page next changes by itself.
    pub fn look(
        &mut self,
        state: &DashState<'_>,
        slot: usize,
        now: UtcSeconds,
        pack: Option<Strings<'_>>,
        (room, line): (u16, u16),
    ) -> Option<Look> {
        let calendar = slots::calendar(state, slot)?;
        let locale = state.locale.as_ref();
        let page = calendar_page::view(
            Some(&calendar),
            locale,
            pack,
            &state.context.tz,
            now,
            room,
            line,
        )?;
        Some(Look {
            changed: self.update(Some(&page), locale),
            due: page.changes_at(),
        })
    }

    /// Keeps what `page` shows, none for a page with nothing to show, which draws nothing but
    /// Close (no day is marked not known); the hours are written as
    /// `locale` writes the clock's. Returns whether anything changed. Nothing is allocated
    /// when the texts fit the room made at start, the first look included.
    pub fn update(&mut self, page: Option<&Page<'_>>, locale: Option<&Locale<'_>>) -> bool {
        let mut changed = false;
        for (c, column) in self.columns.iter_mut().enumerate() {
            let (name, covered) =
                page.map_or(("", true), |p| (p.columns[c].name, p.columns[c].covered));
            changed |= column.keep(name, covered);
        }
        changed |= self.keep_hours(page, locale);
        changed |= self.keep_bars(page);
        changed |= self.keep_boxes(page);
        for (c, more) in self.more.iter_mut().enumerate() {
            self.scratch.clear();
            if let Some(m) = page.and_then(|p| p.band.more[c]) {
                // Writing to a String cannot fail.
                let _ = write!(self.scratch, "{m}");
            }
            changed |= more.keep(&self.scratch);
        }
        let covered = |c: &usize| page.is_some_and(|p| p.columns[*c].covered);
        let rules = (
            (0..COLUMNS).find(covered).map_or(-1, |c| c as i32),
            (0..COLUMNS).rev().find(covered).map_or(-1, |c| c as i32),
        );
        if rules != self.rules {
            self.rules = rules;
            changed = true;
        }
        self.dirty |= changed;
        changed
    }

    /// Keeps the hours of `page`, each written in the clock's format.
    fn keep_hours(&mut self, page: Option<&Page<'_>>, locale: Option<&Locale<'_>>) -> bool {
        let format = locale.map_or(ClockFormat::FALLBACK, |l| l.time.clock).hours;
        let digits = locale.and_then(|l| l.digits.as_ref());
        let (first, count, px) = page.map_or((0, 0, 0), |p| {
            (
                usize::from(p.hours.first),
                usize::from(p.hours.count()),
                p.hours.px,
            )
        });
        let mut changed = false;
        for (i, kept) in self.hours.iter_mut().enumerate().take(count) {
            self.ascii.clear();
            self.scratch.clear();
            // Writing to a String cannot fail.
            let _ = format.write(&mut self.ascii, (first + i) as u16);
            for c in self.ascii.chars() {
                match (c.to_digit(10), digits) {
                    (Some(d), Some(set)) => self.scratch.push_str(set[d as usize]),
                    _ => self.scratch.push(c),
                }
            }
            changed |= kept.keep(&self.scratch);
        }
        if self.hours_len != count || self.hour_px != px {
            self.hours_len = count;
            self.hour_px = px;
            changed = true;
        }
        changed
    }

    /// Keeps the bars of `page`'s band.
    fn keep_bars(&mut self, page: Option<&Page<'_>>) -> bool {
        let mut len = 0;
        let mut changed = false;
        for bar in page.into_iter().flat_map(|p| p.band.bars()) {
            if let Some(kept) = self.bars.get_mut(len) {
                changed |= kept.keep(bar.title, bar.tentative, bar.columns, bar.row);
                len += 1;
            } else {
                debug_assert!(false, "the band has more bars than it can hold");
            }
        }
        if self.bars_len != len {
            self.bars_len = len;
            changed = true;
        }
        changed
    }

    /// Keeps the boxes of `page`'s days and its now line.
    fn keep_boxes(&mut self, page: Option<&Page<'_>>) -> bool {
        let mut len = 0;
        let mut changed = false;
        for c in 0..COLUMNS {
            for block in page.and_then(|p| p.day(c)).iter().flat_map(|d| d.blocks()) {
                if let Some(kept) = self.boxes.get_mut(len) {
                    self.scratch.clear();
                    changed |= kept.keep(c as u8, block, &mut self.scratch);
                    len += 1;
                } else {
                    debug_assert!(false, "the days have more boxes than the page can hold");
                }
            }
        }
        if self.boxes_len != len {
            self.boxes_len = len;
            changed = true;
        }
        let now_y = page.and_then(|p| p.now_y());
        if self.now_y != now_y {
            self.now_y = now_y;
            changed = true;
        }
        changed
    }

    /// Gives the app what `update` kept since the last time. It does nothing when nothing
    /// changed.
    pub fn apply(&mut self, app: &App) {
        let text = app.global::<CalendarPageText>();
        // An app that has not been given the models has none of the four rows.
        if text.get_columns().row_count() == 0 {
            text.set_columns(ModelRc::from(self.models.columns.clone()));
            text.set_hours(ModelRc::from(self.models.hours.clone()));
            text.set_bars(ModelRc::from(self.models.bars.clone()));
            text.set_more(ModelRc::from(self.models.more.clone()));
            text.set_blocks(ModelRc::from(self.models.boxes.clone()));
            self.dirty = true;
        }
        if !self.dirty {
            return;
        }
        for (c, column) in self.columns.iter_mut().enumerate() {
            if column.stale {
                self.models.columns.set_row_data(c, column.slint());
                column.stale = false;
            }
        }
        for (c, more) in self.more.iter_mut().enumerate() {
            if more.stale {
                self.models.more.set_row_data(c, more.text.as_str().into());
                more.stale = false;
            }
        }
        sync(&self.models.hours, &mut self.hours[..self.hours_len], |h| {
            h.text.as_str().into()
        });
        sync(
            &self.models.bars,
            &mut self.bars[..self.bars_len],
            Bar::slint,
        );
        sync(
            &self.models.boxes,
            &mut self.boxes[..self.boxes_len],
            Boxed::slint,
        );
        text.set_now(self.now_y.is_some());
        text.set_now_y(f32::from(self.now_y.unwrap_or(0)));
        text.set_hour_px(f32::from(self.hour_px));
        text.set_rules_from(self.rules.0);
        text.set_rules_to(self.rules.1);
        self.dirty = false;
    }
}

impl Default for Shown {
    fn default() -> Self {
        Self::new()
    }
}

/// Makes `model` hold `rows`: each row that is stale is set where it stays and pushed where it
/// is new, and the rows past the end are removed.
fn sync<T, R: Row>(model: &VecModel<T>, rows: &mut [R], slint: impl Fn(&R) -> T)
where
    T: Clone + 'static,
{
    let given = model.row_count();
    for (at, row) in rows.iter_mut().enumerate() {
        if at >= given {
            model.push(slint(row));
        } else if row.stale() {
            model.set_row_data(at, slint(row));
        }
        row.clear();
    }
    for at in (rows.len()..given).rev() {
        model.remove(at);
    }
}

/// A kept row of a model: it is stale until the model has been given it.
trait Row {
    fn stale(&self) -> bool;
    fn clear(&mut self);
}

/// Writes `new` into `kept`, in the room it has.
fn set(kept: &mut String, new: &str) {
    kept.clear();
    kept.push_str(new);
}

/// A text kept in the room made at start.
struct Kept {
    text: String,
    /// The model has not been given this text yet.
    stale: bool,
}

impl Kept {
    fn new() -> Self {
        Kept {
            text: String::with_capacity(ROOM),
            stale: false,
        }
    }

    /// Keeps `new` if it differs from the text kept. Returns whether it did.
    fn keep(&mut self, new: &str) -> bool {
        let changed = self.text != new;
        if changed {
            set(&mut self.text, new);
            self.stale = true;
        }
        changed
    }
}

impl Row for Kept {
    fn stale(&self) -> bool {
        self.stale
    }

    fn clear(&mut self) {
        self.stale = false;
    }
}

/// A day's header kept.
struct Column {
    name: String,
    covered: bool,
    stale: bool,
}

impl Column {
    fn new() -> Self {
        Column {
            name: String::with_capacity(ROOM),
            covered: false,
            stale: false,
        }
    }

    fn keep(&mut self, name: &str, covered: bool) -> bool {
        let changed = self.name != name || self.covered != covered;
        if changed {
            set(&mut self.name, name);
            self.covered = covered;
            self.stale = true;
        }
        changed
    }

    fn slint(&self) -> CalendarPageColumn {
        CalendarPageColumn {
            name: self.name.as_str().into(),
            covered: self.covered,
        }
    }
}

/// A bar of the band kept.
struct Bar {
    title: String,
    tentative: bool,
    columns: (u8, u8),
    row: u8,
    stale: bool,
}

impl Bar {
    fn new() -> Self {
        Bar {
            title: String::with_capacity(ROOM),
            tentative: false,
            columns: (0, 0),
            row: 0,
            stale: false,
        }
    }

    fn keep(&mut self, title: &str, tentative: bool, columns: (u8, u8), row: u8) -> bool {
        let changed = self.title != title
            || self.tentative != tentative
            || self.columns != columns
            || self.row != row;
        if changed {
            set(&mut self.title, title);
            (self.tentative, self.columns, self.row) = (tentative, columns, row);
            self.stale = true;
        }
        changed
    }

    fn slint(&self) -> CalendarPageBar {
        CalendarPageBar {
            title: self.title.as_str().into(),
            tentative: self.tentative,
            from: i32::from(self.columns.0),
            to: i32::from(self.columns.1),
            row: i32::from(self.row),
        }
    }
}

impl Row for Bar {
    fn stale(&self) -> bool {
        self.stale
    }

    fn clear(&mut self) {
        self.stale = false;
    }
}

/// A box of the grid kept.
struct Boxed {
    title: String,
    column: u8,
    top: u16,
    bottom: u16,
    lane: u8,
    half: bool,
    more: bool,
    tentative: bool,
    up: bool,
    down: bool,
    past: bool,
    stale: bool,
}

impl Boxed {
    fn new() -> Self {
        Boxed {
            title: String::with_capacity(ROOM),
            column: 0,
            top: 0,
            bottom: 0,
            lane: 0,
            half: false,
            more: false,
            tentative: false,
            up: false,
            down: false,
            past: false,
            stale: false,
        }
    }

    /// Keeps `block` of `column`, writing a "+N more" in `scratch`. Returns whether it differs
    /// from what was kept.
    fn keep(&mut self, column: u8, block: &Block<'_>, scratch: &mut String) -> bool {
        let (title, more, tentative, up, down) = match block.body {
            Body::Event(e) => (e.title, false, e.tentative, e.from_before, e.past_midnight),
            Body::More(m) => {
                // Writing to a String cannot fail.
                let _ = write!(scratch, "{m}");
                (scratch.as_str(), true, false, false, false)
            }
        };
        // A "+N more" draws nothing from `past`.
        let past = block.past && !more;
        let changed = self.title != title
            || (self.column, self.top, self.bottom) != (column, block.top, block.bottom)
            || (self.lane, self.half, self.more) != (block.lane, block.half, more)
            || (self.tentative, self.up, self.down, self.past) != (tentative, up, down, past);
        if changed {
            set(&mut self.title, title);
            (self.column, self.top, self.bottom) = (column, block.top, block.bottom);
            (self.lane, self.half, self.more) = (block.lane, block.half, more);
            (self.tentative, self.up, self.down, self.past) = (tentative, up, down, past);
            self.stale = true;
        }
        changed
    }

    fn slint(&self) -> CalendarPageBlock {
        CalendarPageBlock {
            title: self.title.as_str().into(),
            column: i32::from(self.column),
            top: f32::from(self.top),
            bottom: f32::from(self.bottom),
            lane: i32::from(self.lane),
            half: self.half,
            more: self.more,
            tentative: self.tentative,
            up: self.up,
            down: self.down,
            past: self.past,
        }
    }
}

impl Row for Boxed {
    fn stale(&self) -> bool {
        self.stale
    }

    fn clear(&mut self) {
        self.stale = false;
    }
}
