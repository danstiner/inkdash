//! The cook widget's reads, end to end: a device over a socket asks, a fake Home Assistant
//! answers for Mealie with invented fixtures, and the bulk message arrives before `Done`.

mod fake_ha;
mod fixtures;

use std::sync::Arc;
use std::time::Duration;

use addon::actions::{Actions, READ_WITHIN};
use addon::cook;
use addon::server::{Encoded, Server, Timing, token_matches};
use fake_ha::{Behaviour::Serve, Fake, Reply};
use futures_util::{SinkExt, StreamExt};
use jiff::civil::date;
use protocol::cooking::RecipeId;
use protocol::{
    Act, ActResult, Action, CURRENT, Context, FromDevice, Hello, Read, Secret, TimeZone, ToDevice,
    UtcMillis, decode, encode,
};
use serde_json::{Value, json};
use tokio::io::{DuplexStream, duplex};
use tokio::sync::watch;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::http::Request;
use tokio_tungstenite::{WebSocketStream, client_async};

const TOKEN: &str = "invented-token-0123456789abcdef0123456789";
const TIMING: Timing = Timing {
    heartbeat_every: Duration::from_secs(600),
    quiet_limit: Duration::from_secs(1800),
    upgrade_within: Duration::from_secs(10),
};
const SOUP: &str = "00000000-0000-4000-8000-000000000001";
const SOUP_ID: RecipeId = RecipeId([0, 0, 0, 0, 0, 0, 0x40, 0, 0x80, 0, 0, 0, 0, 0, 0, 1]);

type Device = WebSocketStream<DuplexStream>;

/// What a device was sent, in order, ahead of and including the answer.
#[derive(Debug, PartialEq)]
enum Heard {
    Cookbook { rev: u32 },
    Recipe { rev: u32 },
    Acted(ActResult),
}

fn result(response: Value) -> Reply {
    Reply::Result(json!({"context": {"id": "invented"}, "response": response}))
}

/// A fake Home Assistant with a loaded Mealie entry, one recipe and a plan with it.
async fn kitchen() -> Fake {
    let fake = Fake::start(vec![Serve]).await;
    let entries = json!([{"entry_id": "entry-1", "domain": "mealie", "state": "loaded"}]);
    fake.set_reply("config_entries/get", Reply::Result(entries));
    fake.set_reply(
        "mealie.get_mealplan",
        result(json!({"mealplan": [
            {"mealplan_date": "2026-12-21", "entry_type": "dinner", "title": "", "description": "",
             "recipe": {"recipe_id": SOUP, "name": "Soup"}},
        ]})),
    );
    fake.set_reply(
        "mealie.get_recipes",
        result(json!({"recipes": {"items": [
            {"recipe_id": SOUP, "name": "Soup", "categories": [], "tags": []},
        ]}})),
    );
    fake.set_reply(
        "mealie.get_recipe",
        result(json!({"recipe": {
            "recipe_id": SOUP, "name": "Soup", "recipe_servings": 4.0,
            "recipe_yield_quantity": 0.0, "recipe_yield": "", "total_time_seconds": 1800,
            "ingredients": [
                {"quantity": 2.0, "note": "", "title": null, "display": "2 onions",
                 "unit": null, "food": {"name": "onion"}},
            ],
            "instructions": [
                {"text": "Chop.", "title": null, "duration_seconds": null},
                {"text": "Simmer.", "title": null, "duration_seconds": 900},
            ],
        }})),
    );
    fake
}

/// A device connected to the add-on's server, whose reads go to `fake`.
async fn device(fake: &Fake) -> Device {
    let (client, queue) = addon::ha::call::channel();
    let url = fake.url.clone();
    tokio::spawn(async move {
        let (home, _) = watch::channel(Default::default());
        let (states, _) = watch::channel(Default::default());
        addon::ha::run(
            &url,
            Secret::new(TOKEN),
            home,
            states,
            Vec::new(),
            None,
            None,
            Some(queue),
        )
        .await
    });
    let actions = cook::reads(Actions::new(false), client, || Some(date(2026, 12, 21)));
    connect(actions).await
}

