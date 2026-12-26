//! What the cookbook page says: the recipes, in the cookbook's order, and their pages. No
//! drawing.

use localepack::Strings;
use protocol::cooking::{Cookbook, Entry};

use crate::calendar::More;
use crate::strings::{Key, text};

/// How many rows the list has room for: alone, and above its pager.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Room {
    pub rows: usize,
    pub paged: usize,
}

/// What the page says on `page` (counted from 0, held to the last). Nothing is allocated.
///
/// A row's place holds for one `etag` of the cookbook: a caller that keeps a page across a
/// new `etag` starts again from the first.
pub fn view<'a>(
    book: &Cookbook<'a>,
    pack: Option<Strings<'a>>,
    page: usize,
    room: Room,
) -> View<'a> {
    let total = book.recipes.len() + usize::from(book.more > 0);
    let (per_page, pages) = if total <= room.rows {
        (room.rows, 1)
    } else {
        let per_page = room.paged.max(1);
        (per_page, total.div_ceil(per_page))
    };
    View {
        title: text(pack, Key::PackCookTitle),
        page: page.min(pages - 1),
        pages,
        per_page,
        book: *book,
        more: text(pack, Key::PackCalendarMore),
    }
}

/// The page, as `view` made it.
#[derive(Clone, Copy, Debug)]
pub struct View<'a> {
    pub title: &'a str,
    /// The page shown, counted from 0, and how many there are. A pager is wanted over one.
    pub page: usize,
    pub pages: usize,
    per_page: usize,
    book: Cookbook<'a>,
    more: &'a str,
}

impl<'a> View<'a> {
    /// The rows of the page, top to bottom.
    pub fn rows(&self) -> impl Iterator<Item = Row<'a>> + '_ {
        let left_out = self.book.more;
        let more = (left_out > 0).then(|| Row::More(More::new(self.more, left_out.into())));
        let recipes = self.book.recipes.iter().map(Row::Recipe);
        recipes
            .chain(more)
            .skip(self.page * self.per_page)
            .take(self.per_page)
    }
}

/// One row of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row<'a> {
    Recipe(Entry<'a>),
    /// The last row, when the cookbook left recipes out.
    More(More<'a>),
}
