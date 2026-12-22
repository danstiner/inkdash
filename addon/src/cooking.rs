//! The cookbook and a recipe, shaped from what Mealie answered, ready to encode.
//!
//! Pure shaping, with no sending. Everything the wire's bounds cut is counted in a `more`, and
//! every text that is clipped ends in `…`. What cannot be shown at all is refused.

use jiff::civil::Date as CivilDate;
use protocol::cooking::{self as wire, RecipeId};
use protocol::{Date, EncodeError, ToDevice};
use unicode_segmentation::UnicodeSegmentation;

use crate::durations;
use crate::ha::mealie::{self, Meal, Planned, RecipeSummary, Recipes};
use crate::text;

/// Room for the largest message either holds, which is under 40 KB.
const BUFFER: usize = 64 * 1024;

/// A recipe the add-on cannot send.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Its id is no UUID, so the wire cannot name it.
    NotUuid,
    /// The message does not encode within the wire's bounds. This is a bug in the shaping.
    Wire(EncodeError),
}

/// The recipes to browse and the plan: what [`wire::Cookbook`] carries, owned.
#[derive(Clone, Debug, PartialEq)]
pub struct Cookbook {
    date: Date,
    rev: u32,
    partial: bool,
    planned: [Vec<(RecipeId, String)>; wire::PLANNED_DAYS],
    planned_more: [u16; wire::PLANNED_DAYS],
    categories: Vec<String>,
    more_categories: u16,
    recipes: Vec<(RecipeId, String, u32)>,
    more: u16,
}

impl Cookbook {
    /// The cookbook for the house's `today`: `plan` is read for that day and the next.
    pub fn shape(
        today: CivilDate,
        plan: &[Planned],
        recipes: &Recipes,
    ) -> Result<Cookbook, EncodeError> {
        let (planned, planned_more) = days(today, plan);
        let (categories, more_categories, entries, more) = browse(&recipes.items);
        let mut cookbook = Cookbook {
            date: epoch_day(today),
            rev: 0,
            // Exactly the number asked for may be a cut list, whatever the read says.
            partial: recipes.partial || recipes.items.len() >= mealie::RECIPE_LIMIT,
            planned,
            planned_more,
            categories,
            more_categories,
            recipes: entries,
            more,
        };
        cookbook.rev = fnv1a(&cookbook.encode()?);
        Ok(cookbook)
    }

    pub fn rev(&self) -> u32 {
        self.rev
    }

    pub fn partial(&self) -> bool {
        self.partial
    }

    /// The `ToDevice::Cookbook` frame.
    pub fn message(&self) -> Result<Vec<u8>, EncodeError> {
        self.encode()
    }

    fn encode(&self) -> Result<Vec<u8>, EncodeError> {
        let meals = |day: usize| -> Vec<wire::Planned> {
            self.planned[day]
                .iter()
                .map(|(id, name)| wire::Planned { id: *id, name })
                .collect()
        };
        let days: Vec<Vec<wire::Planned>> = (0..wire::PLANNED_DAYS).map(meals).collect();
        let days: Vec<wire::Day> = days
            .iter()
            .zip(self.planned_more)
            .map(|(meals, more)| wire::Day {
                meals: meals.as_slice().into(),
                more,
            })
            .collect();
        let categories: Vec<wire::Category> =
            self.categories.iter().map(|c| wire::Category(c)).collect();
        let entries: Vec<wire::Entry> = self
            .recipes
            .iter()
            .map(|(id, name, categories)| wire::Entry {
                id: *id,
                name,
                categories: *categories,
            })
            .collect();
        let message = ToDevice::Cookbook(wire::Cookbook {
            date: self.date,
            rev: self.rev,
            partial: self.partial,
            planned: days.as_slice().into(),
            categories: categories.as_slice().into(),
            more_categories: self.more_categories,
            recipes: entries.as_slice().into(),
            more: self.more,
        });
        encode(&message)
    }
}

/// One recipe to cook from, owned.
#[derive(Clone, Debug, PartialEq)]
pub struct Recipe {
    id: RecipeId,
    rev: u32,
    name: String,
    meta: String,
    ingredients: Vec<(bool, String, String)>,
    steps: Vec<Step>,
    more: u16,
}

