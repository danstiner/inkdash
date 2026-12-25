//! What the cooking picker says: the categories, the recipe lists and their pages. No drawing.

use localepack::Strings;
use protocol::cooking::{CATEGORIES_MAX, Cookbook, Entry};

use crate::calendar::More;
use crate::strings::{Key, text};

/// How many rows a list has room for: alone, and above its pager.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Room {
    pub rows: usize,
    pub paged: usize,
}

/// Which list the page shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// The categories, or the recipes when the cookbook has no categories.
    Home,
    /// The recipes of the category at this index.
    Category(usize),
    /// Every recipe the cookbook lists.
    All,
}

/// What the picker says for `scope`, on `page` (counted from 0, held to the last), or `None`
/// when `scope` names a category the cookbook does not list. Nothing is allocated.
///
/// A category's index and a row's place hold for one `rev` of the cookbook: a caller that
/// keeps a scope or a page across a new `rev` starts again from `Home`.
pub fn view<'a>(
    book: &Cookbook<'a>,
    pack: Option<Strings<'a>>,
    scope: Scope,
    page: usize,
    room: Room,
) -> Option<View<'a>> {
    let book = *book;
    let title = match scope {
        Scope::Home => text(pack, Key::PackCookTitle),
        Scope::All => text(pack, Key::PackCookAll),
        Scope::Category(i) => book.categories.iter().nth(i)?.0,
    };
    let back = scope != Scope::Home;
    // With no categories, home lists the recipes.
    let scope = if book.categories.is_empty() {
        Scope::All
    } else {
        scope
    };
    let mut counts = [0; CATEGORIES_MAX];
    for recipe in book.recipes.iter() {
        for (i, n) in counts.iter_mut().enumerate() {
            *n += (recipe.categories >> i & 1) as u16;
        }
    }
    let total = match scope {
        Scope::Home => book.categories.len() + usize::from(book.more_categories > 0) + 1,
        // A category's list has no "+N more": the recipes left out may be in any of them.
        Scope::Category(i) => counts[i].into(),
        Scope::All => book.recipes.len() + usize::from(book.more > 0),
    };
    let (per_page, pages) = if total <= room.rows {
        (room.rows, 1)
    } else {
        let per_page = room.paged.max(1);
        (per_page, total.div_ceil(per_page))
    };
    Some(View {
        title,
        partial: book.partial,
        back,
        page: page.min(pages - 1),
        pages,
        per_page,
        book,
        scope,
        counts,
        all: text(pack, Key::PackCookAll),
        more: text(pack, Key::PackCalendarMore),
    })
}

/// The page, as `view` made it.
#[derive(Clone, Copy, Debug)]
pub struct View<'a> {
    /// The headline: the question, or the category's name, or "All recipes".
    pub title: &'a str,
    /// The cookbook may be missing recipes: the page shows `cloud-off`.
    pub partial: bool,
    /// The list is a category's or every recipe: Back goes home.
    pub back: bool,
    /// The page shown, counted from 0, and how many there are. A pager is wanted over one.
    pub page: usize,
    pub pages: usize,
    per_page: usize,
    book: Cookbook<'a>,
    scope: Scope,
    /// How many listed recipes are in each category.
    counts: [u16; CATEGORIES_MAX],
    all: &'a str,
    more: &'a str,
}

impl<'a> View<'a> {
    /// The rows of the page, top to bottom.
    pub fn rows(&self) -> impl Iterator<Item = Row<'a>> + '_ {
        let View { book, scope, .. } = *self;
        let more = |count: u16| (count > 0).then(|| Row::More(More::new(self.more, count.into())));
        let categories = (scope == Scope::Home).then(|| {
            let named = book.categories.iter().enumerate();
            let named = named.map(|(index, c)| Row::Category {
                index,
                name: c.0,
                count: self.counts[index].into(),
            });
            let all = Row::All {
                label: self.all,
                count: book.recipes.len(),
            };
            named.chain(more(book.more_categories)).chain([all])
        });
        let recipes = (scope != Scope::Home).then(|| {
            let listed = book.recipes.iter().filter(move |e| match scope {
                Scope::Category(i) => e.categories >> i & 1 == 1,
                _ => true,
            });
            let rest = (scope == Scope::All).then(|| more(book.more)).flatten();
            listed.map(Row::Recipe).chain(rest)
        });
        let rows = categories.into_iter().flatten();
        rows.chain(recipes.into_iter().flatten())
            .skip(self.page * self.per_page)
            .take(self.per_page)
    }
}

/// One row of a list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row<'a> {
    /// A category, by its index in the cookbook, and how many listed recipes are in it.
    Category {
        index: usize,
        name: &'a str,
        count: usize,
    },
    /// Every recipe listed, after the categories.
    All {
        label: &'a str,
        count: usize,
    },
    Recipe(Entry<'a>),
    /// The last row of a list the cookbook left items out of.
    More(More<'a>),
}
