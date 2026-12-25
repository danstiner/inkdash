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
    let counts = Counts::of(&book);
    let total = match scope {
        Scope::Home if !book.categories.is_empty() => {
            book.categories.len() + usize::from(book.more_categories > 0) + 1
        }
        // A category's list has no "+N more": the recipes left out may be in any of them.
        Scope::Category(i) => counts.of[i],
        Scope::Home | Scope::All => counts.all + usize::from(book.more > 0),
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
        page: page.min(pages - 1),
        pages,
        per_page,
        book,
        scope,
        counts,
        all: text(pack, Key::PackCookAll),
        more: text(pack, Key::PackCookMore),
    })
}

/// The page, as `view` made it.
#[derive(Clone, Copy, Debug)]
pub struct View<'a> {
    /// The headline: the question, or the category's name, or "All recipes".
    pub title: &'a str,
    /// The cookbook may be missing recipes: the page shows `cloud-off`.
    pub partial: bool,
    /// The page shown, counted from 0, and how many there are. A pager is wanted over one.
    pub page: usize,
    pub pages: usize,
    per_page: usize,
    book: Cookbook<'a>,
    scope: Scope,
    counts: Counts,
    all: &'a str,
    more: &'a str,
}

impl<'a> View<'a> {
    /// The rows of the page, top to bottom.
    pub fn rows(&self) -> impl Iterator<Item = Row<'a>> + '_ {
        let book = self.book;
        let scope = self.scope;
        let categories = scope == Scope::Home && !book.categories.is_empty();
        let more = |count: u16| Row::More(More::new(self.more, usize::from(count)));
        let named = book
            .categories
            .iter()
            .enumerate()
            .filter(move |_| categories)
            .map(move |(index, c)| Row::Category {
                index,
                name: c.0,
                count: self.counts.of[index],
            });
        let left_out = (categories && book.more_categories > 0).then(|| more(book.more_categories));
        let all = categories.then_some(Row::All {
            label: self.all,
            count: self.counts.all,
        });
        let recipes = book
            .recipes
            .iter()
            .filter(move |e| !categories && holds(scope, e))
            .map(Row::Recipe);
        let rest = (!categories && !matches!(scope, Scope::Category(_)) && book.more > 0)
            .then(|| more(book.more));
        named
            .chain(left_out)
            .chain(all)
            .chain(recipes)
            .chain(rest)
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

/// How many listed recipes are in each category and in all.
#[derive(Clone, Copy, Debug)]
struct Counts {
    of: [usize; CATEGORIES_MAX],
    all: usize,
}

impl Counts {
    fn of(book: &Cookbook<'_>) -> Self {
        let mut counts = Counts {
            of: [0; CATEGORIES_MAX],
            all: 0,
        };
        for recipe in book.recipes.iter() {
            counts.all += 1;
            for (i, n) in counts.of.iter_mut().enumerate() {
                *n += usize::from(holds(Scope::Category(i), &recipe));
            }
        }
        counts
    }
}

/// A recipe is in the list of `scope`.
fn holds(scope: Scope, entry: &Entry<'_>) -> bool {
    match scope {
        Scope::Category(i) => entry.categories >> i & 1 == 1,
        Scope::Home | Scope::All => true,
    }
}
