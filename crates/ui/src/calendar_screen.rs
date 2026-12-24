//! The calendar page's texts: what `screens/calendar.slint` shows now, kept so that a look that
//! changes nothing sets nothing and allocates nothing. Where each part is drawn is
//! `CalendarPagePlace` of design/tokens.slint.

use std::fmt::Write as _;
use std::rc::Rc;

use localepack::Strings;
use protocol::{ClockFormat, DashState, Locale, UtcSeconds};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use crate::App;
use crate::calendar_page::{self, BARS_MAX, BLOCKS_MAX, Body, COLUMNS, Page};
use crate::slots;
use crate::{CalendarPageBar, CalendarPageBlock, CalendarPagePlace, CalendarPageText};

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

/// What the calendar page shows now, for one app.
pub struct Shown {
    names: Rows<(), SharedString>,
    hours: Rows<(), SharedString>,
    hour_px: u16,
    bars: Rows<CalendarPageBar, CalendarPageBar>,
    more: Rows<(), SharedString>,
    boxes: Rows<CalendarPageBlock, CalendarPageBlock>,
    /// The now line's px below the grid's top, if today has one.
    now_y: Option<u16>,
    /// How many columns, from today's, have their day.
    days_synced: usize,
    /// Where a row's text is written before it is compared with the one kept.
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
            names: Rows::new(COLUMNS),
            hours: Rows::new(HOURS_MAX),
            hour_px: 0,
            bars: Rows::new(BARS_MAX),
            more: Rows::new(COLUMNS),
            boxes: Rows::new(BOXES_MAX),
            now_y: None,
            days_synced: 0,
            scratch: String::with_capacity(ROOM),
            dirty: false,
            installed: false,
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
            changed: self.update(&page, locale),
            due: page.changes_at(),
        })
    }

    /// Keeps what `page` shows, the hours written as `locale` writes the clock's. Returns
    /// whether anything changed. Nothing is allocated when the texts fit the room made at
    /// start, the first look included.
    pub fn update(&mut self, page: &Page<'_>, locale: Option<&Locale<'_>>) -> bool {
        let scratch = &mut self.scratch;
        let format = locale.map_or(ClockFormat::FALLBACK, |l| l.time.clock).hours;
        let digits = locale.and_then(|l| l.digits.as_ref());
        let mut changed = self
            .names
            .keep(page.names, scratch, |text, name| text.push_str(name));
        changed |= self
            .hours
            .keep(page.hours.first..page.hours.end, scratch, |text, hour| {
                // Writing to a String cannot fail.
                let _ = format.write(text, hour.into(), digits);
            });
        changed |= self.bars.keep(page.band.bars(), scratch, |text, bar| {
            text.push_str(bar.title);
            CalendarPageBar {
                tentative: bar.tentative,
                from: bar.columns.0.into(),
                to: bar.columns.1.into(),
                row: bar.row.into(),
                ..Default::default()
            }
        });
        changed |= self.more.keep(page.band.more, scratch, |text, more| {
            if let Some(more) = more {
                let _ = write!(text, "{more}");
            }
        });
        let boxes = (0..COLUMNS)
            .filter_map(|c| Some((c, page.day(c)?)))
            .flat_map(|(c, day)| (0..day.blocks().len()).map(move |i| (c, day.blocks()[i])));
        changed |= self.boxes.keep(boxes, scratch, |text, (column, block)| {
            let mut row = CalendarPageBlock {
                column: column as i32,
                top: block.top.into(),
                bottom: block.bottom.into(),
                lane: block.lane.into(),
                half: block.half,
                ..Default::default()
            };
            match block.body {
                // Only an event has marks, and only an event draws anything from `past`.
                Body::Event(e) => {
                    text.push_str(e.title);
                    row.tentative = e.tentative;
                    row.up = e.from_before;
                    row.down = e.past_midnight;
                    row.past = block.past;
                }
                Body::More(m) => {
                    let _ = write!(text, "{m}");
                    row.more = true;
                }
            }
            row
        });
        let new = (page.hours.px, page.days_synced, page.now_y());
        changed |= (self.hour_px, self.days_synced, self.now_y) != new;
        (self.hour_px, self.days_synced, self.now_y) = new;
        self.dirty |= changed;
        changed
    }

    /// Gives the app what `update` kept since the last time. It does nothing when nothing
    /// changed.
    pub fn apply(&mut self, app: &App) {
        let text = app.global::<CalendarPageText>();
        if !self.installed {
            text.set_names(ModelRc::from(self.names.model.clone()));
            text.set_hours(ModelRc::from(self.hours.model.clone()));
            text.set_bars(ModelRc::from(self.bars.model.clone()));
            text.set_more(ModelRc::from(self.more.model.clone()));
            text.set_blocks(ModelRc::from(self.boxes.model.clone()));
            self.installed = true;
        }
        if !self.dirty {
            return;
        }
        let shared = |text: &str, _: &()| SharedString::from(text);
        self.names.apply(shared);
        self.hours.apply(shared);
        self.more.apply(shared);
        self.bars.apply(|title, bar| CalendarPageBar {
            title: title.into(),
            ..bar.clone()
        });
        self.boxes.apply(|title, block| CalendarPageBlock {
            title: title.into(),
            ..block.clone()
        });
        text.set_now(self.now_y.is_some());
        text.set_now_y(f32::from(self.now_y.unwrap_or(0)));
        text.set_hour_px(f32::from(self.hour_px));
        text.set_days_synced(self.days_synced as i32);
        self.dirty = false;
    }
}

