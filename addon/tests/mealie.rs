//! The Mealie reads, against a fake Home Assistant that answers with invented fixtures in the
//! shapes of the integration's `asdict` output.

mod fake_ha;
mod fixtures;

use std::time::Duration;

use addon::ha::call::{CallError, Client};
use addon::ha::mealie::{Meal, Mealie, RECIPE_LIMIT};
use addon::ha::{Fatal, Home, run};
use fake_ha::{Behaviour::Serve, Fake, Reply};
use jiff::civil::date;
use protocol::Secret;
use serde_json::{Value, json};
use tokio::sync::watch;
use tokio::task::JoinHandle;

const WITHIN: Duration = Duration::from_secs(5);

fn mealie(fake: &Fake, within: Duration) -> (JoinHandle<Fatal>, Mealie) {
    let (client, queue): (Client, _) = addon::ha::call::channel();
    let (home, _) = watch::channel(Home::default());
    let (states, _) = watch::channel(Default::default());
    let url = fake.url.clone();
    let task = tokio::spawn(async move {
        let token = Secret::new("invented-token-0123456789abcdef0123456789");
        run(
            &url,
            token,
            home,
            states,
            Vec::new(),
            None,
            None,
            Some(queue),
        )
        .await
    });
    (task, Mealie::new(client, "entry-1".into(), within))
}

fn reply(fake: &Fake, service: &str, response: Value) {
    let result = json!({"context": {"id": "invented"}, "response": response});
    fake.set_reply(service, Reply::Result(result));
}

/// The answer of `get_recipes`: the list object under `recipes`.
fn recipes_reply(list: Value) -> Value {
    json!({ "recipes": list })
}

fn summary(n: usize) -> Value {
    json!({
        "recipe_id": format!("00000000-0000-4000-8000-{n:012}"),
        "name": format!("Recipe {n}"),
        "categories": [],
        "tags": [{"tag_id": "t1", "name": "quick", "slug": "quick"}],
    })
}

fn summaries(count: usize) -> Vec<Value> {
    (0..count).map(summary).collect()
}

#[tokio::test]
async fn a_plan_is_asked_for_by_day_and_gives_each_entry_with_or_without_a_recipe() {
    let fake = Fake::start(vec![Serve]).await;
    reply(
        &fake,
        "mealie.get_mealplan",
        json!({"mealplan": [
            {"mealplan_id": 1, "mealplan_date": "2026-12-21", "entry_type": "dinner",
             "title": "", "description": "",
             "recipe": {"recipe_id": "r1", "name": "Soup", "tags": [], "categories": []}},
            {"mealplan_id": 2, "mealplan_date": "2026-12-22", "entry_type": "side",
             "title": "Bread", "description": "", "recipe": null},
            {"mealplan_id": 3, "mealplan_date": "2026-12-22", "entry_type": "lunch",
             "title": "", "description": "Leftovers", "recipe": null},
        ]}),
    );
    let (_task, mealie) = mealie(&fake, WITHIN);
    let plan = mealie
        .plan(date(2026, 12, 21), date(2026, 12, 22))
        .await
        .unwrap();
    assert_eq!(plan.len(), 3);
    assert_eq!(plan[2].title.as_deref(), Some("Leftovers"));
    assert_eq!(plan[0].date, date(2026, 12, 21));
    assert_eq!(plan[0].meal, Meal::Dinner);
    assert_eq!(plan[0].title, None);
    assert_eq!(
        plan[0].recipe.as_ref().map(|r| r.name.as_str()),
        Some("Soup")
    );
    assert_eq!(plan[1].meal, Meal::Other("side".into()));
    assert_eq!(plan[1].title.as_deref(), Some("Bread"));
    assert_eq!(plan[1].recipe, None);
    let seen = fake.seen.lock().unwrap();
    let call = seen.iter().find(|m| m["type"] == "call_service").unwrap();
    assert_eq!(call["service"], "get_mealplan");
    assert_eq!(call["service_data"]["config_entry_id"], "entry-1");
    assert_eq!(call["service_data"]["start_date"], "2026-12-21");
    assert_eq!(call["service_data"]["end_date"], "2026-12-22");
}

#[tokio::test]
async fn an_empty_plan_is_empty_and_a_plan_that_is_no_list_is_odd() {
    let fake = Fake::start(vec![Serve]).await;
    reply(&fake, "mealie.get_mealplan", json!({"mealplan": []}));
    let (_task, mealie) = mealie(&fake, WITHIN);
    let day = date(2026, 12, 21);
    assert_eq!(mealie.plan(day, day).await, Ok(Vec::new()));
    reply(&fake, "mealie.get_mealplan", json!({"mealplan": {}}));
    assert_eq!(mealie.plan(day, day).await, Err(CallError::Odd));
    reply(
        &fake,
        "mealie.get_mealplan",
        json!({"mealplan": [{"entry_type": "lunch"}]}),
    );
    assert_eq!(mealie.plan(day, day).await, Err(CallError::Odd));
}