#[derive(Clone, Debug, PartialEq)]
struct Step {
    heading: bool,
    continues: bool,
    text: String,
    durations: Vec<u32>,
}

impl Recipe {
    pub fn shape(recipe: &mealie::Recipe) -> Result<Recipe, Refused> {
        let id = uuid(&recipe.id).ok_or(Refused::NotUuid)?;
        let (ingredients, more_ingredients) = ingredients(&recipe.ingredients);
        let (steps, more_steps) = steps(&recipe.steps);
        let mut shaped = Recipe {
            id,
            rev: 0,
            name: clip(&text::display(&recipe.name), wire::TITLE_MAX),
            meta: clip(&meta(recipe), wire::TITLE_MAX),
            ingredients,
            steps,
            more: more_ingredients.saturating_add(more_steps),
        };
        shaped.rev = fnv1a(&shaped.encode().map_err(Refused::Wire)?);
        Ok(shaped)
    }

    pub fn id(&self) -> RecipeId {
        self.id
    }

    pub fn rev(&self) -> u32 {
        self.rev
    }

    /// The `ToDevice::Recipe` frame.
    pub fn message(&self) -> Result<Vec<u8>, EncodeError> {
        self.encode()
    }

    fn encode(&self) -> Result<Vec<u8>, EncodeError> {
        let ingredients: Vec<wire::Ingredient> = self
            .ingredients
            .iter()
            .map(|(heading, quantity, text)| wire::Ingredient {
                heading: *heading,
                quantity,
                text,
            })
            .collect();
        let steps = self
            .steps
            .iter()
            .map(|s| {
                Some(wire::Step {
                    heading: s.heading,
                    continues: s.continues,
                    text: &s.text,
                    durations: wire::Durations::new(&s.durations)?,
                })
            })
            .collect::<Option<Vec<_>>>()
            .ok_or(EncodeError::Invalid)?;
        let message = ToDevice::Recipe(wire::Recipe {
            id: self.id,
            rev: self.rev,
            name: &self.name,
            meta: &self.meta,
            photo: None,
            ingredients: ingredients.as_slice().into(),
            steps: steps.as_slice().into(),
            more: self.more,
        });
        encode(&message)
    }
}

fn encode(message: &ToDevice) -> Result<Vec<u8>, EncodeError> {
    let mut buf = vec![0; BUFFER];
    let len = protocol::encode_into(message, &mut buf)?;
    buf.truncate(len);
    Ok(buf)
}

/// The plan for `today` and the day after: each day's meals, breakfast to dinner then the rest,
/// and how many were left out. A plan entry that is no recipe, or whose id is no UUID, has no
/// place on the wire and is counted.
#[allow(clippy::type_complexity)]
fn days(
    today: CivilDate,
    plan: &[Planned],
) -> (
    [Vec<(RecipeId, String)>; wire::PLANNED_DAYS],
    [u16; wire::PLANNED_DAYS],
) {
    let mut meals: [Vec<(RecipeId, String)>; wire::PLANNED_DAYS] = Default::default();
    let mut more = [0u16; wire::PLANNED_DAYS];
    for (day, (meals, more)) in meals.iter_mut().zip(&mut more).enumerate() {
        let date = today.saturating_add(jiff::Span::new().days(day as i64));
        let mut entries: Vec<&Planned> = plan.iter().filter(|p| p.date == date).collect();
        // Stable: the rest keep the order Mealie gave.
        entries.sort_by_key(|p| match p.meal {
            Meal::Breakfast => 0,
            Meal::Lunch => 1,
            Meal::Dinner => 2,
            Meal::Other(_) => 3,
        });
        for entry in entries {
            let shown = entry
                .recipe
                .as_ref()
                .and_then(|r| Some((uuid(&r.id)?, clip(&text::display(&r.name), wire::NAME_MAX))));
            match shown {
                Some(meal) if meals.len() < wire::PLANNED_MAX => meals.push(meal),
                _ => *more = more.saturating_add(1),
            }
        }
    }
    (meals, more)
}