impl Default for Shown {
    fn default() -> Self {
        Self::new()
    }
}

/// A row kept: its text, its other fields, and whether the model has yet to be given it. The
/// fields are the model's row with its text left empty, or `()` for a row that is only text.
struct Row<T> {
    text: String,
    fields: T,
    stale: bool,
}

/// The rows of one model, kept in the room made at start: the first `len` are shown.
struct Rows<T, M> {
    rows: Vec<Row<T>>,
    len: usize,
    model: Rc<VecModel<M>>,
}

impl<T: PartialEq + Default, M: Clone + 'static> Rows<T, M> {
    /// Room for `cap` rows, none shown.
    fn new(cap: usize) -> Self {
        let row = || Row {
            text: String::with_capacity(ROOM),
            fields: T::default(),
            stale: false,
        };
        Rows {
            rows: (0..cap).map(|_| row()).collect(),
            len: 0,
            model: Rc::new(VecModel::from(Vec::with_capacity(cap))),
        }
    }

    /// Keeps a row for each of `items`: `write` writes the row's text into `scratch` and
    /// returns its other fields. Returns whether the rows differ from the ones kept.
    fn keep<I>(
        &mut self,
        items: impl IntoIterator<Item = I>,
        scratch: &mut String,
        mut write: impl FnMut(&mut String, I) -> T,
    ) -> bool {
        let mut len = 0;
        let mut changed = false;
        for item in items {
            let Some(row) = self.rows.get_mut(len) else {
                debug_assert!(false, "more rows than the page can hold");
                break;
            };
            scratch.clear();
            let fields = write(scratch, item);
            if row.text != *scratch || row.fields != fields {
                row.text.clear();
                row.text.push_str(scratch);
                row.fields = fields;
                row.stale = true;
                changed = true;
            }
            len += 1;
        }
        changed |= self.len != len;
        self.len = len;
        changed
    }

    /// Makes the model hold the rows kept: a stale row is set where it stays, a new one is
    /// pushed, and the model's rows past the end are removed.
    fn apply(&mut self, slint: impl Fn(&str, &T) -> M) {
        let given = self.model.row_count();
        for (at, row) in self.rows[..self.len].iter_mut().enumerate() {
            if at >= given {
                self.model.push(slint(&row.text, &row.fields));
            } else if row.stale {
                self.model.set_row_data(at, slint(&row.text, &row.fields));
            }
            row.stale = false;
        }
        for at in (self.len..given).rev() {
            self.model.remove(at);
        }
    }
}
