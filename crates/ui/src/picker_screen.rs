//! The picker page's texts: what `screens/picker.slint` shows for a [`picker::View`], in a
//! model made at start, so a look that changes nothing sets nothing and allocates nothing.

use std::fmt::Write as _;
use std::rc::Rc;

use slint::{ComponentHandle, Model, VecModel};

use crate::picker::{Room, Row, View};
use crate::{App, CookingPlace, Picker, PickerRow};

/// The rows the page has room for, from the tokens: what [`picker::view`](crate::picker::view)
/// is given.
pub fn room(app: &App) -> Room {
    let place = app.global::<CookingPlace>();
    Room {
        rows: place.get_rows() as usize,
        paged: place.get_rows_paged() as usize,
    }
}

/// What the picker page shows now, for one app.
pub struct Shown {
    rows: Rc<VecModel<PickerRow>>,
    /// Where a count or a "+N more" is written before it is compared with the row's.
    text: String,
}

impl Shown {
    /// Gives `app` the page's rows, as many as its room.
    pub fn new(app: &App) -> Self {
        let rows = Rc::new(VecModel::from(vec![PickerRow::default(); room(app).rows]));
        app.global::<Picker>().set_rows(rows.clone().into());
        Shown {
            rows,
            text: String::new(),
        }
    }

    /// Gives the app `view`. Only what differs is set.
    pub fn show(&mut self, app: &App, view: &View<'_>) {
        let mut shown = 0;
        for (at, row) in view.rows().enumerate() {
            let Some(kept) = self.rows.row_data(at) else {
                debug_assert!(false, "a page has more rows than the model holds");
                break;
            };
            self.text.clear();
            // Writing to a String cannot fail.
            let (text, count, note) = match row {
                Row::Category { name, count, .. } | Row::All { label: name, count } => {
                    let _ = write!(self.text, "{count}");
                    (name, self.text.as_str(), false)
                }
                Row::Recipe(entry) => (entry.name, "", false),
                Row::More(more) => {
                    let _ = write!(self.text, "{more}");
                    (self.text.as_str(), "", true)
                }
            };
            // Slint's strings allocate: one is made only where it differs.
            let mut new = kept.clone();
            if new.text != text {
                new.text = text.into();
            }
            if new.count != count {
                new.count = count.into();
            }
            new.note = note;
            if new != kept {
                self.rows.set_row_data(at, new);
            }
            shown = at + 1;
        }
        let picker = app.global::<Picker>();
        if picker.get_title() != view.title {
            picker.set_title(view.title.into());
        }
        picker.set_shown(shown as i32);
        picker.set_back(view.back);
        picker.set_page(view.page as i32 + 1);
        picker.set_pages(view.pages as i32);
    }
}