/// The categories, the recipes A to Z and how many were left out (by the cap, or for an id that
/// is no UUID).
#[allow(clippy::type_complexity)]
fn browse(items: &[RecipeSummary]) -> (Vec<String>, u16, Vec<(RecipeId, String, u32)>, u16) {
    let mut listed: Vec<(RecipeId, String, Vec<String>)> = items
        .iter()
        .filter_map(|r| {
            // Categories, else tags.
            let filed = if r.categories.is_empty() {
                &r.tags
            } else {
                &r.categories
            };
            let filed = filed
                .iter()
                .map(|c| clip(&text::display(c), wire::CATEGORY_MAX))
                .collect();
            Some((uuid(&r.id)?, text::display(&r.name), filed))
        })
        .collect();
    let mut left_out = items.len() - listed.len();
    listed.sort_by_cached_key(|(id, name, _)| (name.to_lowercase(), name.clone(), id.0));
    left_out += listed.len().saturating_sub(wire::RECIPES_MAX);
    listed.truncate(wire::RECIPES_MAX);

    let mut categories: Vec<String> = listed
        .iter()
        .flat_map(|(_, _, filed)| filed.iter().cloned())
        .collect();
    categories.sort_by_cached_key(|c| (c.to_lowercase(), c.clone()));
    categories.dedup();
    let more_categories = categories.len().saturating_sub(wire::CATEGORIES_MAX);
    categories.truncate(wire::CATEGORIES_MAX);

    let entries = listed
        .into_iter()
        .map(|(id, name, filed)| {
            let bits = categories
                .iter()
                .enumerate()
                .filter(|(_, c)| filed.contains(c))
                .fold(0, |bits, (i, _)| bits | 1 << i);
            (id, clip(&name, wire::NAME_MAX), bits)
        })
        .collect();
    (
        categories,
        saturate(more_categories),
        entries,
        saturate(left_out),
    )
}

/// Servings or yield, then the total time, as `4 servings · 1 h 20 min`.
fn meta(recipe: &mealie::Recipe) -> String {
    // A number is `servings` only when it is the recipe's servings.
    let yields = match (&recipe.yield_text, recipe.yield_quantity, recipe.servings) {
        (Some(text), Some(n), _) => Some(format!("{} {text}", number(n))),
        (Some(text), None, _) => Some(text.clone()),
        (None, Some(n), _) => Some(number(n)),
        (None, None, Some(n)) => Some(format!("{} servings", number(n))),
        _ => None,
    };
    let time = recipe.total_time_seconds.filter(|s| *s >= 60).map(|s| {
        let (h, m) = (s / 3600, s % 3600 / 60);
        match (h, m) {
            (0, m) => format!("{m} min"),
            (h, 0) => format!("{h} h"),
            (h, m) => format!("{h} h {m} min"),
        }
    });
    let parts: Vec<String> = yields.into_iter().chain(time).collect();
    text::display(&parts.join(" \u{b7} "))
}

/// The rows, headings included, with the cap's cut ending on an ingredient, and how many
/// ingredients (not headings) it left out. A row with no text is dropped: it shows nothing.
fn ingredients(all: &[mealie::Ingredient]) -> (Vec<(bool, String, String)>, u16) {
    let mut rows = Vec::new();
    for i in all {
        if let Some(title) = &i.title {
            rows.push((
                true,
                String::new(),
                clip(&text::display(title), wire::INGREDIENT_MAX),
            ));
        }
        let (quantity, text) = ingredient(i);
        if quantity.is_empty() && text.is_empty() {
            continue;
        }
        rows.push((
            false,
            clip(&text::display(&quantity), wire::QUANTITY_MAX),
            clip(&text::display(&text), wire::INGREDIENT_MAX),
        ));
    }
    let more = rows
        .iter()
        .skip(wire::INGREDIENTS_MAX)
        .filter(|(heading, ..)| !heading)
        .count();
    rows.truncate(wire::INGREDIENTS_MAX);
    while rows.last().is_some_and(|(heading, ..)| *heading) {
        rows.pop();
    }
    (rows, saturate(more))
}