#[tokio::test]
async fn recipes_come_with_tags_when_they_have_no_categories_and_fewer_than_the_limit_is_whole() {
    let fake = Fake::start(vec![Serve]).await;
    let mut items = summaries(2);
    items[1]["categories"] = json!([{"category_id": "c1", "name": "Soups", "slug": "soups"}]);
    reply(
        &fake,
        "mealie.get_recipes",
        recipes_reply(json!({"items": items})),
    );
    let (_task, mealie) = mealie(&fake, WITHIN);
    let recipes = mealie.recipes().await.unwrap();
    assert_eq!(recipes.items.len(), 2);
    assert!(!recipes.partial);
    assert!(recipes.items[0].categories.is_empty());
    assert_eq!(recipes.items[0].tags, ["quick"]);
    assert_eq!(recipes.items[1].categories, ["Soups"]);
    let seen = fake.seen.lock().unwrap();
    let call = seen.iter().find(|m| m["type"] == "call_service").unwrap();
    assert_eq!(call["service_data"]["result_limit"], RECIPE_LIMIT);
    assert_eq!(call["service_data"]["config_entry_id"], "entry-1");
}

#[tokio::test]
async fn exactly_the_limit_of_recipes_is_partial_and_one_fewer_is_not() {
    let fake = Fake::start(vec![Serve]).await;
    reply(
        &fake,
        "mealie.get_recipes",
        recipes_reply(json!({"items": summaries(RECIPE_LIMIT)})),
    );
    let (_task, mealie) = mealie(&fake, WITHIN);
    let full = mealie.recipes().await.unwrap();
    assert_eq!(full.items.len(), RECIPE_LIMIT);
    assert!(full.partial);
    reply(
        &fake,
        "mealie.get_recipes",
        recipes_reply(json!({"items": summaries(RECIPE_LIMIT - 1)})),
    );
    assert!(!mealie.recipes().await.unwrap().partial);
}

#[tokio::test]
async fn total_pages_makes_it_follow_every_page_and_list_a_recipe_once() {
    let fake = Fake::start(vec![Serve]).await;
    // The fake gives each page the same answer, as a shifted page would repeat recipes.
    reply(
        &fake,
        "mealie.get_recipes",
        recipes_reply(json!({"page": 1, "total_pages": 3, "items": summaries(RECIPE_LIMIT)})),
    );
    let (_task, mealie) = mealie(&fake, WITHIN);
    let recipes = mealie.recipes().await.unwrap();
    assert_eq!(recipes.items.len(), RECIPE_LIMIT);
    assert!(!recipes.partial);
    let seen = fake.seen.lock().unwrap();
    let pages: Vec<_> = seen
        .iter()
        .filter(|m| m["type"] == "call_service")
        .map(|m| m["service_data"]["page"].clone())
        .collect();
    assert_eq!(pages, [Value::Null, json!(2), json!(3)]);
}

#[tokio::test]
async fn too_many_pages_are_cut_and_marked_partial() {
    let fake = Fake::start(vec![Serve]).await;
    reply(
        &fake,
        "mealie.get_recipes",
        recipes_reply(json!({"total_pages": 500, "items": summaries(3)})),
    );
    let (_task, mealie) = mealie(&fake, WITHIN);
    let recipes = mealie.recipes().await.unwrap();
    assert!(recipes.partial);
    let calls = fake
        .seen_types()
        .iter()
        .filter(|t| *t == "call_service")
        .count();
    assert_eq!(calls, 20);
}

