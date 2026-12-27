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

/// A string field that must be there.
fn text(value: &Value, key: &str) -> Result<String, CallError> {
    value[key].as_str().map(Into::into).ok_or(CallError::Odd)
}
