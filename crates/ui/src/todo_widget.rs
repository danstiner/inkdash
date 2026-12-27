//! The to-do widget's rows: the page of the state's list that `widgets/todo.slint` shows. The
//! list is kept with each item's measure, so a look that changes nothing measures and sets
//! nothing, and the app is given rows only when something changed.
//!
//! A tap on an item requests it done, or open again. Its row shows pressed and no row takes
//! another tap until the request has ended; the item itself changes when the add-on's next
//! state says so, which a request that is done has sent already.

use std::cell::Cell;
use std::fmt::Write as _;
use std::ops::Range;
use std::rc::Rc;

use localepack::Strings;
use protocol::{RequestKind, TODOS_MAX, Todo};
use slint::{ComponentHandle, Model, VecModel};

use crate::calendar::More;
use crate::dashboard::{self, Seen};
use crate::strings::{Key, text};
use crate::{App, Size, TodoPlacement, TodoRow, TodoRowKind, TodoText, recipe, slots};

/// What the widget shows now, for one app.
pub struct Shown {
    /// The list's items, the first `len` in use; none while no slot draws a list.
    items: Vec<Item>,
    len: usize,
    listed: bool,
    /// The items the add-on left out.
    more: u16,
    /// The page shown, from 0.
    page: usize,
    /// What a tap asked since the last look.
    asked: Rc<Cell<Option<Ask>>>,
    /// The item whose request is out.
    pending: Option<u32>,
    rows: Rc<VecModel<TodoRow>>,
    /// The room for rows, px: for a list that fits whole, and over the pager.
    room: (u32, u32),
    /// The height of the "+N more" row, its pattern, and where it is written.
    more_height: u16,
    pattern: &'static str,
    scratch: String,
    /// What was kept has not reached the app yet.
    dirty: bool,
}

/// What a tap asked.
#[derive(Clone, Copy)]
enum Ask {
    /// The pager, forward or not.
    Turn(bool),
    /// The row at this place on the page: its item done, or open again.
    Toggle(usize),
}

#[derive(Default)]
struct Item {
    id: u32,
    title: String,
    done: bool,
    /// Its due date while it is overdue, and empty otherwise.
    due: String,
    /// The lines `title` wraps to beside `due`, and the width its words have.
    lines: u32,
    width: f32,
}

impl Item {
    /// Keeps `todo` and its `due` date, measured again if either text differs. Returns whether
    /// the item changed.
    fn keep(
        &mut self,
        todo: &Todo<'_>,
        due: &str,
        measure: &impl Fn(&str, &str) -> (u32, f32),
    ) -> bool {
        let mut changed = self.done != todo.done;
        (self.id, self.done) = (todo.id, todo.done);
        if self.title != todo.title || self.due != due {
            for (kept, new) in [(&mut self.title, todo.title), (&mut self.due, due)] {
                kept.clear();
                kept.push_str(new);
            }
            (self.lines, self.width) = measure(todo.title, due);
            changed = true;
        }
        changed
    }

    fn height(&self) -> u16 {
        recipe::ingredient_height(false, self.lines) as u16
    }
}

impl Shown {
    /// Gives `app` the widget's rows, as many as a page has room for, and listens to its taps.
    /// The "+N more" is in `pack`'s words.
    pub fn new(app: &App, pack: Option<Strings<'static>>) -> Self {
        let place = app.global::<TodoPlacement>();
        let room = (place.get_room() as u32, place.get_room_paged() as u32);
        // A page of one-line items, and the "+N more" under them.
        let count = (room.0 / recipe::ingredient_height(false, 1)) as usize + 1;
        let rows = Rc::new(VecModel::from(vec![TodoRow::default(); count]));
        let asked = Rc::new(Cell::new(None));
        let say = app.global::<TodoText>();
        say.set_rows(rows.clone().into());
        let turn = |forward| {
            let asked = Rc::clone(&asked);
            move || asked.set(Some(Ask::Turn(forward)))
        };
        say.on_previous(turn(false));
        say.on_next(turn(true));
        let toggled = Rc::clone(&asked);
        say.on_toggled(move |row| toggled.set(usize::try_from(row).ok().map(Ask::Toggle)));
        Shown {
            items: Vec::with_capacity(TODOS_MAX),
            len: 0,
            listed: false,
            more: 0,
            page: 0,
            asked,
            pending: None,
            rows,
            room,
            more_height: app.global::<Size>().get_row() as u16,
            pattern: text(pack, Key::PackCalendarMore),
            scratch: String::new(),
            dirty: false,
        }
    }

    /// Whether a tap or an ended request waits for the next `update`.
    pub fn asked(&self) -> bool {
        let asked = self.asked.take();
        self.asked.set(asked);
        asked.is_some() || self.dirty
    }

    /// The request of `kind` ended, by its response or without one: the row that waited lets
    /// go, whatever the result.
    pub fn ended(&mut self, kind: RequestKind) {
        if matches!(kind, RequestKind::SetTodo { .. }) && self.pending.take().is_some() {
            self.dirty = true;
        }
    }