async fn connect(actions: Actions) -> Device {
    fn allow(_: &Hello, token: &Secret) -> bool {
        token_matches(&Secret::new(TOKEN), token)
    }
    fn context() -> Context {
        Context {
            now: UtcMillis(7),
            tz: TimeZone {
                offset_s: 0,
                next: None,
            },
        }
    }
    let (states, rx) = watch::channel::<Encoded>(None);
    tokio::spawn(async move {
        let _states = states;
        std::future::pending::<()>().await
    });
    let server = Server::new(
        allow as fn(&Hello, &Secret) -> bool,
        rx,
        context as fn() -> Context,
        TIMING,
    )
    .actions(actions);
    let server = Arc::new(server);
    let (near, far) = duplex(256 * 1024);
    tokio::spawn(async move { server.handle(far).await });
    let hello = Hello {
        protocol: CURRENT,
        device: "inkdash-a1b2c3".into(),
        firmware: "0.0.0".into(),
    };
    let mut request = Request::builder()
        .uri("ws://house/live")
        .header("Host", "house")
        .header("Connection", "Upgrade")
        .header("Upgrade", "websocket")
        .header("Sec-WebSocket-Version", "13")
        .header(
            "Sec-WebSocket-Key",
            tokio_tungstenite::tungstenite::handshake::client::generate_key(),
        )
        .header("Authorization", format!("Bearer {TOKEN}"));
    for (name, value) in hello.headers() {
        request = request.header(name, value);
    }
    client_async(request.body(()).unwrap(), near)
        .await
        .expect("upgrade")
        .0
}

/// Asks, and returns what the device hears up to and including the answer.
async fn ask(ws: &mut Device, action: Action) -> Vec<Heard> {
    let frame = encode(&FromDevice::Act(Act { seq: 1, action }));
    ws.send(Message::Binary(frame.into())).await.unwrap();
    let mut heard = Vec::new();
    loop {
        let Message::Binary(bytes) = ws.next().await.expect("open").expect("frame") else {
            continue;
        };
        match decode::<ToDevice>(&bytes) {
            Ok(Read::Message(ToDevice::Cookbook(c))) => heard.push(Heard::Cookbook { rev: c.rev }),
            Ok(Read::Message(ToDevice::Recipe(r))) => heard.push(Heard::Recipe { rev: r.rev }),
            Ok(Read::Message(ToDevice::Acted(a))) => {
                heard.push(Heard::Acted(a.result));
                return heard;
            }
            _ => {}
        }
    }
}

fn cookbook(held: Option<u32>) -> Action {
    Action::Cookbook { held }
}

fn recipe(held: Option<u32>) -> Action {
    Action::Recipe { id: SOUP_ID, held }
}

/// The rev of the one bulk message in `heard`.
fn rev(heard: &[Heard]) -> u32 {
    match heard {
        [
            Heard::Cookbook { rev } | Heard::Recipe { rev },
            Heard::Acted(ActResult::Done),
        ] => *rev,
        other => panic!("not a bulk message and Done: {other:?}"),
    }
}

#[tokio::test]
async fn the_cookbook_and_a_recipe_arrive_before_done() {
    let fake = kitchen().await;
    let mut ws = device(&fake).await;
    let heard = ask(&mut ws, cookbook(None)).await;
    assert!(matches!(
        heard[..],
        [Heard::Cookbook { .. }, Heard::Acted(ActResult::Done)]
    ));
    let heard = ask(&mut ws, recipe(None)).await;
    assert!(matches!(
        heard[..],
        [Heard::Recipe { .. }, Heard::Acted(ActResult::Done)]
    ));
    let seen = fake.seen.lock().unwrap();
    let asked = |service: &str| {
        seen.iter()
            .find(|m| m["type"] == "call_service" && m["service"] == service)
            .unwrap_or_else(|| panic!("{service} was not asked"))
            .clone()
    };
    assert_eq!(
        asked("get_mealplan")["service_data"]["start_date"],
        "2026-12-21"
    );
    assert_eq!(
        asked("get_mealplan")["service_data"]["end_date"],
        "2026-12-22"
    );
    assert_eq!(
        asked("get_recipes")["service_data"]["config_entry_id"],
        "entry-1"
    );
    assert_eq!(asked("get_recipe")["service_data"]["recipe_id"], SOUP);
}

