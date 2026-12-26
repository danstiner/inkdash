//! The cookbook page's view: its list and its pages.

use protocol::cooking::{Cookbook, Entry, RecipeId};
use ui::cookbook_page::{Room, Row, view};

const ROOM: Room = Room {
    rows: 16,
    paged: 14,
};

/// How many pages a cookbook of `names` has, with `more` recipes left out, and the rows on
/// `page`.
fn shown(names: &[String], more: u16, page: usize) -> (usize, Vec<String>) {
    let entries: Vec<_> = names
        .iter()
        .map(|name| Entry {
            id: RecipeId([0; 16]),
            name,
            categories: 0,
        })
        .collect();
    let book = Cookbook {
        etag: 1,
        categories: [][..].into(),
        more_categories: 0,
        recipes: entries.as_slice().into(),
        more,
    };
    let view = view(&book, None, page, ROOM);
    assert_eq!(view.title, "What's cooking?");
    let rows = view.rows().map(|row| match row {
        Row::Recipe(e) => e.name.to_string(),
        Row::More(more) => more.to_string(),
    });
    (view.pages, rows.collect())
}

#[test]
fn the_recipes_are_listed_in_the_cookbooks_order_then_the_count_left_out() {
    // Not A to Z: the order is the cookbook's.
    let names = ["Soup", "Bread", "Curry"].map(String::from);
    let (_, rows) = shown(&names, 9, 0);
    assert_eq!(rows, ["Soup", "Bread", "Curry", "+9 more"]);
    assert_eq!(shown(&names, 0, 0).1, ["Soup", "Bread", "Curry"]);
}

#[test]
fn a_list_that_fits_has_one_page_and_a_longer_one_pages_above_its_pager() {
    let names: Vec<_> = (0..16).map(|i| format!("Recipe {i:02}")).collect();
    // 15 recipes and the "+1 more" row fill the room.
    let (pages, rows) = shown(&names[..15], 1, 0);
    assert_eq!((pages, rows.len()), (1, 16));
    // One more recipe needs a pager, which takes two rows.
    let (pages, rows) = shown(&names, 1, 0);
    assert_eq!((pages, rows.len()), (2, 14));
    // A page past the last is held to the last.
    assert_eq!(shown(&names, 1, 9).1, ["Recipe 14", "Recipe 15", "+1 more"]);
}
