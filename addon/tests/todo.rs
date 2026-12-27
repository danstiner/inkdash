//! The to-do list of a Home Assistant home, against a fake one that answers as the `todo`
//! services do, with invented items.

mod fake_ha;
mod fixtures;

use addon::ha::call::Client;
use addon::ha::{Fatal, Home, run};
use addon::todo::{self, Item};
use fake_ha::{Behaviour::Serve, Fake, Reply};
use protocol::Secret;
use serde_json::json;
use tokio::sync::watch;
use tokio::task::JoinHandle;

const LIST: &str = "todo.example";

/// A client whose Home Assistant is `fake`.
fn client(fake: &Fake) -> (JoinHandle<Fatal>, Client) {
    let (client, calls) = addon::ha::call::channel();
    let (home, _) = watch::channel(Home::default());
    let (states, _) = watch::channel(Default::default());
    let url = fake.url.clone();
    let task = tokio::spawn(async move {
        let token = Secret::new("invented-token-0123456789abcdef0123456789");
        run(&url, token, home, states, Vec::new(), None, None, calls).await
    });
    (task, client)
}

#[tokio::test]
async fn the_list_is_read_with_its_done_items() {
    let fake = Fake::start(vec![Serve]).await;
    let items = json!([
        {"summary": "Put the bins out", "uid": "u1", "status": "needs_action", "due": "2026-12-29"},
        {"summary": "Post the parcel", "uid": "u2", "status": "completed"},
    ]);
    let result = json!({"context": {"id": "invented"}, "response": {LIST: {"items": items}}});
    fake.set_reply("todo.get_items", Reply::Result(result));
    let (_task, client) = client(&fake);

    let read = todo::read(&client, LIST).await.unwrap();
    let item = |uid: &str, title: &str, done, due: Option<&str>| Item {
        uid: uid.into(),
        title: title.into(),
        done,
        due: due.map(Into::into),
    };
    assert_eq!(
        read,
        [
            item("u1", "Put the bins out", false, Some("2026-12-29")),
            item("u2", "Post the parcel", true, None),
        ]
    );
    let seen = fake.seen.lock().unwrap();
    let asked = seen.iter().find(|m| m["service"] == "get_items").unwrap();
    assert_eq!(
        asked["service_data"],
        json!({"entity_id": LIST, "status": ["needs_action", "completed"]})
    );
    assert_eq!(asked["return_response"], true);
}