#[tokio::test]
async fn a_held_rev_that_matches_answers_done_with_no_bulk_and_a_changed_one_sends_it() {
    let fake = kitchen().await;
    let mut ws = device(&fake).await;
    let current = rev(&ask(&mut ws, cookbook(None)).await);
    assert_eq!(
        ask(&mut ws, cookbook(Some(current))).await,
        [Heard::Acted(ActResult::Done)]
    );
    let changed = ask(&mut ws, cookbook(Some(current ^ 1))).await;
    assert_eq!(rev(&changed), current);

    let current = rev(&ask(&mut ws, recipe(None)).await);
    assert_eq!(
        ask(&mut ws, recipe(Some(current))).await,
        [Heard::Acted(ActResult::Done)]
    );
    let changed = ask(&mut ws, recipe(Some(current ^ 1))).await;
    assert_eq!(rev(&changed), current);
}

#[tokio::test]
async fn a_slow_mealie_times_out_with_no_bulk() {
    let fake = kitchen().await;
    let mut ws = device(&fake).await;
    // Signed in and working before the clock is stopped.
    rev(&ask(&mut ws, cookbook(None)).await);
    fake.set_reply("mealie.get_recipes", Reply::Silence);
    tokio::time::pause();
    let start = tokio::time::Instant::now();
    let heard = ask(&mut ws, cookbook(None)).await;
    assert_eq!(heard, [Heard::Acted(ActResult::TimedOut)]);
    let waited = start.elapsed();
    assert!(
        (READ_WITHIN..READ_WITHIN + Duration::from_secs(1)).contains(&waited),
        "{waited:?}"
    );
}

#[tokio::test]
async fn no_loaded_mealie_entry_and_a_refusal_answer_home_with_no_bulk() {
    let fake = kitchen().await;
    let mut ws = device(&fake).await;
    let not_loaded = json!([{"entry_id": "entry-1", "domain": "mealie", "state": "not_loaded"}]);
    fake.set_reply("config_entries/get", Reply::Result(not_loaded));
    assert_eq!(
        ask(&mut ws, cookbook(None)).await,
        [Heard::Acted(ActResult::Home)]
    );
    let entries = json!([{"entry_id": "entry-1", "domain": "mealie", "state": "loaded"}]);
    fake.set_reply("config_entries/get", Reply::Result(entries));
    fake.set_reply("mealie.get_recipe", Reply::Refuse("not_found"));
    assert_eq!(
        ask(&mut ws, recipe(None)).await,
        [Heard::Acted(ActResult::Home)]
    );
}

#[tokio::test]
async fn a_photo_has_no_handler_yet() {
    let fake = kitchen().await;
    let mut ws = device(&fake).await;
    let photo = Action::Photo {
        id: SOUP_ID,
        rev: 1,
    };
    assert_eq!(
        ask(&mut ws, photo).await,
        [Heard::Acted(ActResult::Unknown)]
    );
}

#[tokio::test]
async fn a_read_before_the_home_zone_is_known_answers_home_with_no_bulk() {
    let fake = kitchen().await;
    let (client, _queue) = addon::ha::call::channel();
    let actions = cook::reads(Actions::new(false), client, || None);
    let mut ws = connect(actions).await;
    assert_eq!(
        ask(&mut ws, cookbook(None)).await,
        [Heard::Acted(ActResult::Home)]
    );
    assert!(
        fake.seen
            .lock()
            .unwrap()
            .iter()
            .all(|m| m["service"] != "get_mealplan")
    );
}
