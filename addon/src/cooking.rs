//! The cookbook as the wire carries it, shaped from what Mealie answered.

use std::cmp::Reverse;

use protocol::cooking::{self as wire, RecipeId};
use protocol::{ETag, ToDevice, encode};

use crate::ha::mealie::Listed;
use crate::text::{cut, display, trim};

/// The cookbook's etag and frame. The recipes most recently made come first, then those never
/// made, A to Z. `more` is how many recipes Mealie has that `listed` leaves out.
pub fn cookbook(listed: &[Listed], more: usize) -> (ETag, Vec<u8>) {
    let mut recipes: Vec<(RecipeId, &Listed)> = listed
        .iter()
        .filter_map(|recipe| Some((uuid(&recipe.id)?, recipe)))
        .collect();
    let mut left_out = more + listed.len() - recipes.len();
    // The id settles two recipes of one name, so the same list gives the same etag.
    recipes.sort_by_cached_key(|(id, recipe)| {
        let made = Reverse(recipe.last_made.clone());
        (made, recipe.name.to_lowercase(), id.0)
    });
    left_out += recipes.len().saturating_sub(wire::RECIPES_MAX);
    recipes.truncate(wire::RECIPES_MAX);

    let mut categories: Vec<String> = recipes.iter().flat_map(|(_, r)| filed(r)).collect();
    categories.sort_by_cached_key(|name| (name.to_lowercase(), name.clone()));
    categories.dedup();
    let more_categories = categories.len().saturating_sub(wire::CATEGORIES_MAX);
    categories.truncate(wire::CATEGORIES_MAX);

    let names: Vec<String> = recipes
        .iter()
        .map(|(_, recipe)| shown(&recipe.name, wire::NAME_MAX))
        .collect();
    let entries: Vec<wire::Entry> = recipes
        .iter()
        .zip(&names)
        .map(|((id, recipe), name)| wire::Entry {
            id: *id,
            name,
            categories: filed(recipe)
                .filter_map(|name| categories.iter().position(|c| *c == name))
                .fold(0, |bits, i| bits | 1 << i),
        })
        .collect();
    let categories: Vec<wire::Category> = categories.iter().map(|c| wire::Category(c)).collect();
    let frame = |etag| {
        encode(&ToDevice::Cookbook(wire::Cookbook {
            etag,
            categories: categories.as_slice().into(),
            more_categories: saturate(more_categories),
            recipes: entries.as_slice().into(),
            more: saturate(left_out),
        }))
    };
    // Of the frame with no etag in it yet.
    let etag = fnv1a(&frame(0));
    (etag, frame(etag))
}

/// A recipe's category names, as sent.
fn filed(recipe: &Listed) -> impl Iterator<Item = String> + '_ {
    let names = recipe.categories.iter();
    names.map(|name| shown(name, wire::CATEGORY_MAX))
}

/// `text` as the device draws it, in at most `max` bytes.
fn shown(text: &str, max: usize) -> String {
    cut(&display(trim(text)), max)
}

/// The 16 bytes of a UUID in the hyphenated form Mealie uses.
fn uuid(text: &str) -> Option<RecipeId> {
    let hex: String = text.split('-').collect();
    if text.len() != 36 || hex.len() != 32 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let id = u128::from_str_radix(&hex, 16).ok()?;
    Some(RecipeId(id.to_be_bytes()))
}

fn saturate(n: usize) -> u16 {
    u16::try_from(n).unwrap_or(u16::MAX)
}

/// 32-bit FNV-1a: the same bytes give the same etag in every build.
fn fnv1a(bytes: &[u8]) -> ETag {
    bytes.iter().fold(0x811c_9dc5, |hash, b| {
        (hash ^ ETag::from(*b)).wrapping_mul(0x0100_0193)
    })
}

#[cfg(test)]
mod tests {
    use protocol::{Read, decode};

    use super::*;

    #[test]
    fn recipes_and_categories_over_the_caps_are_counted_and_long_names_cut() {
        let listed: Vec<Listed> = (0..wire::RECIPES_MAX + 3)
            .map(|n| Listed {
                id: format!("00000000-0000-4000-8000-{n:012x}"),
                name: format!("{n:04} {}", "long ".repeat(20)),
                categories: vec![format!("Category {:02}", n % (wire::CATEGORIES_MAX + 2))],
                last_made: None,
            })
            .collect();
        let (etag, frame) = cookbook(&listed, 5);
        let Ok(Read::Message(ToDevice::Cookbook(book))) = decode::<ToDevice>(&frame) else {
            panic!("not a cookbook");
        };
        assert_eq!(book.etag, etag);
        assert_eq!(book.recipes.iter().count(), wire::RECIPES_MAX);
        assert_eq!(book.more, 8);
        assert_eq!(book.categories.iter().count(), wire::CATEGORIES_MAX);
        assert_eq!(book.more_categories, 2);
        let first = book.recipes.iter().next().unwrap();
        assert!(first.name.starts_with("0000 long") && first.name.ends_with('\u{2026}'));
        // A recipe in a category past the cap is in none.
        let last = book.recipes.iter().nth(wire::CATEGORIES_MAX + 1).unwrap();
        assert_eq!(last.categories, 0);
        // Another list is another etag.
        assert_ne!(cookbook(&listed[1..], 5).0, etag);
    }
}
