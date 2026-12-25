//! The picker page's texts: what `screens/picker.slint` shows for a [`picker::View`], in a
//! model made at start, so a look that changes nothing sets nothing and allocates nothing.

use std::fmt::Write as _;
use std::rc::Rc;

use slint::{ComponentHandle, Model, ModelRc, VecModel};

use crate::picker::{Room, Row, View};
use crate::{App, CookingPlace, Picker, PickerRow};

/// The bytes made at start for a count or a "+N more". A longer text grows the buffer once.
const TEXT: usize = 64;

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
    /// The model is in the app.
    installed: bool,
}

impl Shown {
    /// The page's rows, made for `room`.
    pub fn new(room: Room) -> Self {
        Shown {
            rows: Rc::new(VecModel::from(vec![PickerRow::default(); room.rows])),
            text: String::with_capacity(TEXT),
            installed: false,
        }
    }

    /// Gives the app `view`. Only what differs is set.
    pub fn show(&mut self, app: &App, view: &View<'_>) {
        let picker = app.global::<Picker>();
        if !self.installed {
            picker.set_rows(ModelRc::from(self.rows.clone()));
            self.installed = true;
        }
        let mut shown = 0;
        for (at, row) in view.rows().enumerate() {
            let Some(kept) = self.rows.row_data(at) else {
                debug_assert!(false, "a page has more rows than the model holds");
                break;
            };
            self.text.clear();
            // Writing to a String cannot fail.
            let (text, count, note) = match row {
                Row::Category { name, count, .. } => {
                    let _ = write!(self.text, "{count}");
                    (name, self.text.as_str(), false)
                }
                Row::All { label, count } => {
                    let _ = write!(self.text, "{count}");
                    (label, self.text.as_str(), false)
                }
                Row::Recipe(entry) => (entry.name, "", false),
                Row::More(more) => {
                    let _ = write!(self.text, "{more}");
                    (self.text.as_str(), "", true)
                }
            };
            if kept.text != text || kept.count != count || kept.note != note {
                let (text, count) = (text.into(), count.into());
                self.rows.set_row_data(at, PickerRow { text, count, note });
            }
            shown = at + 1;
        }
        // Slint's strings allocate, so the title is set only when it differs.
        if picker.get_title() != view.title {
            picker.set_title(view.title.into());
        }
        picker.set_shown(shown as i32);
        picker.set_back(view.back);
        picker.set_partial(view.partial);
        picker.set_page(view.page as i32 + 1);
        picker.set_pages(view.pages as i32);
    }
}
