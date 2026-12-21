//! What the cooking picker says: today's plan, the categories, the recipe lists and their pages.
//! No drawing.

use std::fmt;

use localepack::Strings;
use protocol::cooking::{CATEGORIES_MAX, Cookbook, Day, Entry, PLANNED_DAYS, PLANNED_MAX, Planned};
use protocol::{TimeZone, UtcSeconds};

use crate::days;
use crate::strings::{Key, text};

/// The most meals the first page lists before its "+N more".
pub const PLAN_ROWS: usize = 3;

/// The page's room, in px, from the top of its body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Room {
    /// Where the body starts: the first label, or a category's first row.
    pub top: u16,
    /// Where a list that has no pager ends.
    pub end: u16,
    /// Where a list with a pager ends, above the pager.
    pub end_paged: u16,
    pub label: u16,
    pub row: u16,
    /// The line "+N more" of the plan takes `label`, and the gap before BROWSE this much.
    pub gap: u16,
}

impl Room {
    /// The E1003's picker.
    pub const E1003: Room = Room {
        top: 184,
        end: 1372,
        end_paged: 1244,
        label: 56,
        row: 72,
        gap: 24,
    };
}

/// Which list the page shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// The plan and the categories, or the recipes under BROWSE when there are no categories.
    Home,
    /// The recipes of the category at this index.
    Category(usize),
    /// Every recipe the cookbook lists.
    All,
}

/// What the picker says at `now` for `scope`, on `page` (counted from 0, held to the last), or
/// `None` when there is no cookbook, or `scope` names a category it does not list.
///
/// A cookbook is fresh for the house's date and the day after, as the calendar is, and today's
/// plan is the day of its `planned` that the local date at `now` falls on. Past that the lists
/// stay and the plan goes: they hold until a fresh cookbook comes. Nothing is allocated.
pub fn view<'a>(
    book: Option<&Cookbook<'a>>,
    zone: &TimeZone,
    now: UtcSeconds,
    pack: Option<Strings<'a>>,
    scope: Scope,
    page: usize,
    room: Room,
) -> Option<View<'a>> {
    let book = *book?;
    if matches!(scope, Scope::Category(i) if i >= book.categories.len()) {
        return None;
    }
    let counts = Counts::of(&book);
    let has_categories = !book.categories.is_empty();
    let browsing_categories = scope == Scope::Home && has_categories;
    let plan = (scope == Scope::Home)
        .then(|| plan(&book, zone, now, pack))
        .flatten();
    let mut top = room.top;
    if scope == Scope::Home {
        if let Some(plan) = &plan {
            top += room.label + room.row * plan.meals().count() as u16;
            top += plan.more.map_or(0, |_| room.label) + room.gap;
        }
        top += room.label;
    }
    // A category's list has no "+N more": the recipes left out may be in any of them.
    let total = if browsing_categories {
        book.categories.len() + usize::from(book.more_categories > 0) + 1
    } else {
        counts.recipes(scope) + usize::from(book.more > 0 && !matches!(scope, Scope::Category(_)))
    };
    let fit = |end: u16| usize::from(end.saturating_sub(top) / room.row).max(1);
    let (per_page, pages) = if total <= fit(room.end) {
        (fit(room.end), 1)
    } else {
        let per_page = fit(room.end_paged);
        (per_page, total.div_ceil(per_page))
    };
    let title = match scope {
        Scope::Home => text(pack, Key::PackCookTitle),
        Scope::All => text(pack, Key::PackCookAll),
        Scope::Category(i) => book.categories.iter().nth(i).map_or("", |c| c.0),
    };
    Some(View {
        title,
        partial: book.partial,
        plan,
        browse: (scope == Scope::Home).then(|| text(pack, Key::PackCookBrowse)),
        top,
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

/// When the view next changes by itself, after `now`: the next local midnight, which moves
/// today's plan a day on; the day a cookbook dated ahead becomes today's; and going stale.
/// `None` without a cookbook.
pub fn changes_at(
    book: Option<&Cookbook<'_>>,
    zone: &TimeZone,
    now: UtcSeconds,
) -> Option<UtcSeconds> {
    let book = book?;
    let mut at = zone.next_day_start(now);
    let stale = days::stale_at(book.date, zone);
    if now < stale {
        at = at.min(stale);
    }
    if days::today_index(book.date, zone, now) < 0 {
        at = at.min(zone.day_start(book.date));
    }
    Some(at)
}

/// The cookbook covers today: a plan can be shown. When it does not, a fresh cookbook is wanted.
pub fn covers_today(book: &Cookbook<'_>, zone: &TimeZone, now: UtcSeconds) -> bool {
    (0..PLANNED_DAYS as i64).contains(&days::today_index(book.date, zone, now))
}

/// The page, as `view` made it.
#[derive(Clone, Copy, Debug)]
pub struct View<'a> {
    /// The headline: the question, or the category's name, or "All recipes".
    pub title: &'a str,
    /// The cookbook may be missing recipes: the page shows `cloud-off`.
    pub partial: bool,
    /// Today's plan, on the first page, when there is one.
    pub plan: Option<Plan<'a>>,
    /// The label over the list, on the first page.
    pub browse: Option<&'a str>,
    /// Where the list's first row starts, in px.
    pub top: u16,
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
        let more_categories = book.more_categories;
        let more_recipes = book.more;
        let named = book
            .categories
            .iter()
            .enumerate()
            .filter(move |_| categories)
            .map(|(i, c)| Item::Category(i, c.0));
        let left_out = (categories && more_categories > 0).then_some(Item::More(more_categories));
        let all = categories.then_some(Item::All);
        let recipes = book
            .recipes
            .iter()
            .filter(move |e| !categories && holds(scope, e))
            .map(Item::Recipe);
        let rest = (!categories && !matches!(scope, Scope::Category(_)) && more_recipes > 0)
            .then_some(Item::More(more_recipes));
        named
            .chain(left_out)
            .chain(all)
            .chain(recipes)
            .chain(rest)
            .skip(self.page * self.per_page)
            .take(self.per_page)
            .map(|item| match item {
                Item::Category(i, name) => Row::Category {
                    index: i,
                    name,
                    count: self.counts.of[i],
                },
                Item::All => Row::All {
                    label: self.all,
                    count: self.counts.all,
                },
                Item::Recipe(entry) => Row::Recipe(entry),
                Item::More(count) => Row::More(More {
                    pattern: self.more,
                    count: usize::from(count),
                }),
            })
    }
}

