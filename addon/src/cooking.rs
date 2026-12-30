//! The cookbook and a recipe as the wire carries them, shaped from what Mealie answered.
//!
//! What a cap leaves out is counted in a `more`, and a text that is cut ends in `…`.

use std::cmp::Reverse;
use std::time::Duration;

use protocol::cooking::{self as wire, RecipeId};
use protocol::{ETag, PICTURE_PIXELS_MAX, Picture, PictureId, ToDevice, encode};

use crate::durations;
use crate::ha::mealie::{self, Listed};
use crate::https;
use crate::picture::{self, Fit};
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

/// The etag and frame of the recipe the device asked for as `id`, with its `photo`.
pub fn recipe(id: RecipeId, recipe: &mealie::Recipe, photo: Option<PictureId>) -> (ETag, Vec<u8>) {
    let (ingredients, more_ingredients) = ingredients(&recipe.ingredients);
    let (steps, more_steps) = steps(&recipe.steps);
    let name = shown(&recipe.name, wire::TITLE_MAX);
    let (yields, yield_text) = yields(recipe);
    let times = shown(&times(recipe), wire::TITLE_MAX);
    let rows: Vec<wire::Ingredient> = ingredients
        .iter()
        .map(|row| wire::Ingredient {
            heading: row.heading,
            amount: row.amount,
            unit: &row.unit,
            unit_plural: &row.unit_plural,
            text: &row.text,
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
            yields,
            yield_text: &yield_text,
            times: &times,
            ingredients: rows.as_slice().into(),
            steps: steps.as_slice().into(),
            more: saturate(more_ingredients + more_steps),
            photo,
        }))
    };
    // Of the frame with no etag in it yet.
    let etag = crc32fast::hash(&frame(0));
    (etag, frame(etag))
}

/// The room a recipe's photo has on its page: the right column's width, and the most rows a
/// picture's message holds at that width.
const PHOTO_ROOM: (u16, u16) = (552, 712);
const _: () = assert!(PHOTO_ROOM.0 as usize / 2 * PHOTO_ROOM.1 as usize <= PICTURE_PIXELS_MAX);
/// The most bytes of a photo as Mealie sends it, and how long that may take: half of what a
/// request has, so that the photo is made ready in time.
const PHOTO_MAX: u64 = 16 * 1024 * 1024;
const PHOTO_WITHIN: Duration = Duration::from_secs(4);

/// Names the photo of the recipe `id` whose image Mealie marks `image`. Another image, or
/// another room, is another picture.
pub fn photo_id(id: RecipeId, image: &str) -> PictureId {
    let mut hash = crc32fast::Hasher::new();
    hash.update(&id.0);
    hash.update(image.as_bytes());
    hash.update(&PHOTO_ROOM.0.to_le_bytes());
    hash.update(&PHOTO_ROOM.1.to_le_bytes());
    PictureId(hash.finalize())
}

/// The message of the photo `id`, of the recipe Mealie at `url` knows as `recipe`: Mealie's
/// smaller copy of the image, which needs no login. Blocks.
pub fn photo(url: &str, recipe: &str, id: PictureId) -> Result<Vec<u8>, String> {
    let fetched = https::fetch_local(&https::Request {
        url: &format!("{url}/api/media/recipes/{recipe}/images/min-original.webp"),
        bearer: None,
        json: None,
        limit: PHOTO_MAX,
        timeout: PHOTO_WITHIN,
    });
    let bytes = fetched.map_err(|e| e.to_string())?;
    let photo = picture::prepare(&bytes, PHOTO_ROOM, Fit::Width)?;
    log::debug!(
        "cooking: a photo of {} bytes is {} x {}, {} bytes",
        bytes.len(),
        photo.width,
        photo.height,
        photo.pixels.len()
    );
    Ok(encode(&ToDevice::Picture(Picture {
        id,
        width: photo.width,
        height: photo.height,
        pixels: photo.pixels.as_slice().into(),
    })))
}

/// How many the recipe makes, and of what: its yield, else its servings, which have no text.
fn yields(recipe: &mealie::Recipe) -> (f32, String) {
    let (count, text) = match &recipe.yield_text {
        Some(text) => (recipe.yield_quantity, shown(text, wire::YIELD_MAX)),
        None => (recipe.servings, String::new()),
    };
    (count.unwrap_or(0.0) as f32, text)
}

