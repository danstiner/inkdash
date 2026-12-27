//! The cookbook page's texts: what `screens/cookbook.slint` shows for a
//! [`cookbook_page::View`], in a model made at start, so a look that changes nothing sets
//! nothing and allocates nothing.

use std::fmt::Write as _;
use std::rc::Rc;

use slint::{ComponentHandle, Model, VecModel};

use crate::cookbook_page::{Room, Row, View};
use crate::{App, CookbookList, CookbookRow, CookingPlacement};

/// The rows the page has room for, from the tokens: what
/// [`cookbook_page::view`](crate::cookbook_page::view) is given.
pub fn room(app: &App) -> Room {
    let place = app.global::<CookingPlacement>();
    Room {
        rows: place.get_rows() as usize,
        paged: place.get_rows_paged() as usize,
    }
}

/// What the cookbook page shows now, for one app.
pub struct Shown {
    rows: Rc<VecModel<CookbookRow>>,
    /// Where a "+N more" is written before it is compared with the row's.
    text: String,
}

impl Shown {
    /// Gives `app` the page's rows, as many as its room.
    pub fn new(app: &App) -> Self {
        let rows = Rc::new(VecModel::from(vec![CookbookRow::default(); room(app).rows]));
        app.global::<CookbookList>().set_rows(rows.clone().into());
        Shown {
            rows,
            text: String::new(),
        }
    }

    /// Gives the app `view`, with the row at `pending` on the page shown pressed. Only what
    /// differs is set.
    pub fn show(&mut self, app: &App, view: &View<'_>, pending: Option<usize>) {
        let mut shown = 0;
        for (at, row) in view.rows().enumerate() {
            let Some(kept) = self.rows.row_data(at) else {
                debug_assert!(false, "a page has more rows than the model holds");
                break;
            };
            let (text, note) = match row {
                Row::Recipe(entry) => (entry.name, false),
                Row::More(more) => {
                    self.text.clear();
                    // Writing to a String cannot fail.
                    let _ = write!(self.text, "{more}");
                    (self.text.as_str(), true)
                }
            };
            // Slint's strings allocate: one is made only where it differs.
            if kept.text != text || kept.note != note {
                let text = text.into();
                self.rows.set_row_data(at, CookbookRow { text, note });
            }
            shown = at + 1;
        }
        let list = app.global::<CookbookList>();
        if list.get_title() != view.title {
            list.set_title(view.title.into());
        }
        list.set_shown(shown as i32);
        list.set_page(view.page as i32 + 1);
        list.set_pages(view.pages as i32);
        list.set_pending(pending.map_or(-1, |row| row as i32));
    }
}
