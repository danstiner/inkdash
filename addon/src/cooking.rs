//! The cookbook and a recipe as the wire carries them, shaped from what Mealie answered.
//!
//! What a cap leaves out is counted in a `more`, and a text that is cut ends in `…`.

use std::cmp::Reverse;

use protocol::cooking::{self as wire, RecipeId};
use protocol::{ETag, ToDevice, encode};

use crate::durations;
use crate::ha::mealie::{self, Listed};
use crate::text::{boundaries, cut, display, trim};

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
    let etag = crc32fast::hash(&frame(0));
    (etag, frame(etag))
}

/// The etag and frame of the recipe the device asked for as `id`.
pub fn recipe(id: RecipeId, recipe: &mealie::Recipe) -> (ETag, Vec<u8>) {
    let (ingredients, more_ingredients) = ingredients(&recipe.ingredients);
    let (steps, more_steps) = steps(&recipe.steps);
    let name = shown(&recipe.name, wire::TITLE_MAX);
    let meta = shown(&meta(recipe), wire::TITLE_MAX);
    let rows: Vec<wire::Ingredient> = ingredients
        .iter()
        .map(|(heading, quantity, text)| wire::Ingredient {
            heading: *heading,
            quantity,
            text,
        })
        .collect();
    let steps: Vec<wire::Step> = steps
        .iter()
        .map(|step| wire::Step {
            heading: step.heading,
            continues: step.continues,
            text: &step.text,
            durations: step.durations.as_slice().into(),
        })
        .collect();
    let frame = |etag| {
        encode(&ToDevice::Recipe(wire::Recipe {
            id,
            etag,
            name: &name,
            meta: &meta,
            ingredients: rows.as_slice().into(),
            steps: steps.as_slice().into(),
            more: saturate(more_ingredients + more_steps),
        }))
    };
    // Of the frame with no etag in it yet.
    let etag = crc32fast::hash(&frame(0));
    (etag, frame(etag))
}

/// The yield, else the servings, then the times Mealie has: `4 servings · Prep 20 min · Cook
/// 1 h · Total 1 h 20 min`. A total alone has no word before it.
fn meta(recipe: &mealie::Recipe) -> String {
    let yields = match (&recipe.yield_text, recipe.yield_quantity, recipe.servings) {
        (Some(text), Some(n), _) => Some(format!("{} {text}", number(n))),
        (Some(text), None, _) => Some(text.clone()),
        (None, _, Some(1.0)) => Some("1 serving".into()),
        (None, _, Some(n)) => Some(format!("{} servings", number(n))),
        (None, _, None) => None,
    };
    let time = |seconds: Option<u64>| {
        let minutes = seconds.unwrap_or(0) / 60;
        match (minutes / 60, minutes % 60) {
            (0, 0) => None,
            (0, m) => Some(format!("{m} min")),
            (h, 0) => Some(format!("{h} h")),
            (h, m) => Some(format!("{h} h {m} min")),
        }
    };
    let prep = time(recipe.prep_time_seconds).map(|t| format!("Prep {t}"));
    let cook = time(recipe.perform_time_seconds).map(|t| format!("Cook {t}"));
    let named = prep.is_some() || cook.is_some();
    let total = time(recipe.total_time_seconds);
    let total = total.map(|t| if named { format!("Total {t}") } else { t });
    let parts = yields.into_iter().chain(prep).chain(cook).chain(total);
    parts.collect::<Vec<_>>().join(" \u{b7} ")
}

/// The rows as `(heading, quantity, text)`, and how many ingredients the cap left out. A row
/// with nothing to show is dropped, and the cut never ends on a heading.
fn ingredients(all: &[mealie::Ingredient]) -> (Vec<(bool, String, String)>, usize) {
    let mut rows = Vec::new();
    for ingredient in all {
        if let Some(title) = &ingredient.title {
            let title = shown(title, wire::INGREDIENT_MAX);
            rows.push((true, String::new(), title));
        }
        let (quantity, text) = parts(ingredient);
        if !(quantity.is_empty() && text.is_empty()) {
            let quantity = shown(&quantity, wire::QUANTITY_MAX);
            rows.push((false, quantity, shown(&text, wire::INGREDIENT_MAX)));
        }
    }
    let cut = rows.iter().skip(wire::INGREDIENTS_MAX);
    let more = cut.filter(|(heading, ..)| !heading).count();
    rows.truncate(wire::INGREDIENTS_MAX);
    while rows.last().is_some_and(|(heading, ..)| *heading) {
        rows.pop();
    }
    (rows, more)
}