/// The times Mealie has: `Prep 20 min · Cook 1 h · Total 1 h 20 min`. A total alone has no
/// word before it.
fn times(recipe: &mealie::Recipe) -> String {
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
    let parts = prep.into_iter().chain(cook).chain(total);
    parts.collect::<Vec<_>>().join(" \u{b7} ")
}

#[derive(Default)]
struct Row {
    heading: bool,
    amount: f32,
    unit: String,
    unit_plural: String,
    text: String,
}

/// The rows, and how many ingredients the cap left out. A row with nothing to show is dropped,
/// and the cut never ends on a heading.
fn ingredients(all: &[mealie::Ingredient]) -> (Vec<Row>, usize) {
    let mut rows = Vec::new();
    for ingredient in all {
        if let Some(title) = &ingredient.title {
            rows.push(Row {
                heading: true,
                text: shown(title, wire::INGREDIENT_MAX),
                ..Row::default()
            });
        }
        let row = row(ingredient);
        if row.amount > 0.0 || !(row.unit.is_empty() && row.text.is_empty()) {
            rows.push(row);
        }
    }
    let cut = rows.iter().skip(wire::INGREDIENTS_MAX);
    let more = cut.filter(|row| !row.heading).count();
    rows.truncate(wire::INGREDIENTS_MAX);
    while rows.last().is_some_and(|row| row.heading) {
        rows.pop();
    }
    (rows, more)
}

/// An ingredient's row. With a food (or a linked recipe, whose name stands for it) the amount,
/// the unit and the text come from its parts, and the device writes the amount. With none,
/// Mealie's own line is the text: it holds the amount, and leaves out a quantity of 1 that
/// nobody wrote.
fn row(ingredient: &mealie::Ingredient) -> Row {
    let food = ingredient
        .food
        .as_ref()
        .or(ingredient.linked_recipe.as_ref());
    let Some(food) = food else {
        let line = ingredient.display.as_ref().or(ingredient.note.as_ref());
        let line = line.map(|line| shortened(line)).unwrap_or_default();
        return Row {
            text: shown(&line, wire::INGREDIENT_MAX),
            ..Row::default()
        };
    };
    let (unit, unit_plural) = units(ingredient);
    let text = match &ingredient.note {
        Some(note) => format!("{food}, {note}"),
        None => food.clone(),
    };
    Row {
        heading: false,
        amount: ingredient.quantity.unwrap_or(0.0) as f32,
        unit: shown(unit, wire::UNIT_MAX),
        unit_plural: shown(unit_plural, wire::UNIT_MAX),
        text: shown(&text, wire::INGREDIENT_MAX),
    }
}

/// A parsed ingredient's unit, after one and after more: Mealie's abbreviation, else ours,
/// which serve both, else its name and its plural. The plural is empty when it is the same.
fn units(ingredient: &mealie::Ingredient) -> (&str, &str) {
    let Some(name) = ingredient.unit.as_deref() else {
        return ("", "");
    };
    let ours = Some(short(name)).filter(|short| *short != name);
    match ingredient.unit_short.as_deref().or(ours) {
        Some(short) => (short, ""),
        None => (name, ingredient.unit_plural.as_deref().unwrap_or("")),
    }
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
    fn a_unit_is_written_short_parsed_or_not() {
        let parsed = |unit: &str, short: Option<&str>, plural: Option<&str>| {
            let ingredient = mealie::Ingredient {
                quantity: Some(2.0),
                unit: Some(unit.into()),
                unit_short: short.map(Into::into),
                unit_plural: plural.map(Into::into),
                food: Some("oil".into()),
                ..Default::default()
            };
            let row = row(&ingredient);
            (row.amount, row.unit, row.unit_plural)
        };
        let both = |unit: &str| (2.0, unit.to_string(), String::new());
        assert_eq!(parsed("teaspoon", None, Some("teaspoons")), both("tsp"));
        assert_eq!(parsed("Tablespoon", None, None), both("tbsp"));
        // Mealie's own short form comes before ours, and a unit with neither has its plural.
        assert_eq!(parsed("ounce", Some("oz."), None), both("oz."));
        let cups = (2.0, "cup".to_string(), "cups".to_string());
        assert_eq!(parsed("cup", None, Some("cups")), cups);

        let line = |text: &str| {
            let ingredient = mealie::Ingredient {
                display: Some(text.into()),
                ..Default::default()
            };
            row(&ingredient).text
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
        assert!(rows.iter().all(|row| !row.heading));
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