/// What a list holds, before its text and counts.
enum Item<'a> {
    Category(usize, &'a str),
    All,
    Recipe(Entry<'a>),
    More(u16),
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
    /// Every recipe listed, last under BROWSE.
    All {
        label: &'a str,
        count: usize,
    },
    Recipe(Entry<'a>),
    /// The last row of a list the cookbook left items out of.
    More(More<'a>),
}

/// Today's meals, up to [`PLAN_ROWS`], and the count of the rest.
#[derive(Clone, Copy, Debug)]
pub struct Plan<'a> {
    pub label: &'a str,
    /// How many rows are listed: at most [`PLAN_ROWS`].
    meals: [Option<Planned<'a>>; PLAN_ROWS],
    /// The meals not listed: those past the rows and those the cookbook left out.
    pub more: Option<More<'a>>,
}

impl<'a> Plan<'a> {
    /// The listed meals, in the order planned.
    pub fn meals(&self) -> impl Iterator<Item = Planned<'a>> + '_ {
        self.meals.iter().flatten().copied()
    }
}

/// How many items a list leaves out, written through [`Display`](fmt::Display) with the pack's
/// pattern: each `{}` is replaced by the number. A pattern with no `{}` is written as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct More<'a> {
    pattern: &'a str,
    pub count: usize,
}

impl fmt::Display for More<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, part) in self.pattern.split("{}").enumerate() {
            if i > 0 {
                write!(out, "{}", self.count)?;
            }
            out.write_str(part)?;
        }
        Ok(())
    }
}

/// Today's plan, or `None` when the cookbook does not cover today or nothing is planned.
fn plan<'a>(
    book: &Cookbook<'a>,
    zone: &TimeZone,
    now: UtcSeconds,
    pack: Option<Strings<'a>>,
) -> Option<Plan<'a>> {
    let day: Day<'a> = usize::try_from(days::today_index(book.date, zone, now))
        .ok()
        .filter(|i| *i < PLANNED_DAYS)
        .and_then(|i| book.planned.iter().nth(i))?;
    let mut meals = [None; PLAN_ROWS];
    let mut listed = 0;
    for (slot, meal) in meals.iter_mut().zip(day.meals.iter()) {
        *slot = Some(meal);
        listed += 1;
    }
    let left = day.meals.len() - listed + usize::from(day.more);
    debug_assert!(day.meals.len() <= PLANNED_MAX);
    if listed == 0 && left == 0 {
        return None;
    }
    Some(Plan {
        label: text(pack, Key::PackCookPlanned),
        meals,
        more: (left > 0).then(|| More {
            pattern: text(pack, Key::PackCookMore),
            count: left,
        }),
    })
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
                *n += usize::from((recipe.categories >> i) & 1 == 1);
            }
        }
        counts
    }

    /// The recipes a recipe list of `scope` holds.
    fn recipes(&self, scope: Scope) -> usize {
        match scope {
            Scope::Category(i) => self.of[i],
            Scope::Home | Scope::All => self.all,
        }
    }
}

/// A recipe is in the list of `scope`.
fn holds(scope: Scope, entry: &Entry<'_>) -> bool {
    match scope {
        Scope::Category(i) => entry.categories >> i & 1 == 1,
        Scope::Home | Scope::All => true,
    }
}