/// An ingredient's quantity and text. With a food (or a linked recipe, whose name stands for
/// it) they come from its parts. With none, Mealie's own line is the text: it holds the amount,
/// and leaves out a quantity of 1 that nobody wrote.
fn parts(ingredient: &mealie::Ingredient) -> (String, String) {
    let food = ingredient
        .food
        .as_ref()
        .or(ingredient.linked_recipe.as_ref());
    let Some(food) = food else {
        let line = ingredient.display.as_ref().or(ingredient.note.as_ref());
        return (
            String::new(),
            line.map(|line| shortened(line)).unwrap_or_default(),
        );
    };
    let quantity = match (ingredient.quantity, unit(ingredient)) {
        (Some(n), Some(unit)) => format!("{} {unit}", number(n)),
        (Some(n), None) => number(n),
        (None, Some(unit)) => unit.into(),
        (None, None) => String::new(),
    };
    let text = match &ingredient.note {
        Some(note) => format!("{food}, {note}"),
        None => food.clone(),
    };
    (quantity, text)
}

/// A parsed ingredient's unit: Mealie's abbreviation, else ours, else its name, plural over one.
fn unit(ingredient: &mealie::Ingredient) -> Option<&str> {
    let name = ingredient.unit.as_deref()?;
    let many = ingredient.quantity.is_some_and(|n| n > 1.0);
    let plural = ingredient.unit_plural.as_deref().filter(|_| many);
    let ours = Some(short(name)).filter(|short| *short != name);
    ingredient
        .unit_short
        .as_deref()
        .or(ours)
        .or(plural)
        .or(Some(name))
}

/// A unit word as a cook writes it on a card, `tsp` for `Teaspoons`; any other word as it came.
fn short(word: &str) -> &str {
    let lower = word.to_lowercase();
    match lower.strip_suffix('s').unwrap_or(&lower) {
        "teaspoon" => "tsp",
        "tablespoon" => "tbsp",
        "ounce" => "oz",
        "fluid ounce" => "fl oz",
        "pound" => "lb",
        "gram" => "g",
        "kilogram" => "kg",
        "milliliter" | "millilitre" => "ml",
        _ => word,
    }
}

/// A line Mealie has not parsed, with the unit after its leading amount short:
/// `2 tablespoons soy sauce` to `2 tbsp soy sauce`.
fn shortened(line: &str) -> String {
    let (amount, rest) = line.split_at(line.find(char::is_alphabetic).unwrap_or(line.len()));
    let (word, after) = rest.split_at(
        rest.find(|c: char| !c.is_alphabetic())
            .unwrap_or(rest.len()),
    );
    let unit = short(word);
    if unit == word || !amount.contains(char::is_numeric) {
        return line.into();
    }
    format!("{amount}{unit}{}", after.strip_prefix('.').unwrap_or(after))
}

struct Step {
    heading: bool,
    continues: bool,
    text: String,
    durations: Vec<u32>,
}

/// The steps with their headings, long ones split, and how many steps the cap left out. A step
/// that does not fit whole is left out whole, and the cut never ends on a heading.
fn steps(all: &[mealie::Step]) -> (Vec<Step>, usize) {
    // Each row with the step it came from.
    let mut rows: Vec<(usize, Step)> = Vec::new();
    for (source, step) in all.iter().enumerate() {
        if let Some(title) = &step.title {
            let heading = Step {
                heading: true,
                continues: false,
                text: shown(title, wire::STEP_MAX),
                durations: Vec::new(),
            };
            rows.push((source, heading));
        }
        let body = display(trim(&step.text));
        // The step's own timer, then those its text names: read before the split, which may cut
        // through a time, and put under the last part, where the step ends.
        let own = step.duration_seconds.and_then(|s| u32::try_from(s).ok());
        let timed = wire::DURATION_MIN_S..=wire::DURATION_MAX_S;
        let mut durations: Vec<u32> = Vec::new();
        for secs in own.into_iter().chain(durations::find(&body)) {
            let new = timed.contains(&secs) && !durations.contains(&secs);
            if new && durations.len() < wire::DURATIONS_MAX {
                durations.push(secs);
            }
        }
        let parts = split(&body, wire::STEP_MAX);
        let last = parts.len().saturating_sub(1);
        for (n, part) in parts.into_iter().enumerate() {
            let part = Step {
                heading: false,
                continues: n > 0,
                text: part.to_string(),
                durations: if n == last {
                    std::mem::take(&mut durations)
                } else {
                    Vec::new()
                },
            };
            rows.push((source, part));
        }
    }
    let mut kept = rows.len().min(wire::STEPS_MAX);
    if let Some((cut, _)) = rows.get(kept) {
        while kept > 0 && rows[kept - 1].0 == *cut {
            kept -= 1;
        }
    }
    while kept > 0 && rows[kept - 1].1.heading {
        kept -= 1;
    }
    let left_out = rows[kept..].iter().filter(|(_, row)| !row.heading);
    let mut left_out: Vec<usize> = left_out.map(|(source, _)| *source).collect();
    left_out.dedup();
    rows.truncate(kept);
    let rows = rows.into_iter().map(|(_, row)| row).collect();
    (rows, left_out.len())
}

