//! The cooking picker's view, as a table of cookbooks and clocks.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use protocol::cooking::{
    CATEGORIES_MAX, Category, Cookbook, Day, Entry, PLANNED_MAX, Planned, RECIPES_MAX, RecipeId,
};
use protocol::{Date, TimeZone, UtcSeconds};
use ui::picker::{PLAN_ROWS, Room, Row, Scope, View, changes_at, covers_today, view};

/// Counts this thread's allocations while `COUNTING`, so a test can say a second look takes none.
struct Counting;

thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
    static ALLOCS: Cell<usize> = const { Cell::new(0) };
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if COUNTING.with(Cell::get) {
            ALLOCS.with(|n| n.set(n.get() + 1));
        }
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// Meals planned, the day's own count left out, the rows listed, the "+N more" row, and where the list starts.
type Case = (
    usize,
    u16,
    &'static [&'static str],
    Option<&'static str>,
    u16,
);

const UTC: TimeZone = TimeZone {
    offset_s: 0,
    next: None,
};
const ROOM: Room = Room::E1003;
const DATE: Date = Date(20_000);

/// Noon of the day `days` after the cookbook's date.
fn noon(days: i64) -> UtcSeconds {
    UtcSeconds((i64::from(DATE.0) + days) * 86_400 + 12 * 3600)
}

fn id(n: usize) -> RecipeId {
    let mut id = [0; 16];
    id[..8].copy_from_slice(&(n as u64).to_be_bytes());
    RecipeId(id)
}

fn names(n: usize) -> Vec<String> {
    (0..n).map(|i| format!("Recipe {i:03}")).collect()
}

/// The parts of a cookbook, for the tests to borrow.
struct Parts {
    meals: [Vec<Planned<'static>>; 2],
    more: [u16; 2],
    categories: Vec<Category<'static>>,
    recipes: Vec<Entry<'static>>,
}

impl Parts {
    /// `recipes` recipes, the i-th in the category `i % categories` (when there are any) and in
    /// the first when `i` is a multiple of 5.
    fn new(recipes: usize, categories: usize) -> Self {
        let names: &'static [String] = Box::leak(names(recipes).into_boxed_slice());
        let category_names: [&str; 5] = ["Mains", "Soups", "Bakes", "Sides", "Puddings"];
        Parts {
            meals: [vec![], vec![]],
            more: [0, 0],
            categories: (0..categories)
                .map(|i| Category(category_names.get(i).copied().unwrap_or("Other")))
                .collect(),
            recipes: names
                .iter()
                .enumerate()
                .map(|(i, name)| Entry {
                    id: id(i),
                    name,
                    categories: if categories == 0 {
                        0
                    } else {
                        (1 << (i % categories)) | u32::from(i % 5 == 0)
                    },
                })
                .collect(),
        }
    }

    fn plan(mut self, day: usize, meals: usize, more: u16) -> Self {
        self.meals[day] = (0..meals)
            .map(|i| Planned {
                id: id(1000 + i),
                name: [
                    "Porridge", "Soup", "Roast", "Pie", "Cake", "Tea", "Toast", "Ham",
                ][i % 8],
            })
            .collect();
        self.more[day] = more;
        self
    }

    fn book(&self, partial: bool, more: u16, more_categories: u16) -> Cookbook<'_> {
        let days: Vec<Day<'_>> = (0..2)
            .map(|d| Day {
                meals: self.meals[d].as_slice().into(),
                more: self.more[d],
            })
            .collect();
        Cookbook {
            date: DATE,
            rev: 1,
            partial,
            planned: (&*Box::leak(days.into_boxed_slice())).into(),
            categories: self.categories.as_slice().into(),
            more_categories,
            recipes: self.recipes.as_slice().into(),
            more,
        }
    }
}

fn look<'a>(book: &Cookbook<'a>, at: UtcSeconds, scope: Scope, page: usize) -> View<'a> {
    view(Some(book), &UTC, at, None, scope, page, ROOM).expect("a view")
}

fn texts(view: &View<'_>) -> Vec<String> {
    view.rows()
        .map(|row| match row {
            Row::Category { name, count, .. } => format!("{name} {count}"),
            Row::All { label, count } => format!("{label} {count}"),
            Row::Recipe(e) => e.name.to_string(),
            Row::More(more) => more.to_string(),
        })
        .collect()
}

fn plan_texts(view: &View<'_>) -> Vec<String> {
    let plan = view.plan.as_ref().expect("a plan");
    plan.meals()
        .map(|m| m.name.to_string())
        .chain(plan.more.map(|m| m.to_string()))
        .collect()
}