/// An ingredient's quantity and text. With a food (or a linked recipe, whose name stands for
/// it) they come from its parts; with none, Mealie's own line is the text, as it holds the
/// amount and hides a default quantity of 1.
fn ingredient(i: &mealie::Ingredient) -> (String, String) {
    let food = i.food.as_ref().or(i.linked_recipe.as_ref());
    if let (None, Some(display)) = (food, &i.display) {
        return (String::new(), display.clone());
    }
    let quantity = match (i.quantity.filter(|q| q.is_finite() && *q > 0.0), &i.unit) {
        (Some(q), Some(unit)) => format!("{} {unit}", number(q)),
        (Some(q), None) => number(q),
        (None, Some(unit)) => unit.clone(),
        (None, None) => String::new(),
    };
    let text = match (food, i.note.as_str()) {
        (Some(food), "") => food.clone(),
        (Some(food), note) => format!("{food}, {note}"),
        (None, note) => note.to_string(),
    };
    (quantity, text)
}

/// The steps with their headings, long ones split, and how many steps the cap left out: a
/// split step counts once, a heading not at all. A step that does not fit whole is left out
/// whole, and the cut never ends on a heading.
fn steps(all: &[mealie::Step]) -> (Vec<Step>, u16) {
    let mut out: Vec<(usize, Step)> = Vec::new();
    for (source, step) in all.iter().enumerate() {
        if let Some(title) = &step.title {
            out.push((
                source,
                Step {
                    heading: true,
                    continues: false,
                    text: clip(&text::display(title), wire::STEP_MAX),
                    durations: Vec::new(),
                },
            ));
        }
        let body = text::display(step.text.trim());
        // The step's own timer comes before any found in the text. All of them go on its first
        // part, so a time that straddles a cut is not lost.
        let own = step.duration_seconds.and_then(|s| u32::try_from(s).ok());
        let mut durations = Vec::new();
        for secs in own.into_iter().chain(durations::find(&body)) {
            if (wire::DURATION_MIN_S..=wire::DURATION_MAX_S).contains(&secs)
                && !durations.contains(&secs)
                && durations.len() < wire::DURATIONS_MAX
            {
                durations.push(secs);
            }
        }
        let mut parts = split(&body, wire::STEP_MAX);
        // Timers with no text still go: a part of no text carries them.
        if parts.is_empty() && !durations.is_empty() {
            parts.push("");
        }
        for (n, part) in parts.into_iter().enumerate() {
            out.push((
                source,
                Step {
                    heading: false,
                    continues: n > 0,
                    text: part.to_string(),
                    durations: std::mem::take(&mut durations),
                },
            ));
        }
    }
    // A step that does not fit whole is left out whole, with its heading.
    let mut kept = out.len().min(wire::STEPS_MAX);
    if let Some((source, _)) = out.get(kept) {
        while kept > 0 && out[kept - 1].0 == *source {
            kept -= 1;
        }
    }
    while kept > 0 && out[kept - 1].1.heading {
        kept -= 1;
    }
    let mut left_out: Vec<usize> = out[kept..]
        .iter()
        .filter(|(_, s)| !s.heading)
        .map(|(source, _)| *source)
        .collect();
    left_out.dedup();
    out.truncate(kept);
    (
        out.into_iter().map(|(_, s)| s).collect(),
        saturate(left_out.len()),
    )
}

/// `text` in parts of at most `max` bytes, each cut at the last sentence end that fits, else
/// the last space, else the last whole character cluster. A no-break space is no place to cut.
fn split(text: &str, max: usize) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        if rest.len() <= max {
            parts.push(rest);
            break;
        }
        let limit = whole_cluster(rest, max);
        let head = &rest[..limit];
        let cut = head
            .char_indices()
            .filter(|(i, c)| {
                matches!(c, '.' | '!' | '?') && rest[i + c.len_utf8()..].starts_with(breakable)
            })
            .map(|(i, c)| i + c.len_utf8())
            .next_back()
            .or_else(|| head.rfind(breakable))
            .filter(|cut| *cut > 0)
            .unwrap_or(limit);
        let (part, tail) = rest.split_at(cut);
        let part = part.trim_end();
        if !part.is_empty() {
            parts.push(part);
        }
        rest = tail.trim_start();
    }
    parts
}

