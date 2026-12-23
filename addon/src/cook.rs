//! The cook widget's reads: the cookbook and a recipe, fetched from Mealie, shaped and sent to
//! the device as bulk messages before the action is answered `Done`.
//!
//! Each read gives the config-entry lookup and the Mealie calls one read deadline between them,
//! counted from when the handler starts; the table's own cut-off bounds the action from its
//! arrival. A device that already holds the current `rev` is answered `Done` with no
//! message. A recipe photo has no handler yet: its action is answered `Unknown`.

use std::sync::Arc;

use jiff::civil::Date;
use protocol::{ActResult, Action};
use tokio::time::Instant;

use crate::actions::{Actions, Bulk, Kind, READ_WITHIN};
use crate::cooking::{self, Cookbook, Recipe};
use crate::ha::call::{CallError, Client};
use crate::ha::mealie::Mealie;

/// The integration the reads go to.
const DOMAIN: &str = "mealie";

/// Adds the cookbook and recipe reads to `actions`. `today` is the house's date, or none until its
/// zone is known.
pub fn reads(
    actions: Actions,
    client: Client,
    today: impl Fn() -> Option<Date> + Send + Sync + 'static,
) -> Actions {
    let kitchen = Arc::new(Kitchen {
        client,
        today: Box::new(today),
    });
    let cookbook = kitchen.clone();
    actions
        .on(Kind::Cookbook, false, move |action, bulk| {
            let kitchen = cookbook.clone();
            Box::pin(async move { kitchen.cookbook(action, bulk).await })
        })
        .on(Kind::Recipe, false, move |action, bulk| {
            let kitchen = kitchen.clone();
            Box::pin(async move { kitchen.recipe(action, bulk).await })
        })
}

struct Kitchen {
    client: Client,
    today: Box<dyn Fn() -> Option<Date> + Send + Sync>,
}

impl Kitchen {
    async fn cookbook(&self, action: Action, bulk: Bulk) -> ActResult {
        let Action::Cookbook { held } = action else {
            return ActResult::Unknown;
        };
        let Some(today) = (self.today)() else {
            log::debug!("cook: the home's zone is not known yet, so there is no date to plan for");
            return ActResult::Home;
        };
        let mealie = match self.mealie().await {
            Ok(mealie) => mealie,
            Err(result) => return result,
        };
        let Ok(tomorrow) = today.tomorrow() else {
            log::error!("cook: the day after today is out of range");
            return ActResult::Home;
        };
        let (plan, recipes) = match tokio::try_join!(mealie.plan(today, tomorrow), mealie.recipes())
        {
            Ok(read) => read,
            Err(e) => return failed("the cookbook", &e),
        };
        let cookbook = match Cookbook::shape(today, &plan, &recipes) {
            Ok(cookbook) => cookbook,
            Err(e) => {
                log::error!("cook: the cookbook cannot be encoded: {e:?}");
                return ActResult::Home;
            }
        };
        if held == Some(cookbook.rev()) {
            log::trace!("cook: the device holds the cookbook");
            return ActResult::Done;
        }
        match cookbook.message() {
            Ok(frame) => sent(&bulk, frame).await,
            Err(e) => {
                log::error!("cook: the cookbook cannot be encoded: {e:?}");
                ActResult::Home
            }
        }
    }

    async fn recipe(&self, action: Action, bulk: Bulk) -> ActResult {
        let Action::Recipe { id, held } = action else {
            return ActResult::Unknown;
        };
        let mealie = match self.mealie().await {
            Ok(mealie) => mealie,
            Err(result) => return result,
        };
        let read = match mealie.recipe(&cooking::hyphenated(id)).await {
            Ok(read) => read,
            Err(e) => return failed("a recipe", &e),
        };
        let recipe = match Recipe::shape(&read) {
            Ok(recipe) if recipe.id() == id => recipe,
            Ok(_) => {
                log::warn!("cook: Mealie answered for another recipe than the one asked for");
                return ActResult::Home;
            }
            Err(e) => {
                log::warn!("cook: a recipe cannot be sent: {e:?}");
                return ActResult::Home;
            }
        };
        if held == Some(recipe.rev()) {
            log::trace!("cook: the device holds the recipe");
            return ActResult::Done;
        }
        match recipe.message() {
            Ok(frame) => sent(&bulk, frame).await,
            Err(e) => {
                log::error!("cook: a recipe cannot be encoded: {e:?}");
                ActResult::Home
            }
        }
    }

    /// Reads from the Mealie integration's loaded entry, within one read deadline from now.
    async fn mealie(&self) -> Result<Mealie, ActResult> {
        let due = Instant::now() + READ_WITHIN;
        let left = || due.saturating_duration_since(Instant::now());
        match self.client.config_entry(DOMAIN, left()).await {
            Ok(Some(entry)) => Ok(Mealie::new(self.client.clone(), entry, left())),
            Ok(None) => {
                log::debug!("cook: Home Assistant has no loaded Mealie entry");
                Err(ActResult::Home)
            }
            Err(e) => Err(failed("the Mealie entry", &e)),
        }
    }
}

async fn sent(bulk: &Bulk, frame: Vec<u8>) -> ActResult {
    if bulk.send_frame(frame).await {
        ActResult::Done
    } else {
        ActResult::TimedOut
    }
}

/// The answer for a read that failed: silence is `TimedOut`, anything else the home's fault.
fn failed(what: &str, e: &CallError) -> ActResult {
    log::warn!("cook: reading {what} failed: {e:?}");
    match e {
        CallError::TimedOut => ActResult::TimedOut,
        _ => ActResult::Home,
    }
}