#[tokio::test]
async fn a_recipe_gives_parsed_and_unparsed_ingredients_and_a_steps_own_timer() {
    let fake = Fake::start(vec![Serve]).await;
    reply(
        &fake,
        "mealie.get_recipe",
        json!({"recipe": {
            "recipe_id": "r1", "name": "Soup", "slug": "soup", "categories": [], "tags": [],
            "recipe_servings": 4.0, "recipe_yield_quantity": 0.0, "recipe_yield": "4 bowls",
            "total_time_seconds": 3600, "image": "abc1",
            "ingredients": [
                {"quantity": 2.0, "note": "chopped", "title": "Base", "display": "2 cups onion, chopped",
                 "unit": {"name": "cup", "abbreviation": "c"}, "food": {"name": "onion"},
                 "reference_id": "i1", "is_food": true},
                {"quantity": 0.0, "note": "a pinch of salt", "title": null,
                 "display": "a pinch of salt", "unit": null, "food": null, "reference_id": "i2"},
                {"quantity": 1.0, "note": "", "title": null, "display": "1",
                 "unit": null, "food": null, "reference_id": "i3",
                 "referenced_recipe": {"recipe_id": "r2", "name": "Pie crust"}},
                {"quantity": 0.0, "note": null, "title": null, "display": null,
                 "unit": null, "food": null, "reference_id": "i4"},
            ],
            "instructions": [
                {"instruction_id": "s1", "text": "Chop.", "title": "Prep",
                 "ingredient_references": [], "duration_seconds": null},
                {"instruction_id": "s2", "text": "Simmer.", "title": null,
                 "ingredient_references": [], "duration_seconds": 900},
            ],
        }}),
    );
    let (_task, mealie) = mealie(&fake, WITHIN);
    let recipe = mealie.recipe("r1").await.unwrap();
    assert_eq!(recipe.name, "Soup");
    assert_eq!(recipe.servings, Some(4.0));
    assert_eq!(recipe.yield_quantity, None);
    assert_eq!(recipe.yield_text.as_deref(), Some("4 bowls"));
    assert_eq!(recipe.total_time_seconds, Some(3600));
    let [parsed, unparsed, linked, bare] = &recipe.ingredients[..] else {
        panic!()
    };
    assert_eq!(parsed.title.as_deref(), Some("Base"));
    assert_eq!(parsed.quantity, Some(2.0));
    assert_eq!(parsed.unit.as_deref(), Some("cup"));
    assert_eq!(parsed.food.as_deref(), Some("onion"));
    assert_eq!(unparsed.quantity, None);
    assert_eq!(unparsed.unit, None);
    assert_eq!(unparsed.note, "a pinch of salt");
    assert_eq!(linked.linked_recipe.as_deref(), Some("Pie crust"));
    assert_eq!(linked.quantity, Some(1.0));
    assert_eq!(
        (bare.note.as_str(), bare.linked_recipe.as_deref()),
        ("", None)
    );
    let [prep, simmer] = &recipe.steps[..] else {
        panic!()
    };
    assert_eq!(
        (prep.title.as_deref(), prep.duration_seconds),
        (Some("Prep"), None)
    );
    assert_eq!(
        (simmer.text.as_str(), simmer.duration_seconds),
        ("Simmer.", Some(900))
    );
    let seen = fake.seen.lock().unwrap();
    let call = seen.iter().find(|m| m["type"] == "call_service").unwrap();
    assert_eq!(call["service_data"]["recipe_id"], "r1");
}

#[tokio::test]
async fn a_refusal_a_timeout_and_a_malformed_answer_are_errors_not_empty_lists() {
    let fake = Fake::start(vec![Serve]).await;
    fake.set_reply(
        "mealie.get_recipes",
        Reply::Refuse("service_validation_error"),
    );
    fake.set_reply("mealie.get_recipe", Reply::Silence);
    reply(&fake, "mealie.get_mealplan", json!({"unexpected": []}));
    let (_task, mealie) = mealie(&fake, Duration::from_millis(300));
    assert_eq!(
        mealie.recipes().await,
        Err(CallError::Refused("service_validation_error".into()))
    );
    assert_eq!(mealie.recipe("r1").await, Err(CallError::TimedOut));
    let day = date(2026, 12, 21);
    assert_eq!(mealie.plan(day, day).await, Err(CallError::Odd));
}

#[tokio::test]
async fn a_count_that_differs_from_the_total_is_partial_and_one_that_matches_is_not() {
    let fake = Fake::start(vec![Serve]).await;
    reply(
        &fake,
        "mealie.get_recipes",
        recipes_reply(json!({"total": 5, "items": summaries(3)})),
    );
    let (_task, mealie) = mealie(&fake, WITHIN);
    assert!(mealie.recipes().await.unwrap().partial);
    reply(
        &fake,
        "mealie.get_recipes",
        recipes_reply(json!({"total": 3, "items": summaries(3)})),
    );
    assert!(!mealie.recipes().await.unwrap().partial);
}

#[tokio::test]
async fn all_the_pages_share_one_time_limit() {
    let fake = Fake::start(vec![Serve]).await;
    let page = recipes_reply(json!({"total_pages": 3, "items": summaries(2)}));
    // Each page is within the limit; the three together are not.
    let late = Reply::Late(Duration::from_millis(200), json!({"response": page}));
    fake.set_reply("mealie.get_recipes", late);
    let (_task, mealie) = mealie(&fake, Duration::from_millis(500));
    assert_eq!(mealie.recipes().await, Err(CallError::TimedOut));
}