#[test]
fn no_cookbook_or_a_category_it_does_not_list_gives_no_view() {
    assert!(view(None, &UTC, noon(0), None, Scope::Home, 0, ROOM).is_none());
    let parts = Parts::new(3, 2);
    let book = parts.book(false, 0, 0);
    for scope in [Scope::Category(2), Scope::Category(31)] {
        assert!(view(Some(&book), &UTC, noon(0), None, scope, 0, ROOM).is_none());
    }
    assert!(
        view(
            Some(&book),
            &UTC,
            noon(0),
            None,
            Scope::Category(1),
            0,
            ROOM
        )
        .is_some()
    );
}

#[test]
fn the_plan_is_the_day_the_house_clock_is_on_and_goes_when_the_cookbook_is_two_days_old() {
    let parts = Parts::new(4, 0).plan(0, 2, 0).plan(1, 1, 0);
    let book = parts.book(false, 0, 0);
    // (days after the cookbook's date, the plan shown)
    let table: [(i64, Option<Vec<&str>>); 5] = [
        (-1, None),
        (0, Some(vec!["Porridge", "Soup"])),
        (1, Some(vec!["Porridge"])),
        (2, None),
        (30, None),
    ];
    for (day, plan) in table {
        let v = look(&book, noon(day), Scope::Home, 0);
        assert_eq!(v.plan.is_some(), plan.is_some(), "day {day}");
        if let Some(plan) = plan {
            assert_eq!(plan_texts(&v), plan, "day {day}");
        }
        assert_eq!(covers_today(&book, &UTC, noon(day)), (0..=1).contains(&day));
        // The recipes stay when the plan goes.
        assert_eq!(texts(&v).len(), 4, "day {day}");
    }
}

#[test]
fn the_plan_follows_the_house_date_not_the_utc_date() {
    let parts = Parts::new(1, 0).plan(0, 1, 0).plan(1, 2, 0);
    let book = parts.book(false, 0, 0);
    let behind = TimeZone {
        offset_s: -5 * 3600,
        next: None,
    };
    // 02:00 UTC of day 1 is still day 0 five hours behind.
    let at = UtcSeconds((i64::from(DATE.0) + 1) * 86_400 + 2 * 3600);
    let v = view(Some(&book), &behind, at, None, Scope::Home, 0, ROOM).unwrap();
    assert_eq!(plan_texts(&v), ["Porridge"]);
    let v = view(Some(&book), &UTC, at, None, Scope::Home, 0, ROOM).unwrap();
    assert_eq!(plan_texts(&v), ["Porridge", "Soup"]);
}

#[test]
fn an_empty_plan_is_left_out_with_its_rows_and_browse_moves_up() {
    let none = Parts::new(2, 2);
    let none_book = none.book(false, 0, 0);
    let v = look(&none_book, noon(0), Scope::Home, 0);
    assert!(v.plan.is_none());
    assert_eq!(v.top, ROOM.top + ROOM.label);
    assert_eq!(v.browse, Some("Browse"));
    let full = Parts::new(2, 2).plan(0, 3, 0);
    let full_book = full.book(false, 0, 0);
    let v = look(&full_book, noon(0), Scope::Home, 0);
    // 184 + label 56 + 3 rows of 72 + gap 24 + label 56
    assert_eq!(v.top, 536);
}

#[test]
fn a_plan_lists_three_meals_and_counts_the_rest_with_the_days_own_count() {
    let table: [Case; 5] = [
        (1, 0, &["Porridge"], None, 536 - 72 * 2),
        (3, 0, &["Porridge", "Soup", "Roast"], None, 536),
        (4, 0, &["Porridge", "Soup", "Roast"], Some("+1 more"), 592),
        (
            PLANNED_MAX,
            0,
            &["Porridge", "Soup", "Roast"],
            Some("+5 more"),
            592,
        ),
        (5, 3, &["Porridge", "Soup", "Roast"], Some("+5 more"), 592),
    ];
    for (meals, more, listed, count, top) in table {
        let parts = Parts::new(2, 2).plan(0, meals, more);
        let book = parts.book(false, 0, 0);
        let v = look(&book, noon(0), Scope::Home, 0);
        let mut expect: Vec<String> = listed.iter().map(|s| s.to_string()).collect();
        expect.extend(count.map(String::from));
        assert_eq!(plan_texts(&v), expect, "{meals} meals, {more} more");
        assert_eq!(v.top, top, "{meals} meals, {more} more");
    }
    assert_eq!(PLAN_ROWS, 3);
}