    /// Keeps the list `seen` has and serves what a tap asked: the pager's turn, or an item's
    /// `request`, which says whether it could be made. Returns whether what the widget shows
    /// changed. `measure` is [`App::todo_lines`], asked only for an item whose title or due date
    /// is new.
    ///
    /// An item shows its due date from the local day after it, and only until it is done.
    pub fn update(
        &mut self,
        seen: &Seen,
        measure: &impl Fn(&str, &str) -> (u32, f32),
        request: &mut impl FnMut(RequestKind) -> bool,
    ) -> bool {
        let asked = self.asked.take();
        // The tap was on the page as drawn, which is the list as kept until now.
        if let Some(Ask::Toggle(row)) = asked
            && self.pending.is_none()
            && let Some(item) = self.items[..self.len].get(self.breaks(self.page).0.start + row)
            && request(RequestKind::SetTodo {
                id: item.id,
                done: !item.done,
            })
        {
            self.pending = Some(item.id);
            self.dirty = true;
        }
        let list = seen.state.and_then(slots::todo);
        let today = dashboard::local_date(seen);
        let mut changed = self.listed != list.is_some();
        self.listed = list.is_some();
        let mut len = 0;
        for todo in list.iter().flat_map(|list| list.items.iter()) {
            if len == self.items.len() {
                self.items.push(Item::default());
            }
            let overdue = todo
                .due
                .filter(|due| !todo.done && today.is_some_and(|today| due.date < today));
            let due = overdue.map_or("", |due| due.label);
            changed |= self.items[len].keep(&todo, due, measure);
            len += 1;
        }
        let more = list.map_or(0, |list| list.more);
        changed |= len != self.len || more != self.more;
        (self.len, self.more) = (len, more);
        // A list that got shorter turns back to its last page.
        let last = self.breaks(0).1 - 1;
        let page = match asked {
            Some(Ask::Turn(true)) => self.page + 1,
            Some(Ask::Turn(false)) => self.page.saturating_sub(1),
            _ => self.page,
        }
        .min(last);
        changed |= page != self.page;
        self.page = page;
        self.dirty |= changed;
        self.dirty
    }

    /// Gives the app what was kept, if it has not got it. Only the rows that differ are set.
    pub fn apply(&mut self, app: &App) {
        if !std::mem::take(&mut self.dirty) {
            return;
        }
        let (range, pages) = self.breaks(self.page);
        self.scratch.clear();
        // Writing to a String cannot fail.
        let _ = write!(
            self.scratch,
            "{}",
            More::new(self.pattern, self.more.into())
        );
        let mut y = 0.0;
        for at in 0..self.rows.row_count() {
            let place = range.start + at;
            let row = match self.items[..self.len].get(place) {
                _ if place >= range.end => TodoRow::default(),
                Some(item) => TodoRow {
                    kind: TodoRowKind::Item,
                    y,
                    height: item.height().into(),
                    text: item.title.as_str().into(),
                    done: item.done,
                    due: item.due.as_str().into(),
                    words_width: item.width,
                    waits: self.pending == Some(item.id),
                },
                None => TodoRow {
                    kind: TodoRowKind::More,
                    y,
                    height: self.more_height.into(),
                    text: self.scratch.as_str().into(),
                    ..TodoRow::default()
                },
            };
            y += row.height;
            if self.rows.row_data(at).as_ref() != Some(&row) {
                self.rows.set_row_data(at, row);
            }
        }
        let say = app.global::<TodoText>();
        say.set_empty(self.len == 0 && self.more == 0);
        say.set_pending(self.pending.is_some());
        say.set_page(self.page as i32 + 1);
        say.set_pages(pages as i32);
    }

    /// The rows of `page`, as places in the list with the "+N more" after its items, and how
    /// many pages the list has.
    fn breaks(&self, page: usize) -> (Range<usize>, usize) {
        let mut heights = [0; TODOS_MAX + 1];
        let mut count = 0;
        for item in &self.items[..self.len] {
            heights[count] = item.height();
            count += 1;
        }
        if self.more > 0 {
            heights[count] = self.more_height;
            count += 1;
        }
        breaks(&heights[..count], self.room, page)
    }
}

/// The rows of `page` and how many pages rows of these `heights` take: one when they fit
/// `room.0`, and otherwise as many as hold them over the pager, in `room.1`. Rows never
/// split, and one taller than a page sits alone.
fn breaks(heights: &[u16], room: (u32, u32), page: usize) -> (Range<usize>, usize) {
    let total: u32 = heights.iter().map(|&h| u32::from(h)).sum();
    if total <= room.0 {
        return (0..heights.len(), 1);
    }
    let (mut pages, mut start, mut used) = (1, 0, 0);
    let mut rows = 0..0;
    for (row, &height) in heights.iter().enumerate() {
        if used > 0 && used + u32::from(height) > room.1 {
            if pages - 1 == page {
                rows = start..row;
            }
            (pages, start, used) = (pages + 1, row, 0);
        }
        used += u32::from(height);
    }
    if pages - 1 == page {
        rows = start..heights.len();
    }
    (rows, pages)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_breaks_into_pages_only_when_it_does_not_fit_whole() {
        // Whole, the pager's room is the list's.
        assert_eq!(breaks(&[72; 10], (780, 668), 0), (0..10, 1));
        // Over the pager a page holds nine; a row taller than a page sits alone.
        let heights = [[72; 10].as_slice(), &[700, 72]].concat();
        assert_eq!(breaks(&heights, (780, 668), 0), (0..9, 4));
        assert_eq!(breaks(&heights, (780, 668), 1), (9..10, 4));
        assert_eq!(breaks(&heights, (780, 668), 2), (10..11, 4));
        assert_eq!(breaks(&heights, (780, 668), 3), (11..12, 4));
    }
}
