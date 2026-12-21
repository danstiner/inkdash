//! Mealie's recipes and meal plan, read through Home Assistant's `mealie` services.
//!
//! The answers are the integration's `asdict` of aiomealie's models (snake_case, dates as
//! ISO strings). A field they must carry that is missing or of another type is `Odd`, never
//! an empty result.

use std::collections::HashSet;
use std::time::Duration;

use jiff::civil::Date;
use serde_json::{Value, json};
use tokio::time::Instant;

use super::call::{CallError, Client};

/// What `get_recipes` is asked for; getting exactly this many means there may be more.
pub const RECIPE_LIMIT: usize = 1000;

/// The most pages followed when Home Assistant says how many there are.
const MAX_PAGES: u64 = 20;

const DOMAIN: &str = "mealie";

/// Reads from the Mealie integration's config entry.
pub struct Mealie {
    client: Client,
    entry_id: String,
    within: Duration,
}

/// Who is cooking what: one entry of the meal plan.
#[derive(Clone, Debug, PartialEq)]
pub struct Planned {
    /// The house's calendar date, as Mealie holds it.
    pub date: Date,
    pub meal: Meal,
    /// The entry's own title, else its note: the text of a plan entry that is not a recipe.
    pub title: Option<String>,
    pub recipe: Option<RecipeRef>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Meal {
    Breakfast,
    Lunch,
    Dinner,
    /// Any other entry type, as Mealie names it.
    Other(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct RecipeRef {
    pub id: String,
    pub name: String,
}

/// Every recipe, with what it is filed under.
#[derive(Clone, Debug, PartialEq)]
pub struct Recipes {
    pub items: Vec<RecipeSummary>,
    /// There may be recipes this list does not hold.
    pub partial: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RecipeSummary {
    pub id: String,
    pub name: String,
    pub categories: Vec<String>,
    pub tags: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Recipe {
    pub id: String,
    pub name: String,
    pub servings: Option<f64>,
    pub yield_quantity: Option<f64>,
    pub yield_text: Option<String>,
    pub total_time_seconds: Option<u64>,
    pub ingredients: Vec<Ingredient>,
    pub steps: Vec<Step>,
}

/// An ingredient as Mealie holds it. A parsed one has a quantity, unit and food; an unparsed
/// one has its whole text in `note`.
#[derive(Clone, Debug, PartialEq)]
pub struct Ingredient {
    /// A heading that starts a group of ingredients.
    pub title: Option<String>,
    /// `None` when Mealie has none: it sends 0 for an ingredient with no quantity.
    pub quantity: Option<f64>,
    pub unit: Option<String>,
    pub food: Option<String>,
    /// The name of the recipe this line links to, which stands for the food.
    pub linked_recipe: Option<String>,
    /// Empty when Mealie has no note.
    pub note: String,
    /// Mealie's own text for the whole line.
    pub display: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub title: Option<String>,
    pub text: String,
    /// The step's own timer.
    pub duration_seconds: Option<u64>,
}

impl Mealie {
    pub fn new(client: Client, entry_id: String, within: Duration) -> Mealie {
        Mealie {
            client,
            entry_id,
            within,
        }
    }

    /// The plan from `start` to `end`, both days included, in the order Mealie gives.
    pub async fn plan(&self, start: Date, end: Date) -> Result<Vec<Planned>, CallError> {
        let data = json!({
            "config_entry_id": self.entry_id,
            "start_date": start.to_string(),
            "end_date": end.to_string(),
        });
        let answer = self.call("get_mealplan", data).await?;
        let entries = answer["mealplan"].as_array().ok_or(CallError::Odd)?;
        entries.iter().map(parse_planned).collect()
    }

    /// Every recipe, all within one `within`. When Home Assistant gives `total_pages` the
    /// pages are followed; else exactly `RECIPE_LIMIT` recipes marks the list `partial`. So
    /// does a count that differs from the `total` the last page gives: a recipe deleted or
    /// added between pages shifts the rest.
    pub async fn recipes(&self) -> Result<Recipes, CallError> {
        let due = Instant::now() + self.within;
        let mut total: Option<u64>;
        let mut items = Vec::new();
        let mut seen = HashSet::new();
        let mut page = 1;
        let mut pages = None;
        loop {
            let mut data = json!({
                "config_entry_id": self.entry_id,
                "result_limit": RECIPE_LIMIT,
            });
            if page > 1 {
                data["page"] = page.into();
            }
            let left = due.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(CallError::TimedOut);
            }
            let answer = self.call_within("get_recipes", data, left).await?;
            let recipes = &answer["recipes"];
            total = recipes["total"].as_u64();
            let found = recipes["items"].as_array().ok_or(CallError::Odd)?;
            if page == 1 {
                pages = recipes["total_pages"].as_u64();
            }
            for recipe in found {
                let recipe = parse_summary(recipe)?;
                // A recipe added meanwhile moves the pages; it is listed once.
                if seen.insert(recipe.id.clone()) {
                    items.push(recipe);
                }
            }
            match pages {
                Some(total) if page < total.min(MAX_PAGES) => page += 1,
                _ => break,
            }
        }
        let cut = match pages {
            Some(pages) => pages > MAX_PAGES,
            None => items.len() == RECIPE_LIMIT,
        };
        let miscounted = total.is_some_and(|total| total != items.len() as u64);
        let partial = cut || miscounted;
        Ok(Recipes { items, partial })
    }

    pub async fn recipe(&self, id: &str) -> Result<Recipe, CallError> {
        let data = json!({"config_entry_id": self.entry_id, "recipe_id": id});
        let answer = self.call("get_recipe", data).await?;
        parse_recipe(&answer["recipe"])
    }

    async fn call(&self, service: &str, data: Value) -> Result<Value, CallError> {
        self.call_within(service, data, self.within).await
    }

    async fn call_within(
        &self,
        service: &str,
        data: Value,
        within: Duration,
    ) -> Result<Value, CallError> {
        self.client
            .call_service(DOMAIN, service, data, within)
            .await
    }
}

fn parse_planned(entry: &Value) -> Result<Planned, CallError> {
    let date = entry["mealplan_date"]
        .as_str()
        .and_then(|d| d.parse().ok())
        .ok_or(CallError::Odd)?;
    let meal = match entry["entry_type"].as_str().ok_or(CallError::Odd)? {
        "breakfast" => Meal::Breakfast,
        "lunch" => Meal::Lunch,
        "dinner" => Meal::Dinner,
        other => Meal::Other(other.into()),
    };
    let recipe = match &entry["recipe"] {
        Value::Null => None,
        r => Some(RecipeRef {
            id: text(r, "recipe_id")?,
            name: text(r, "name")?,
        }),
    };
    Ok(Planned {
        date,
        meal,
        title: optional_text(entry, "title").or_else(|| optional_text(entry, "description")),
        recipe,
    })
}

fn parse_summary(recipe: &Value) -> Result<RecipeSummary, CallError> {
    Ok(RecipeSummary {
        id: text(recipe, "recipe_id")?,
        name: text(recipe, "name")?,
        categories: names(&recipe["categories"])?,
        tags: names(&recipe["tags"])?,
    })
}

fn parse_recipe(recipe: &Value) -> Result<Recipe, CallError> {
    let ingredients = recipe["ingredients"].as_array().ok_or(CallError::Odd)?;
    let steps = recipe["instructions"].as_array().ok_or(CallError::Odd)?;
    Ok(Recipe {
        id: text(recipe, "recipe_id")?,
        name: text(recipe, "name")?,
        servings: positive(&recipe["recipe_servings"]),
        yield_quantity: positive(&recipe["recipe_yield_quantity"]),
        yield_text: optional_text(recipe, "recipe_yield"),
        total_time_seconds: recipe["total_time_seconds"].as_u64(),
        ingredients: ingredients
            .iter()
            .map(parse_ingredient)
            .collect::<Result<_, _>>()?,
        steps: steps.iter().map(parse_step).collect::<Result<_, _>>()?,
    })
}

fn parse_ingredient(ingredient: &Value) -> Result<Ingredient, CallError> {
    Ok(Ingredient {
        title: optional_text(ingredient, "title"),
        quantity: positive(&ingredient["quantity"]),
        unit: optional_text(&ingredient["unit"], "name"),
        food: optional_text(&ingredient["food"], "name"),
        linked_recipe: optional_text(&ingredient["referenced_recipe"], "name"),
        note: optional_text(ingredient, "note").unwrap_or_default(),
        display: optional_text(ingredient, "display"),
    })
}

fn parse_step(step: &Value) -> Result<Step, CallError> {
    Ok(Step {
        title: optional_text(step, "title"),
        text: text(step, "text")?,
        duration_seconds: step["duration_seconds"].as_u64(),
    })
}

/// A number Mealie means: it sends 0 for one that is not set.
fn positive(value: &Value) -> Option<f64> {
    value.as_f64().filter(|n| *n > 0.0)
}

/// A string field that must be there.
fn text(value: &Value, key: &str) -> Result<String, CallError> {
    value[key].as_str().map(Into::into).ok_or(CallError::Odd)
}

/// A string field that may be missing, `null` or empty.
fn optional_text(value: &Value, key: &str) -> Option<String> {
    value[key]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(Into::into)
}

/// The `name` of each object in a list of categories or tags.
fn names(list: &Value) -> Result<Vec<String>, CallError> {
    let list = list.as_array().ok_or(CallError::Odd)?;
    list.iter().map(|item| text(item, "name")).collect()
}
