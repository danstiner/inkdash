//! The picker page's texts: what `screens/picker.slint` shows for a [`picker::View`], kept in
//! models made at start, so a page turn sets the rows that changed and a second look sets nothing.
//! Where each part is drawn is the page's own; the view says where the list starts.

use std::cell::RefCell;
use std::fmt::Write as _;
use std::rc::Rc;

use slint::{ComponentHandle, Model, ModelRc, VecModel};

use protocol::cooking::{Category, Cookbook, Day, Entry, Planned, RecipeId};
use protocol::{Date, TimeZone, UtcSeconds};

use crate::picker::{PLAN_ROWS, Room, Row, Scope, View, view};
use crate::{App, Picker, PickerRow, RowKind};

/// The rows a list holds at most: the room from the first label to the bottom margin.
pub const LIST_ROWS: usize =
    (Room::E1003.end - Room::E1003.top) as usize / Room::E1003.row as usize;

/// The bytes made at start for a count or a "+N more" row. A longer text is cut, and logged
/// once, so that no look allocates.
const ROOM: usize = 256;

/// What the picker page shows now.
pub struct Shown {
    plan: Rc<VecModel<PickerRow>>,
    rows: Rc<VecModel<PickerRow>>,
    /// Where a count or a "+N more" is written before it is compared with the row's.
    text: String,
    /// The text was too long for its room, and the log has said so.
    overflowed: bool,
}

impl Default for Shown {
    fn default() -> Self {
        Self::new()
    }
}

impl Shown {
    /// The page's models, made at their cap.
    pub fn new() -> Self {
        let blank = |n| Rc::new(VecModel::from(vec![PickerRow::default(); n]));
        Shown {
            plan: blank(PLAN_ROWS),
            rows: blank(LIST_ROWS),
            text: String::with_capacity(ROOM),
            overflowed: false,
        }
    }

    /// Gives the app `view`, or an empty page for none; Slint redraws only what differs.
    pub fn apply(&mut self, app: &App, view: Option<&View<'_>>) {
        let picker = app.global::<Picker>();
        // An app that has no models yet is given these, whichever it is.
        if picker.get_rows().row_count() != LIST_ROWS {
            picker.set_plan(ModelRc::from(self.plan.clone()));
            picker.set_rows(ModelRc::from(self.rows.clone()));
        }
        let plan = view.and_then(|v| v.plan.as_ref());
        let mut count = 0;
        for (at, meal) in plan.iter().flat_map(|p| p.meals()).enumerate() {
            set_row(&self.plan, at, RowKind::Tap, meal.name, "");
            count = at + 1;
        }
        clear_from(&self.plan, count);
        set_if(picker.get_plan_count(), count as i32, |n| {
            picker.set_plan_count(n)
        });
        self.text.clear();
        if let Some(more) = plan.and_then(|p| p.more) {
            self.write(format_args!("{more}"));
        }
        set_text(&picker.get_plan_more(), &self.text, |t| {
            picker.set_plan_more(t.into())
        });
        set_text(
            &picker.get_plan_label(),
            plan.map_or("", |p| p.label),
            |t| picker.set_plan_label(t.into()),
        );
        set_text(
            &picker.get_browse_label(),
            view.and_then(|v| v.browse).unwrap_or(""),
            |t| picker.set_browse_label(t.into()),
        );
        set_text(&picker.get_title(), view.map_or("", |v| v.title), |t| {
            picker.set_title(t.into())
        });
        let rows = self.apply_rows(view);
        clear_from(&self.rows, rows);
        let flags = view.map_or((false, false, 1, 1, 0), |v| {
            (
                v.back(),
                v.partial,
                v.page as i32 + 1,
                v.pages as i32,
                v.top,
            )
        });
        set_if(picker.get_back(), flags.0, |b| picker.set_back(b));
        set_if(picker.get_partial(), flags.1, |b| picker.set_partial(b));
        set_if(picker.get_page(), flags.2, |n| picker.set_page(n));
        set_if(picker.get_pages(), flags.3, |n| picker.set_pages(n));
        set_if(picker.get_top(), f32::from(flags.4), |y| {
            picker.set_top(y);
        });
    }

