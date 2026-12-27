//! The cook requests of a Home Assistant home, against a fake one that answers as the Mealie
//! integration does, with invented recipes.

mod fake_ha;
mod fixtures;

use addon::ha::{Fatal, Home, run};
use addon::requests::{self, Handler};
use fake_ha::{Behaviour::Serve, Fake, Reply};
use protocol::cooking::Cookbook;
use protocol::{Read, RequestKind, RequestResult, Secret, ToDevice, decode};
use serde_json::{Value, json};
use tokio::sync::watch;
use tokio::task::JoinHandle;

/// A handler whose Home Assistant is `fake`, with one loaded Mealie entry.
fn handler(fake: &Fake) -> (JoinHandle<Fatal>, Handler) {
    let entries = json!([{"entry_id": "e1", "domain": "mealie", "state": "loaded"}]);
    fake.set_reply("config_entries/get", Reply::Result(entries));
    let (client, calls) = addon::ha::call::channel();
    let (home, _) = watch::channel(Home::default());
    let (states, _) = watch::channel(Default::default());
    let url = fake.url.clone();
    let task = tokio::spawn(async move {
        let token = Secret::new("invented-token-0123456789abcdef0123456789");
        run(&url, token, home, states, Vec::new(), None, None, calls).await
    });
    (task, requests::home_assistant(client))
}

fn reply(fake: &Fake, service: &str, response: Value) {
    let result = json!({"context": {"id": "invented"}, "response": response});
    fake.set_reply(service, Reply::Result(result));
}

fn id(n: u8) -> String {
    format!("00000000-0000-4000-8000-0000000000{n:02x}")
}

fn listed(n: u8, name: &str, last_made: Value, categories: &[&str]) -> Value {
    let categories: Vec<Value> = categories.iter().map(|c| json!({"name": c})).collect();
    json!({"recipe_id": id(n), "name": name, "last_made": last_made, "categories": categories})
}

fn cookbook(frame: &[u8]) -> Cookbook<'_> {
    let Ok(Read::Message(ToDevice::Cookbook(cookbook))) = decode::<ToDevice>(frame) else {
        panic!("not a cookbook");
    };
    cookbook
}

#[tokio::test]
async fn the_cookbook_is_mealies_recipes_most_recently_made_first() {
    let fake = Fake::start(vec![Serve]).await;
    let items = json!([
        listed(1, "Lentil soup", json!(null), &["Soup"]),
        listed(2, "Banana bread", json!("2026-11-02T18:00:00+00:00"), &["Baking"]),
        listed(3, "apple pie", json!(null), &["Baking", "Dessert"]),
        listed(4, "Fish tacos", json!("2026-12-20T19:30:00+00:00"), &[]),
        {"recipe_id": "no-uuid", "name": "Odd one", "last_made": null, "categories": []},
    ]);
    reply(
        &fake,
        "mealie.get_recipes",
        json!({"recipes": {"items": items, "total": 7}}),
    );
    let (_task, handler) = handler(&fake);

    let (frame, result) = handler(RequestKind::Cookbook { etag: None }).await;
    assert_eq!(result, RequestResult::Done);
    let frame = frame.unwrap();
    let book = cookbook(&frame);
    let names: Vec<&str> = book.recipes.iter().map(|r| r.name).collect();
    assert_eq!(
        names,
        ["Fish tacos", "Banana bread", "apple pie", "Lentil soup"]
    );
    let categories: Vec<&str> = book.categories.iter().map(|c| c.0).collect();
    assert_eq!(categories, ["Baking", "Dessert", "Soup"]);
    let bits: Vec<u32> = book.recipes.iter().map(|r| r.categories).collect();
    assert_eq!(bits, [0, 0b001, 0b011, 0b100]);
    // Two that Mealie did not list, and the one whose id the wire cannot carry.
    assert_eq!(book.more, 3);
    let seen = fake.seen.lock().unwrap().clone();
    let call = seen.iter().find(|m| m["type"] == "call_service").unwrap();
    assert_eq!(call["service_data"]["config_entry_id"], "e1");
    assert_eq!(call["service_data"]["result_limit"], 1000);

    let held = Some(book.etag);
    let current = handler(RequestKind::Cookbook { etag: held }).await;
    assert_eq!(current, (None, RequestResult::Done));
}

#[tokio::test]
async fn a_home_with_no_mealie_or_a_refused_read_fails_the_request() {
    let fake = Fake::start(vec![Serve]).await;
    let (_task, handler) = handler(&fake);
    fake.set_reply(
        "mealie.get_recipes",
        Reply::Refuse("service_validation_error"),
    );
    let refused = handler(RequestKind::Cookbook { etag: None }).await;
    assert_eq!(refused, (None, RequestResult::Home));
    fake.set_reply("config_entries/get", Reply::Result(json!([])));
    let none = handler(RequestKind::Cookbook { etag: None }).await;
    assert_eq!(none, (None, RequestResult::Home));
}
