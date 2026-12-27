//! The to-do widget's rows: the page of the state's list that `widgets/todo.slint` shows. The
//! list is kept with each item's measure, so a look that changes nothing measures and sets
//! nothing, and the app is given rows only when something changed.

use std::cell::Cell;
use std::rc::Rc;

use localepack::Strings;
use protocol::{TODOS_MAX, TimeZone, Todo, TodoList, UtcSeconds};
use slint::{ComponentHandle, Model, VecModel};

use crate::calendar::More;
use crate::dashboard::{self, Seen};
use crate::recipe::{self, Column};
use crate::strings::{Key, text};
use crate::{App, Size, TodoPlacement, TodoRow, TodoRowKind, TodoText, slots};

/// When the list next changes by itself after `now`: the next local midnight, while an open
/// item is due today or later, as its date shows from the day after.
pub fn changes_at(list: &TodoList, tz: &TimeZone, now: UtcSeconds) -> Option<UtcSeconds> {
    let today = tz.date_at(now);
    let waits = |todo: Todo| !todo.done && todo.due.is_some_and(|due| due.date >= today);
    list.items.iter().any(waits).then(|| tz.next_day_start(now))
}

/// What the widget shows now, for one app.
pub struct Shown {
    /// The list's items, the first `len` in use.
    items: Vec<Item>,
    len: usize,
    /// The items the add-on left out.
    more: u16,
    /// Where the rows break into pages: the items, then the "+N more" if there is one.
    column: Column<{ TODOS_MAX + 1 }>,
    /// The page shown, from 0.
    page: usize,
    /// A tap on the pager since the last look: forward or not.
    turned: Rc<Cell<Option<bool>>>,
    rows: Rc<VecModel<TodoRow>>,
    /// The room for rows, px: for a list that fits whole, and over the pager.
    room: (u32, u32),
    /// The height of the "+N more" row, and its pattern.
    more_height: u32,
    pattern: &'static str,
    /// What was kept has not reached the app yet.
    dirty: bool,
}

#[derive(Default)]
struct Item {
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
        self.done = todo.done;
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

    fn height(&self) -> u32 {
        recipe::ingredient_height(false, self.lines)
    }
}

impl Shown {
    /// Gives `app` the widget's rows, as many as a page has room for, and listens to its pager.
    /// The "+N more" is in `pack`'s words.
    pub fn new(app: &App, pack: Option<Strings<'static>>) -> Self {
        let place = app.global::<TodoPlacement>();
        let room = (place.get_room() as u32, place.get_room_paged() as u32);
        // A page of one-line items, and the "+N more" under them.
        let count = (room.0 / recipe::ingredient_height(false, 1)) as usize + 1;
        let rows = Rc::new(VecModel::from(vec![TodoRow::default(); count]));
        let turned = Rc::new(Cell::new(None));
        let say = app.global::<TodoText>();
        say.set_rows(rows.clone().into());
        let turn = |forward| {
            let turned = Rc::clone(&turned);
            move || turned.set(Some(forward))
        };
        say.on_previous(turn(false));
        say.on_next(turn(true));
        Shown {
            items: Vec::with_capacity(TODOS_MAX),
            len: 0,
            more: 0,
            column: Column::new(),
            page: 0,
            turned,
            rows,
            room,
            more_height: app.global::<Size>().get_row() as u32,
            pattern: text(pack, Key::PackCalendarMore),
            // The app does not know yet that the list is empty.
            dirty: true,
        }
    }

    /// Whether a tap on the pager waits for the next `update`.
    pub fn asked(&self) -> bool {
        self.turned.get().is_some()
    }

    /// Keeps the list `seen` has and turns the page a tap asked for. Returns whether what the
    /// widget shows changed. `measure` is [`App::todo_lines`], asked only for an item whose
    /// title or due date is new.
    ///
    /// An item shows its due date from the local day after it, and only until it is done.
    pub fn update(&mut self, seen: &Seen, measure: &impl Fn(&str, &str) -> (u32, f32)) -> bool {
        let list = seen.state.and_then(slots::todo);
        let today = dashboard::local_date(seen);
        let (mut len, mut changed) = (0, false);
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
        changed |= (len, more) != (self.len, self.more);
        (self.len, self.more) = (len, more);
        if changed {
            let heights = self.items[..len].iter().map(Item::height);
            let rows = heights.chain((more > 0).then_some(self.more_height));
            let plain = |height| recipe::Item {
                height,
                heading: false,
                continues: false,
            };
            self.column.fit(rows.map(plain), 0, self.room);
        }
        // A list that got shorter turns back to its last page.
        let page = match self.turned.take() {
            Some(true) => self.page + 1,
            Some(false) => self.page.saturating_sub(1),
            None => self.page,
        }
        .min(self.column.pages() - 1);
        changed |= page != self.page;
        self.page = page;
        self.dirty |= changed;
        changed
    }

    /// Gives the app what was kept, if it has not got it. Only the rows that differ are set.
    pub fn apply(&mut self, app: &App) {
        if !std::mem::take(&mut self.dirty) {
            return;
        }
        let first = self.column.page(self.page).start;
        let mut places = self.column.places(self.page, 0);
        for at in 0..self.rows.row_count() {
            let row = match (places.next(), self.items[..self.len].get(first + at)) {
                (None, _) => TodoRow::default(),
                (Some((y, height)), Some(item)) => TodoRow {
                    kind: TodoRowKind::Item,
                    y: y as f32,
                    height: height as f32,
                    text: item.title.as_str().into(),
                    done: item.done,
                    due: item.due.as_str().into(),
                    words_width: item.width,
                },
                (Some((y, height)), None) => TodoRow {
                    kind: TodoRowKind::More,
                    y: y as f32,
                    height: height as f32,
                    text: slint::format!("{}", More::new(self.pattern, self.more.into())),
                    ..TodoRow::default()
                },
            };
            if self.rows.row_data(at).as_ref() != Some(&row) {
                self.rows.set_row_data(at, row);
            }
        }
        let say = app.global::<TodoText>();
        say.set_empty(self.len == 0 && self.more == 0);
        say.set_page(self.page as i32 + 1);
        say.set_pages(self.column.pages() as i32);
    }
}

#[cfg(test)]
mod tests {
    use protocol::{Date, Due};

    use super::*;

    #[test]
    fn the_list_changes_at_midnight_only_while_an_open_item_is_not_yet_overdue() {
        const UTC: TimeZone = TimeZone {
            offset_s: 0,
            next: None,
        };
        let item = |done, date| Todo {
            id: 0,
            title: "",
            done,
            due: Some(Due {
                date: Date(date),
                label: "",
            }),
        };
        let at = |items: &[Todo]| {
            let list = TodoList {
                items: items.into(),
                more: 0,
            };
            changes_at(&list, &UTC, UtcSeconds(86_400 + 60))
        };
        assert_eq!(at(&[item(false, 1)]), Some(UtcSeconds(2 * 86_400)));
        assert_eq!(at(&[item(false, 0), item(true, 1)]), None);
    }
}
