//! The cooking picker's view: its lists, their counts and their pages.

use protocol::cooking::{CATEGORIES_MAX, Category, Cookbook, Entry, RECIPES_MAX, RecipeId};
use ui::picker::{Room, Row, Scope, View, view};

const ROOM: Room = Room {
    rows: 16,
    paged: 14,
};

/// The parts of a cookbook, for the tests to borrow.
struct Parts {
    names: Vec<String>,
    categories: Vec<Category<'static>>,
    masks: Vec<u32>,
}

impl Parts {
    /// `recipes` recipes, the i-th in the category `i % categories` (when there are any) and in
    /// the first when `i` is a multiple of 5.
    fn new(recipes: usize, categories: usize) -> Self {
        let named = ["Mains", "Soups", "Bakes", "Sides", "Puddings"];
        Parts {
            names: (0..recipes).map(|i| format!("Recipe {i:03}")).collect(),
            categories: (0..categories)
                .map(|i| Category(named.get(i).copied().unwrap_or("Other")))
                .collect(),
            masks: (0..recipes)
                .map(|i| match categories {
                    0 => 0,
                    n => (1 << (i % n)) | u32::from(i % 5 == 0),
                })
                .collect(),
        }
    }

    fn entries(&self) -> Vec<Entry<'_>> {
        self.names
            .iter()
            .zip(&self.masks)
            .map(|(name, &categories)| Entry {
                id: RecipeId([0; 16]),
                name,
                categories,
            })
            .collect()
    }
}

fn book<'a>(parts: &'a Parts, entries: &'a [Entry<'a>], more: u16) -> Cookbook<'a> {
    Cookbook {
        rev: 1,
        partial: false,
        categories: parts.categories.as_slice().into(),
        more_categories: 0,
        recipes: entries.into(),
        more,
    }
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

#[test]
fn home_lists_the_categories_with_their_counts_and_all_recipes_last() {
    let parts = Parts::new(7, 3);
    let entries = parts.entries();
    let mut book = book(&parts, &entries, 9);
    book.more_categories = 2;
    book.partial = true;
    let home = view(&book, None, Scope::Home, 0, ROOM).unwrap();
    assert_eq!(
        (home.title, home.partial, home.pages),
        ("What's cooking?", true, 1)
    );
    // Recipe 5 is in Bakes and in Mains.
    assert_eq!(
        texts(&home),
        ["Mains 4", "Soups 2", "Bakes 2", "+2 more", "All recipes 7"]
    );
}

#[test]
fn a_category_lists_its_own_recipes_and_all_recipes_ends_in_the_count_left_out() {
    let parts = Parts::new(7, 3);
    let entries = parts.entries();
    let book = book(&parts, &entries, 9);
    let mains = view(&book, None, Scope::Category(0), 0, ROOM).unwrap();
    assert_eq!(mains.title, "Mains");
    // No "+9 more": the recipes left out may be in any category.
    assert_eq!(
        texts(&mains),
        ["Recipe 000", "Recipe 003", "Recipe 005", "Recipe 006"]
    );
    let all = view(&book, None, Scope::All, 0, ROOM).unwrap();
    assert_eq!(all.title, "All recipes");
    assert_eq!(texts(&all).len(), 8);
    assert_eq!(texts(&all).last().unwrap(), "+9 more");
    assert!(view(&book, None, Scope::Category(3), 0, ROOM).is_none());
}

#[test]
fn with_no_categories_home_lists_the_recipes() {
    let parts = Parts::new(3, 0);
    let entries = parts.entries();
    let home = view(&book(&parts, &entries, 2), None, Scope::Home, 0, ROOM).unwrap();
    assert_eq!(
        texts(&home),
        ["Recipe 000", "Recipe 001", "Recipe 002", "+2 more"]
    );
}

#[test]
fn a_list_that_fits_has_one_page_and_a_longer_one_pages_above_its_pager() {
    // 15 recipes and the "+N more" row fill the room; one more recipe needs a pager.
    for (recipes, pages) in [
        (15, vec![16]),
        (16, vec![14, 3]),
        (RECIPES_MAX, vec![14; 37]),
    ] {
        let parts = Parts::new(recipes, 0);
        let entries = parts.entries();
        let book = book(&parts, &entries, 1);
        let seen: Vec<_> = (0..pages.len())
            .map(|page| view(&book, None, Scope::All, page, ROOM).unwrap())
            .collect();
        assert!(seen.iter().all(|v| v.pages == pages.len()), "{recipes}");
        let rows: Vec<_> = seen.iter().flat_map(texts).collect();
        assert_eq!(rows.len(), recipes + 1, "{recipes}");
        assert_eq!(rows[recipes - 1], format!("Recipe {:03}", recipes - 1));
        let lens: Vec<_> = seen.iter().map(|v| v.rows().count()).collect();
        assert_eq!(
            lens[..lens.len() - 1],
            pages[..pages.len() - 1],
            "{recipes}"
        );
    }
}

#[test]
fn a_page_past_the_end_is_the_last_and_a_room_with_no_rows_still_shows_one() {
    let parts = Parts::new(40, CATEGORIES_MAX);
    let entries = parts.entries();
    let book = book(&parts, &entries, 0);
    // 32 categories and "All recipes".
    let last = view(&book, None, Scope::Home, 9, ROOM).unwrap();
    assert_eq!((last.page, last.pages), (2, 3));
    assert_eq!(
        texts(&last),
        ["Other 1", "Other 1", "Other 1", "Other 1", "All recipes 40"]
    );
    let none = Room { rows: 0, paged: 0 };
    let tiny = view(&book, None, Scope::All, 0, none).unwrap();
    assert_eq!(
        (tiny.pages, texts(&tiny)),
        (40, vec!["Recipe 000".to_string()])
    );
}