#[test]
fn with_no_categories_the_recipes_are_under_browse_and_the_cookbooks_count_follows() {
    let parts = Parts::new(3, 0);
    let book = parts.book(false, 4, 0);
    let v = look(&book, noon(0), Scope::Home, 0);
    assert_eq!(v.title, "What's cooking?");
    assert_eq!(v.browse, Some("Browse"));
    assert_eq!(
        texts(&v),
        ["Recipe 000", "Recipe 001", "Recipe 002", "+4 more"]
    );
    assert_eq!((v.page, v.pages), (0, 1));
    let book = parts.book(false, 0, 0);
    assert_eq!(texts(&look(&book, noon(0), Scope::Home, 0)).len(), 3);
}

#[test]
fn categories_are_counted_and_all_recipes_comes_last() {
    let parts = Parts::new(10, 3);
    let book = parts.book(false, 0, 0);
    let v = look(&book, noon(0), Scope::Home, 0);
    // Recipe i is in category i % 3, and in the first when i % 5 == 0.
    assert_eq!(
        texts(&v),
        ["Mains 5", "Soups 3", "Bakes 3", "All recipes 10"]
    );
    let book = parts.book(false, 7, 2);
    assert_eq!(
        texts(&look(&book, noon(0), Scope::Home, 0)),
        ["Mains 5", "Soups 3", "Bakes 3", "+2 more", "All recipes 10"]
    );
}

#[test]
fn a_category_lists_its_recipes_alone_with_its_name_for_a_title_and_no_more_row() {
    let parts = Parts::new(10, 3);
    let book = parts.book(true, 9, 0);
    let v = look(&book, noon(0), Scope::Category(1), 0);
    assert_eq!(v.title, "Soups");
    assert!(v.browse.is_none() && v.plan.is_none());
    assert_eq!(v.top, ROOM.top);
    assert_eq!(texts(&v), ["Recipe 001", "Recipe 004", "Recipe 007"]);
    // The category's bit is shared by recipes 0, 5: the first category's list.
    let v = look(&book, noon(0), Scope::Category(0), 0);
    assert_eq!(
        texts(&v),
        [
            "Recipe 000",
            "Recipe 003",
            "Recipe 005",
            "Recipe 006",
            "Recipe 009"
        ]
    );
}

#[test]
fn all_recipes_ends_in_the_more_row_and_a_partial_cookbook_says_so() {
    let parts = Parts::new(2, 2);
    for (partial, more) in [(false, 0), (false, 6), (true, 0)] {
        let book = parts.book(partial, more, 0);
        let v = look(&book, noon(0), Scope::All, 0);
        assert_eq!(v.title, "All recipes");
        assert_eq!(v.partial, partial);
        let mut expect = vec!["Recipe 000".to_string(), "Recipe 001".to_string()];
        if more > 0 {
            expect.push(format!("+{more} more"));
        }
        assert_eq!(texts(&v), expect);
    }
}

#[test]
fn a_list_over_a_page_has_a_pager_and_turns_forward_and_back_without_losing_a_row() {
    // From y 240 under BROWSE with no plan: 13 rows above the pager.
    let parts = Parts::new(RECIPES_MAX, CATEGORIES_MAX);
    let book = parts.book(false, 3, 0);
    let first = look(&book, noon(5), Scope::Home, 0);
    // 32 categories and "All recipes", and no more row.
    assert_eq!(first.top, 240);
    assert_eq!(first.pages, 33usize.div_ceil(13));
    let mut seen = Vec::new();
    for page in 0..first.pages {
        let v = look(&book, noon(5), Scope::Home, page);
        assert_eq!(v.page, page);
        assert!(v.rows().count() <= 13);
        seen.extend(texts(&v));
    }
    assert_eq!(seen.len(), 33);
    assert!(seen.last().unwrap().starts_with("All recipes 512"));

    // The recipes: a page of 16 rows (14 paged from y 184) and a last page with the more row.
    let v = look(&book, noon(5), Scope::All, 0);
    assert_eq!(v.pages, 513usize.div_ceil(14));
    let mut seen = Vec::new();
    for page in 0..v.pages {
        let rows = texts(&look(&book, noon(5), Scope::All, page));
        assert!(rows.len() <= 14);
        seen.extend(rows);
    }
    assert_eq!(seen.len(), 513);
    assert_eq!(seen[512], "+3 more");
    // Back from the last page reads the same rows as forward did.
    for page in (0..v.pages).rev() {
        let rows = texts(&look(&book, noon(5), Scope::All, page));
        assert_eq!(rows, seen[page * 14..(page * 14 + 14).min(513)]);
    }
    // A page past the end is held to the last one, and says so.
    let v = look(&book, noon(5), Scope::All, 99);
    assert_eq!(v.page, v.pages - 1);
}

