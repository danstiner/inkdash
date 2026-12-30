//! Mealie's recipes, read through Home Assistant's `mealie` services.
//!
//! The answers are the integration's `asdict` of aiomealie's models: snake_case names, times
//! as ISO 8601 text. A field they must carry that is missing or of another type is `Odd`,
//! never an empty result.

use std::time::Duration;

use serde_json::{Value, json};

use super::call::{CallError, Client};

const DOMAIN: &str = "mealie";

/// The most recipes asked for: Home Assistant gives ten when none is named.
const RECIPE_LIMIT: usize = 1000;

/// Reads from the Mealie integration's loaded config entry.
pub struct Mealie {
    client: Client,
    entry_id: String,
    within: Duration,
}

/// A recipe as the list of all of them holds it.
#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    pub id: String,
    pub name: String,
    pub categories: Vec<String>,
    /// When it was last made, as Home Assistant writes the time. Later times sort later as
    /// text: every one is written the same way.
    pub last_made: Option<String>,
}

/// One recipe, whole.
#[derive(Clone, Debug, PartialEq)]
pub struct Recipe {
    pub name: String,
    pub servings: Option<f64>,
    pub yield_quantity: Option<f64>,
    /// What the yield is of, such as `loaves`.
    pub yield_text: Option<String>,
    pub prep_time_seconds: Option<u64>,
    /// The time spent cooking.
    pub perform_time_seconds: Option<u64>,
    pub total_time_seconds: Option<u64>,
    /// Mealie's mark for the recipe's image, which changes when the image does. None for a
    /// recipe with no image.
    pub image: Option<String>,
    pub ingredients: Vec<Ingredient>,
    pub steps: Vec<Step>,
}

/// An ingredient as Mealie holds it. A parsed one has a quantity, unit and food; an unparsed
/// one has its whole text in `note`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ingredient {
    /// A heading that starts a group of ingredients.
    pub title: Option<String>,
    pub quantity: Option<f64>,
    pub unit: Option<String>,
    /// Mealie's own abbreviation of the unit, and its plural name.
    pub unit_short: Option<String>,
    pub unit_plural: Option<String>,
    pub food: Option<String>,
    /// The name of the recipe this line links to, which stands for the food.
    pub linked_recipe: Option<String>,
    pub note: Option<String>,
    /// Mealie's own text for the whole line.
    pub display: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Step {
    /// A heading that starts a group of steps.
    pub title: Option<String>,
    pub text: String,
    /// The step's own timer.
    pub duration_seconds: Option<u64>,
}

impl Mealie {
    /// `None` when Home Assistant has no loaded Mealie entry. Each read is given `within`.
    pub async fn find(client: Client, within: Duration) -> Result<Option<Mealie>, CallError> {
        let entry_id = client.config_entry(DOMAIN, within).await?;
        Ok(entry_id.map(|entry_id| Mealie {
            client,
            entry_id,
            within,
        }))
    }

    /// The recipes, in Mealie's order, and how many more it has than these.
    pub async fn recipes(&self) -> Result<(Vec<Listed>, usize), CallError> {
        let data = json!({"config_entry_id": self.entry_id, "result_limit": RECIPE_LIMIT});
        let answer = self.call("get_recipes", data).await?;
        let recipes = &answer["recipes"];
        let items = recipes["items"].as_array().ok_or(CallError::Odd)?;
        let listed: Vec<Listed> = items.iter().map(listed).collect::<Result<_, _>>()?;
        let total = recipes["total"].as_u64().unwrap_or(0) as usize;
        let more = total.saturating_sub(listed.len());
        Ok((listed, more))
    }

    /// The recipe with this id, in Mealie's hyphenated form.
    pub async fn recipe(&self, id: &str) -> Result<Recipe, CallError> {
        let data = json!({"config_entry_id": self.entry_id, "recipe_id": id});
        let answer = self.call("get_recipe", data).await?;
        let recipe = &answer["recipe"];
        let ingredients = recipe["ingredients"].as_array().ok_or(CallError::Odd)?;
        let steps = recipe["instructions"].as_array().ok_or(CallError::Odd)?;
        Ok(Recipe {
            name: text(recipe, "name")?,
            servings: positive(&recipe["recipe_servings"]),
            yield_quantity: positive(&recipe["recipe_yield_quantity"]),
            yield_text: optional(recipe, "recipe_yield"),
            prep_time_seconds: recipe["prep_time_seconds"].as_u64(),
            perform_time_seconds: recipe["perform_time_seconds"].as_u64(),
            total_time_seconds: recipe["total_time_seconds"].as_u64(),
            image: optional(recipe, "image"),
            ingredients: ingredients.iter().map(ingredient).collect(),
            steps: steps.iter().map(step).collect::<Result<_, _>>()?,
        })
    }

    async fn call(&self, service: &str, data: Value) -> Result<Value, CallError> {
        self.client
            .call_service(DOMAIN, service, data, self.within)
            .await
    }
}

fn listed(recipe: &Value) -> Result<Listed, CallError> {
    let categories = recipe["categories"].as_array().ok_or(CallError::Odd)?;
    Ok(Listed {
        id: text(recipe, "recipe_id")?,
        name: text(recipe, "name")?,
        categories: categories
            .iter()
            .map(|category| text(category, "name"))
            .collect::<Result<_, _>>()?,
        last_made: recipe["last_made"].as_str().map(Into::into),
    })
}

fn ingredient(ingredient: &Value) -> Ingredient {
    Ingredient {
        title: optional(ingredient, "title"),
        quantity: positive(&ingredient["quantity"]),
        unit: optional(&ingredient["unit"], "name"),
        unit_short: optional(&ingredient["unit"], "abbreviation"),
        unit_plural: optional(&ingredient["unit"], "plural_name"),
        food: optional(&ingredient["food"], "name"),
        linked_recipe: optional(&ingredient["referenced_recipe"], "name"),
        note: optional(ingredient, "note"),
        display: optional(ingredient, "display"),
    }
}

fn step(step: &Value) -> Result<Step, CallError> {
    Ok(Step {
        title: optional(step, "title"),
        text: text(step, "text")?,
        duration_seconds: step["duration_seconds"].as_u64(),
    })
}

/// A number Mealie means: it sends 0 for one that is not set.
fn positive(value: &Value) -> Option<f64> {
    value.as_f64().filter(|n| n.is_finite() && *n > 0.0)
}

/// A string field that may be missing, `null` or empty.
fn optional(value: &Value, key: &str) -> Option<String> {
    let text = value[key].as_str().filter(|text| !text.is_empty());
    text.map(Into::into)
}

/// A string field that must be there.
fn text(value: &Value, key: &str) -> Result<String, CallError> {
    value[key].as_str().map(Into::into).ok_or(CallError::Odd)
}