/// `text` in parts of at most `max` bytes, each cut after the last sentence that fits, else at
/// the last space, else between grapheme clusters.
fn split(text: &str, max: usize) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut rest = text;
    while rest.len() > max {
        let fits = boundaries(rest).into_iter().take_while(|&at| at <= max);
        // A single cluster longer than a part is cut between characters.
        let limit = fits.last().filter(|&at| at > 0).unwrap_or_else(|| {
            let whole = (1..=max).rev().find(|&at| rest.is_char_boundary(at));
            whole.unwrap_or(max)
        });
        let head = &rest[..limit];
        let mut ends = head.match_indices(['.', '!', '?']).map(|(at, _)| at + 1);
        let sentence = ends.rfind(|&at| rest[at..].starts_with(' '));
        let cut = sentence.or_else(|| head.rfind(' ')).filter(|&at| at > 0);
        let (part, tail) = rest.split_at(cut.unwrap_or(limit));
        parts.push(part.trim_end());
        rest = tail.trim_start();
    }
    if !rest.is_empty() {
        parts.push(rest);
    }
    parts
}

/// A quantity as a cook writes it: `2 ½`, `1 1/3`, `1.25`. Only the quarters and the half have
/// a glyph in the device's fonts, set a narrow no-break space (U+202F) off a whole number;
/// thirds and eighths are written out. A third is matched to a thousandth, as Mealie stores it.
fn number(n: f64) -> String {
    const FRACTIONS: [(f64, &str); 9] = [
        (1.0 / 8.0, " 1/8"),
        (1.0 / 4.0, "\u{202f}\u{bc}"),
        (1.0 / 3.0, " 1/3"),
        (3.0 / 8.0, " 3/8"),
        (1.0 / 2.0, "\u{202f}\u{bd}"),
        (5.0 / 8.0, " 5/8"),
        (2.0 / 3.0, " 2/3"),
        (3.0 / 4.0, "\u{202f}\u{be}"),
        (7.0 / 8.0, " 7/8"),
    ];
    let (whole, part) = (n.floor(), n - n.floor());
    if part < 1e-9 {
        return format!("{whole}");
    }
    if let Some((_, written)) = FRACTIONS.iter().find(|(f, _)| (part - f).abs() < 1e-3) {
        let whole = if whole > 0.0 {
            format!("{whole}")
        } else {
            String::new()
        };
        return format!("{whole}{written}").trim_start().to_string();
    }
    // The shortest text that reads back, unless that is float noise.
    let exact = format!("{n}");
    if exact.len() <= 5 {
        return exact;
    }
    let rounded = format!("{n:.2}");
    rounded.trim_end_matches('0').trim_end_matches('.').into()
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

/// A recipe id in the hyphenated form Mealie uses.
pub fn hyphenated(id: RecipeId) -> String {
    let hex = format!("{:032x}", u128::from_be_bytes(id.0));
    let groups = [
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..],
    ];
    groups.join("-")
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

#[cfg(test)]
mod tests {
    use protocol::{Read, decode};

    use super::*;

    #[test]
    fn a_quantity_is_written_as_a_cook_would() {
        let cases = [
            (2.0, "2"),
            (0.5, "\u{bd}"),
            (2.5, "2\u{202f}\u{bd}"),
            (1.25, "1\u{202f}\u{bc}"),
            (0.333, "1/3"),
            (1.3333333, "1 1/3"),
            (0.125, "1/8"),
            (0.2, "0.2"),
            (2.675, "2.675"),
            (0.1 + 0.2, "0.3"),
        ];
        for (n, written) in cases {
            assert_eq!(number(n), written, "{n}");
        }
    }

    #[test]
    fn a_unit_is_written_short_parsed_or_not() {
        let parsed = |quantity: f64, unit: &str, short: Option<&str>, plural: Option<&str>| {
            let ingredient = mealie::Ingredient {
                quantity: Some(quantity),
                unit: Some(unit.into()),
                unit_short: short.map(Into::into),
                unit_plural: plural.map(Into::into),
                food: Some("oil".into()),
                ..Default::default()
            };
            parts(&ingredient).0
        };
        assert_eq!(parsed(2.0, "teaspoon", None, Some("teaspoons")), "2 tsp");
        assert_eq!(parsed(1.0, "Tablespoon", None, None), "1 tbsp");
        // Mealie's own short form comes before ours, and a unit with neither is counted.
        assert_eq!(parsed(2.0, "ounce", Some("oz."), None), "2 oz.");
        assert_eq!(parsed(2.0, "cup", None, Some("cups")), "2 cups");
        assert_eq!(parsed(1.0, "cup", None, Some("cups")), "1 cup");

        let line = |text: &str| {
            let ingredient = mealie::Ingredient {
                display: Some(text.into()),
                ..Default::default()
            };
            parts(&ingredient).1
        };
        assert_eq!(line("2 tablespoons soy sauce"), "2 tbsp soy sauce");
        assert_eq!(line("1\u{bd} Teaspoons. salt"), "1\u{bd} tsp salt");
        assert_eq!(line("16 ounces of mozzarella"), "16 oz of mozzarella");
        // Only the unit after a leading amount.
        assert_eq!(line("1 large onion"), "1 large onion");
        assert_eq!(line("a tablespoon of oil"), "a tablespoon of oil");
        assert_eq!(line("2 eggs, about 4 ounces"), "2 eggs, about 4 ounces");
    }

    #[test]
    fn a_long_text_is_split_after_a_sentence_else_at_a_space_else_between_clusters() {
        assert_eq!(split("One. Two. Three.", 12), ["One. Two.", "Three."]);
        assert_eq!(split("one two three", 9), ["one two", "three"]);
        assert_eq!(split("abcdefgh", 3), ["abc", "def", "gh"]);
        // A flag is two characters and stays whole.
        let flags = "\u{1f1e9}\u{1f1ea}".repeat(3);
        assert_eq!(
            split(&flags, 12),
            [&flags[..8], &flags[8..16], &flags[16..]]
        );
    }

    #[test]
    fn steps_over_the_cap_are_left_out_whole_and_counted_once_each() {
        let step = |title: Option<&str>, text: String| mealie::Step {
            title: title.map(Into::into),
            text,
            duration_seconds: None,
        };
        let mut all: Vec<mealie::Step> = (0..wire::STEPS_MAX - 4)
            .map(|n| step(None, format!("Step {n}.")))
            .collect();
        // Three parts, of which one would fit: none is kept, nor the heading before it.
        let long = "A sentence of words. ".repeat(40);
        assert_eq!(split(long.trim(), wire::STEP_MAX).len(), 3);
        all.push(step(Some("Sauce"), "Simmer.".into()));
        all.push(step(Some("To finish"), long));
        all.push(step(None, "Serve.".into()));
        let (rows, more) = steps(&all);
        assert_eq!(rows.len(), wire::STEPS_MAX - 2);
        assert_eq!(rows.last().unwrap().text, "Simmer.");
        assert_eq!(more, 2);
    }

    #[test]
    fn ingredients_over_the_cap_are_counted_and_no_heading_is_left_last() {
        let row = |title: Option<&str>| mealie::Ingredient {
            title: title.map(Into::into),
            note: Some("salt".into()),
            ..Default::default()
        };
        let mut all = vec![row(None); wire::INGREDIENTS_MAX - 1];
        all.extend([row(Some("Topping")), row(None)]);
        let (rows, more) = ingredients(&all);
        assert_eq!(rows.len(), wire::INGREDIENTS_MAX - 1);
        assert!(rows.iter().all(|(heading, ..)| !heading));
        assert_eq!(more, 2);
    }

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