#[test]
fn a_list_that_fits_takes_the_whole_room_with_no_pager() {
    let parts = Parts::new(16, 0);
    let book = parts.book(false, 0, 0);
    // From y 240 under BROWSE: 15 rows fit down to 1372, 13 above the pager.
    let v = look(&book, noon(5), Scope::Home, 0);
    assert_eq!((v.pages, v.rows().count()), (2, 13));
    let all = look(&book, noon(5), Scope::All, 0);
    // From 184: 16 rows fit.
    assert_eq!((all.pages, all.rows().count()), (1, 16));
    let parts = Parts::new(17, 0);
    let book = parts.book(false, 0, 0);
    let all = look(&book, noon(5), Scope::All, 0);
    assert_eq!((all.pages, all.rows().count()), (2, 14));
}

#[test]
fn a_page_is_given_at_least_a_row_whatever_the_room() {
    let parts = Parts::new(3, 0);
    let book = parts.book(false, 0, 0);
    let tiny = Room {
        end: 190,
        end_paged: 100,
        ..ROOM
    };
    let v = view(Some(&book), &UTC, noon(5), None, Scope::All, 0, tiny).unwrap();
    assert_eq!((v.pages, v.rows().count()), (3, 1));
}

#[test]
fn it_wakes_only_for_a_midnight_that_changes_the_page_or_brings_a_dated_ahead_cookbook_due() {
    let midnight = |days: i64| UtcSeconds((i64::from(DATE.0) + days) * 86_400);
    assert_eq!(changes_at(None, &UTC, noon(0)), None);
    // (meals today, meals tomorrow, now in days, the wake in days)
    let table = [
        (1, 0, 0, Some(1)),
        (1, 0, 1, None),
        (0, 1, 0, Some(1)),
        (0, 1, 1, Some(2)),
        (1, 1, 2, None),
        (1, 1, 30, None),
        (0, 0, 0, None),
        (0, 0, 1, None),
        // A cookbook dated ahead wakes the page when it comes due, whatever it plans.
        (1, 0, -3, Some(0)),
        (0, 0, -1, Some(0)),
    ];
    for (today, tomorrow, now, wake) in table {
        let mut parts = Parts::new(1, 0);
        if today > 0 {
            parts = parts.plan(0, today, 0);
        }
        if tomorrow > 0 {
            parts = parts.plan(1, tomorrow, 0);
        }
        let book = parts.book(false, 0, 0);
        assert_eq!(
            changes_at(Some(&book), &UTC, noon(now)),
            wake.map(midnight),
            "{today} and {tomorrow} meals, day {now}"
        );
    }
}

#[test]
fn a_page_turn_keeps_the_plan_and_where_the_list_starts() {
    let parts = Parts::new(RECIPES_MAX, CATEGORIES_MAX).plan(0, 4, 0);
    let book = parts.book(false, 0, 0);
    let first = look(&book, noon(0), Scope::Home, 0);
    assert!(first.pages > 1);
    for page in 1..first.pages {
        let v = look(&book, noon(0), Scope::Home, page);
        assert_eq!(plan_texts(&v), plan_texts(&first));
        assert_eq!((v.top, v.browse), (first.top, first.browse));
    }
}

#[test]
fn a_second_look_allocates_nothing() {
    let parts = Parts::new(RECIPES_MAX, 5).plan(0, 6, 2);
    let book = parts.book(true, 5, 1);
    for scope in [Scope::Home, Scope::All, Scope::Category(1)] {
        // Anything the first look warms up is not counted.
        let _ = texts(&look(&book, noon(0), scope, 1));
        COUNTING.with(|c| c.set(true));
        ALLOCS.with(|n| n.set(0));
        let v = view(Some(&book), &UTC, noon(0), None, scope, 1, ROOM).unwrap();
        let rows = v.rows().count();
        let plan = v.plan.map(|p| p.meals().count());
        let _ = changes_at(Some(&book), &UTC, noon(0));
        COUNTING.with(|c| c.set(false));
        assert!(rows > 0 && (scope != Scope::Home || plan == Some(3)));
        assert_eq!(ALLOCS.with(Cell::get), 0, "{scope:?}");
    }
}