/// A quantity as a cook writes it: `2½`, `⅓`, `1.25`. A third or sixth is matched to a
/// thousandth, as Mealie stores them; any other value that is rounded is marked `~`.
fn number(n: f64) -> String {
    const FRACTIONS: [(f64, char); 15] = [
        (1.0 / 8.0, '⅛'),
        (1.0 / 6.0, '⅙'),
        (1.0 / 5.0, '⅕'),
        (1.0 / 4.0, '¼'),
        (1.0 / 3.0, '⅓'),
        (3.0 / 8.0, '⅜'),
        (2.0 / 5.0, '⅖'),
        (1.0 / 2.0, '½'),
        (3.0 / 5.0, '⅗'),
        (5.0 / 8.0, '⅝'),
        (2.0 / 3.0, '⅔'),
        (3.0 / 4.0, '¾'),
        (4.0 / 5.0, '⅘'),
        (5.0 / 6.0, '⅚'),
        (7.0 / 8.0, '⅞'),
    ];
    let whole = n.floor();
    let frac = n - whole;
    let within = |a: f64, b: f64, by: f64| (a - b).abs() < by;
    // Float noise only, so a value that is not whole is shown as it is.
    if within(frac, 0.0, 1e-9) {
        return format!("{whole}");
    }
    let lead = if whole > 0.0 {
        format!("{whole}")
    } else {
        String::new()
    };
    // Mealie stores thirds and sixths as floats of a few digits; the other fractions are exact.
    let snaps = |f: f64| {
        let loose = [1.0 / 3.0, 2.0 / 3.0, 1.0 / 6.0, 5.0 / 6.0].contains(&f);
        within(frac, f, if loose { 1e-3 } else { 1e-9 })
    };
    if let Some((_, glyph)) = FRACTIONS.iter().find(|(f, _)| snaps(*f)) {
        return format!("{lead}{glyph}");
    }
    if n < 0.01 {
        return "<0.01".into();
    }
    let hundredths = n * 100.0;
    let exact = (hundredths - hundredths.round()).abs() < 1e-6;
    let shown = format!("{n:.2}");
    let shown = shown.trim_end_matches('0').trim_end_matches('.');
    format!("{}{shown}", if exact { "" } else { "~" })
}

/// `text` cut to `max` bytes between character clusters, ending in `…` when it was cut.
fn clip(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_string();
    }
    let end = whole_cluster(text, max - '…'.len_utf8());
    format!("{}…", text[..end].trim_end())
}

/// The largest cut of `text` at most `max` bytes in that splits no grapheme cluster (an emoji
/// and its selector, a flag, a joined sequence, a letter and its accents). A single cluster
/// longer than `max` is cut between characters.
fn whole_cluster(text: &str, max: usize) -> usize {
    let cut = text
        .grapheme_indices(true)
        .map(|(i, g)| i + g.len())
        .take_while(|end| *end <= max)
        .last();
    cut.unwrap_or_else(|| {
        (0..=max)
            .rev()
            .find(|i| text.is_char_boundary(*i))
            .unwrap_or(0)
    })
}

/// Where a line may break: a space or tab, never a no-break space.
fn breakable(c: char) -> bool {
    c == ' ' || c == '\t'
}

/// A recipe id in the 36-character form Mealie uses: lower-case hex in groups of 8-4-4-4-12.
pub fn hyphenated(id: RecipeId) -> String {
    let hex: String = id.0.iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    )
}

/// The 16 bytes of a UUID in its 36-character form.
fn uuid(text: &str) -> Option<RecipeId> {
    let hex: String = text.chars().filter(|c| *c != '-').collect();
    let dashes = [8, 13, 18, 23];
    let shaped = text.len() == 36
        && text
            .char_indices()
            .all(|(i, c)| (c == '-') == dashes.contains(&i));
    if !shaped || hex.len() != 32 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut id = [0u8; 16];
    for (byte, pair) in id.iter_mut().zip(hex.as_bytes().chunks(2)) {
        *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(RecipeId(id))
}

fn epoch_day(date: CivilDate) -> Date {
    Date((date - CivilDate::constant(1970, 1, 1)).get_days())
}

fn saturate(n: usize) -> u16 {
    u16::try_from(n).unwrap_or(u16::MAX)
}

/// 32-bit FNV-1a, pinned: the same bytes always give the same revision.
pub(crate) fn fnv1a(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0x811c_9dc5, |hash, b| {
        (hash ^ u32::from(*b)).wrapping_mul(0x0100_0193)
    })
}