    /// Appends `text` to the buffer, to its room: the rest is cut, and logged once.
    fn write(&mut self, text: std::fmt::Arguments<'_>) {
        struct Bounded<'a>(&'a mut String);
        impl std::fmt::Write for Bounded<'_> {
            fn write_str(&mut self, s: &str) -> std::fmt::Result {
                if self.0.len() + s.len() > ROOM {
                    return Err(std::fmt::Error);
                }
                self.0.push_str(s);
                Ok(())
            }
        }
        if Bounded(&mut self.text).write_fmt(text).is_err() && !self.overflowed {
            self.overflowed = true;
            log::warn!("a picker text is longer than {ROOM} bytes; the rest is cut");
        }
    }

    /// Writes the list's rows into the model; how many there are.
    fn apply_rows(&mut self, view: Option<&View<'_>>) -> usize {
        debug_assert!(
            view.is_none_or(|v| v.rows().count() <= LIST_ROWS),
            "a page has more rows than the models hold"
        );
        let mut count = 0;
        for (at, row) in view
            .iter()
            .flat_map(|v| v.rows())
            .take(LIST_ROWS)
            .enumerate()
        {
            self.text.clear();
            let (kind, name) = match row {
                Row::Category { name, count, .. } => {
                    self.write(format_args!("{count}"));
                    (RowKind::Tap, name)
                }
                Row::All { label, count } => {
                    self.write(format_args!("{count}"));
                    (RowKind::Tap, label)
                }
                Row::Recipe(entry) => (RowKind::Tap, entry.name),
                Row::More(more) => {
                    self.write(format_args!("{more}"));
                    (RowKind::Note, "")
                }
            };
            // A "+N more" row's words are its own, with no count at the right.
            if kind == RowKind::Note {
                set_row(&self.rows, at, kind, &self.text, "");
            } else {
                set_row(&self.rows, at, kind, name, &self.text);
            }
            count = at + 1;
        }
        count
    }
}

/// Gives `model`'s row `at` these words, if it does not have them.
fn set_row(model: &VecModel<PickerRow>, at: usize, kind: RowKind, text: &str, count: &str) {
    let Some(row) = model.row_data(at) else {
        return;
    };
    if row.kind != kind || row.text != text || row.count != count {
        model.set_row_data(
            at,
            PickerRow {
                kind,
                text: text.into(),
                count: count.into(),
            },
        );
    }
}

/// Empties the rows of `model` from `from` on.
fn clear_from(model: &VecModel<PickerRow>, from: usize) {
    for at in from..model.row_count() {
        if model.row_data(at).is_some_and(|r| r.kind != RowKind::None) {
            model.set_row_data(at, PickerRow::default());
        }
    }
}

/// Calls `set` with `new` when it is not `now`.
fn set_if<T: PartialEq>(now: T, new: T, set: impl FnOnce(T)) {
    if now != new {
        set(new);
    }
}

/// Calls `set` with `new` when it is not the text `now`.
fn set_text(now: &slint::SharedString, new: &str, set: impl FnOnce(&str)) {
    if now != new {
        set(new);
    }
}

/// The page as the gallery shows it: a cookbook of eleven categories, so the list has a pager,
/// four meals planned today, and recipes it may lack. The page's models are kept for the thread,
/// made on the first look, so a later turn onto the page allocates nothing.
pub fn show_sample(app: &App) {
    thread_local! {
        static KEPT: RefCell<Option<Shown>> = const { RefCell::new(None) };
    }
    const DATE: Date = Date(20_454);
    const MEALS: [&str; 3] = [
        "Porridge with stewed plums",
        "Leek and potato soup",
        "Slow-braised short ribs",
    ];
    const RECIPES: [&str; 11] = [
        "Slow-braised short ribs",
        "Leek and potato soup",
        "Honey oat loaf",
        "Roast carrots",
        "Sticky toffee pudding",
        "Porridge with stewed plums",
        "Herb salad",
        "Plum jam",
        "Ginger cordial",
        "Cheese straws",
        "Tomato sauce",
    ];
    const NAMES: [&str; 11] = [
        "Mains",
        "Soups",
        "Bakes",
        "Sides",
        "Puddings",
        "Breakfast",
        "Salads",
        "Preserves",
        "Drinks",
        "Snacks",
        "Sauces",
    ];
    let id = |n: u8| RecipeId([n; 16]);
    let meals: [Planned<'_>; 3] = std::array::from_fn(|i| Planned {
        id: id(i as u8),
        name: MEALS[i],
    });
    let days = [
        Day {
            meals: meals.as_slice().into(),
            more: 1,
        },
        Day {
            meals: [].as_slice().into(),
            more: 0,
        },
    ];
    let categories = NAMES.map(Category);
    // Each category has a recipe, as the add-on sends only categories that do.
    let recipes: [Entry<'_>; 11] = std::array::from_fn(|i| Entry {
        id: id(i as u8),
        name: RECIPES[i],
        categories: 1 << i,
    });
    let book = Cookbook {
        date: DATE,
        rev: 1,
        partial: true,
        planned: days.as_slice().into(),
        categories: categories.as_slice().into(),
        more_categories: 0,
        recipes: recipes.as_slice().into(),
        more: 0,
    };
    let zone = TimeZone {
        offset_s: 0,
        next: None,
    };
    let noon = UtcSeconds(i64::from(DATE.0) * 86_400 + 12 * 3600);
    let sample = view(Some(&book), &zone, noon, None, Scope::Home, 0, Room::E1003);
    KEPT.with_borrow_mut(|kept| {
        kept.get_or_insert_with(Shown::new)
            .apply(app, sample.as_ref());
    });
}
