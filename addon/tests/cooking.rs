//! The requests of a Home Assistant home, against a fake one that answers as the Mealie
//! integration does, with invented recipes, and takes a to-do change and a timer list's
//! actions.

mod fake_ha;
mod fixtures;

use addon::ha::call::Client;
use addon::ha::{Fatal, Home, run};
use addon::requests::{self, Handler, TodoWrites};
use addon::todo;
use fake_ha::{Behaviour::Serve, Fake, Reply};
use protocol::cooking::{Cookbook, RecipeId};
use protocol::{Read, RequestKind, RequestResult, Secret, ShortName, ToDevice, decode};
use serde_json::{Value, json};
use tokio::sync::watch;
use tokio::task::JoinHandle;

/// A handler whose Home Assistant is `fake`, with one loaded Mealie entry.
fn handler(fake: &Fake) -> (JoinHandle<Fatal>, Handler) {
    handler_with(fake, None)
}

fn handler_with(fake: &Fake, todo: Option<TodoWrites>) -> (JoinHandle<Fatal>, Handler) {
    let (task, client) = client(fake);
    (
        task,
        requests::home_assistant(client, todo, None, None, None),
    )
}

/// A client whose Home Assistant is `fake`, with one loaded Mealie entry.
fn client(fake: &Fake) -> (JoinHandle<Fatal>, Client) {
    let entries = json!([{"entry_id": "e1", "domain": "mealie", "state": "loaded"}]);
    fake.set_reply("config_entries/get", Reply::Result(entries));
    let (client, calls) = addon::ha::call::channel();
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
            None,
            calls,
        )
        .await
    });
    (task, client)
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

#[tokio::test]
async fn a_recipe_is_read_by_its_id_and_shaped_for_the_page() {
    let fake = Fake::start(vec![Serve]).await;
    let long = format!(
        "Stir for 20 minutes. {} Rest 5 minutes.",
        "Keep stirring. ".repeat(30)
    );
    let recipe = json!({
        "recipe_id": id(9), "name": "Mushroom risotto",
        "recipe_servings": 4.0, "recipe_yield_quantity": 0.0, "recipe_yield": null,
        "prep_time_seconds": 1200, "perform_time_seconds": 3600, "total_time_seconds": 4800,
        "ingredients": [
            {"title": "Base", "quantity": 1.5, "unit": {"name": "cup"}, "food": {"name": "rice"},
             "note": "rinsed", "display": "1 1/2 cup rice, rinsed"},
            {"title": null, "quantity": 0.0, "unit": null, "food": null,
             "note": "a pinch of salt", "display": "a pinch of salt"},
            {"title": null, "quantity": 1.0, "unit": null, "food": null, "note": "",
             "display": "1 Stock", "referenced_recipe": {"name": "Stock"}},
            {"title": null, "quantity": 0.0, "unit": null, "food": null, "note": null,
             "display": null},
        ],
        "instructions": [
            {"title": "Prep", "text": "Chop the mushrooms.", "duration_seconds": null},
            {"title": null, "text": long, "duration_seconds": 1200},
            {"title": null, "text": "Rest.", "duration_seconds": 0},
        ],
    });
    reply(&fake, "mealie.get_recipe", json!({ "recipe": recipe }));
    let (_task, handler) = handler(&fake);
    let asked = RecipeId([9; 16]);

    let request = RequestKind::Recipe {
        id: asked,
        etag: None,
    };
    let (frame, result) = handler(request).await;
    assert_eq!(result, RequestResult::Done);
    let frame = frame.unwrap();
    let Ok(Read::Message(ToDevice::Recipe(recipe))) = decode::<ToDevice>(&frame) else {
        panic!("not a recipe");
    };
    assert_eq!(recipe.id, asked);
    assert_eq!(recipe.name, "Mushroom risotto");
    assert_eq!((recipe.yields, recipe.yield_text), (4.0, ""));
    let times = "Prep 20 min \u{b7} Cook 1 h \u{b7} Total 1 h 20 min";
    assert_eq!(recipe.times, times);
    let rows: Vec<_> = recipe.ingredients.iter().collect();
    let shown: Vec<(bool, f32, &str, &str)> = rows
        .iter()
        .map(|r| (r.heading, r.amount, r.unit, r.text))
        .collect();
    assert_eq!(
        shown,
        [
            (true, 0.0, "", "Base"),
            (false, 1.5, "cup", "rice, rinsed"),
            (false, 0.0, "", "a pinch of salt"),
            (false, 1.0, "", "Stock"),
        ]
    );
    let steps: Vec<_> = recipe.steps.iter().collect();
    let timers = |n: usize| steps[n].durations.iter().collect::<Vec<u32>>();
    let kinds: Vec<(bool, bool)> = steps.iter().map(|s| (s.heading, s.continues)).collect();
    assert_eq!(
        kinds,
        [
            (true, false),
            (false, false),
            (false, false),
            (false, true),
            (false, false)
        ]
    );
    assert_eq!(steps[1].text, "Chop the mushrooms.");
    // The long step is cut after a sentence. Its own timer and the times its text names, each
    // once, are under its last part.
    assert!(steps[2].text.starts_with("Stir for 20") && steps[2].text.ends_with("stirring."));
    assert!(steps[3].text.starts_with("Keep stirring."));
    assert_eq!((timers(2), timers(3)), (vec![], vec![1200, 300]));
    // No time is no timer.
    assert_eq!((steps[4].text, timers(4)), ("Rest.", vec![]));
    assert_eq!(recipe.more, 0);
    let seen = fake.seen.lock().unwrap().clone();
    let call = seen.iter().find(|m| m["type"] == "call_service").unwrap();
    assert_eq!(
        call["service_data"]["recipe_id"],
        "09090909-0909-0909-0909-090909090909"
    );

    let held = RequestKind::Recipe {
        id: asked,
        etag: Some(recipe.etag),
    };
    assert_eq!(handler(held).await, (None, RequestResult::Done));
}

#[tokio::test]
async fn a_recipe_names_its_photo_which_is_read_from_mealie_when_asked_for() {
    use std::io::{Cursor, Read as _, Write as _};

    let fake = Fake::start(vec![Serve]).await;
    let recipe = json!({
        "recipe_id": id(9), "name": "Soup", "image": "aB3x", "ingredients": [], "instructions": [],
    });
    reply(&fake, "mealie.get_recipe", json!({ "recipe": recipe }));
    // A Mealie that answers one request, with a picture twice as tall as it is wide.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let mealie = std::thread::spawn(move || {
        let mut png = Vec::new();
        image::GrayImage::new(100, 200)
            .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let (mut stream, _) = listener.accept().unwrap();
        let mut asked = [0; 1024];
        let n = stream.read(&mut asked).unwrap();
        let head = format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n", png.len());
        stream.write_all(head.as_bytes()).unwrap();
        stream.write_all(&png).unwrap();
        String::from_utf8_lossy(&asked[..n]).into_owned()
    });
    let (_task, client) = client(&fake);
    let photos = requests::Photos::default();
    let handler = requests::home_assistant(client, None, None, None, Some(photos.clone()));
    let handler = requests::with_photos(handler, photos, url.into());

    let request = RequestKind::Recipe {
        id: RecipeId([9; 16]),
        etag: None,
    };
    let frame = handler(request).await.0.unwrap();
    let Ok(Read::Message(ToDevice::Recipe(recipe))) = decode::<ToDevice>(&frame) else {
        panic!("not a recipe");
    };
    let id = recipe.photo.expect("the recipe names a photo");

    let (frame, result) = handler(RequestKind::Picture { id }).await;
    assert_eq!(result, RequestResult::Done);
    let frame = frame.unwrap();
    let Ok(Read::Message(ToDevice::Picture(picture))) = decode::<ToDevice>(&frame) else {
        panic!("not a picture");
    };
    // As wide as the page's column, its foot cut to the rows a message holds.
    assert_eq!((picture.id, picture.width, picture.height), (id, 552, 712));
    let asked = mealie.join().unwrap();
    let path = "/api/media/recipes/09090909-0909-0909-0909-090909090909/images/min-original.webp";
    assert!(asked.starts_with(&format!("GET {path} ")), "{asked}");
}

#[tokio::test]
async fn a_to_do_request_updates_the_item_and_is_done_once_the_state_follows() {
    let fake = Fake::start(vec![Serve]).await;
    let item = |uid: &str, done| todo::Item {
        uid: uid.into(),
        title: "Invented".into(),
        done,
        due: None,
    };
    let (_items, items) = watch::channel(Some(vec![item("a", false), item("b", true)]));
    let (state_tx, state) = watch::channel(None);
    let writes = TodoWrites {
        entity: "todo.invented".into(),
        items,
        state,
    };
    let (_task, handler) = handler_with(&fake, Some(writes));
    let set = |uid: &str, done| {
        let id = todo::id(uid);
        handler(RequestKind::SetTodo { id, done })
    };

    // An item that has left the list, and one already as asked, make no call.
    assert_eq!(set("gone", true).await.1, RequestResult::Changed);
    assert_eq!(set("b", true).await.1, RequestResult::Done);

    let mut request = tokio::spawn(set("a", true));
    let call = loop {
        let seen = fake.seen.lock().unwrap().clone();
        if let Some(call) = seen.iter().find(|m| m["type"] == "call_service") {
            break call.clone();
        }
        tokio::task::yield_now().await;
    };
    assert_eq!(call["domain"], "todo");
    assert_eq!(call["service"], "update_item");
    let data = json!({"entity_id": "todo.invented", "item": "a", "status": "completed"});
    assert_eq!(call["service_data"], data);
    // Home Assistant refuses a request for the response of a service that has none.
    assert_eq!(call["return_response"], Value::Null);

    let waited = tokio::time::timeout(std::time::Duration::from_millis(100), &mut request);
    assert!(waited.await.is_err(), "done before the state followed");
    state_tx.send(Some([0u8][..].into())).unwrap();
    assert_eq!(request.await.unwrap().1, RequestResult::Done);
}

/// A switch's state as Home Assistant sends it, for an invented entity.
fn switched(states: &watch::Sender<addon::ha::states::States>, entity: &str, state: &str) {
    let event = json!({"a": {entity: {"s": state, "a": {"friendly_name": "Invented"}, "lc": 0.0}}});
    states.send_modify(|s| drop(s.apply(&event)));
}

#[tokio::test]
async fn a_switch_request_calls_its_service_and_is_done_once_the_state_follows() {
    use addon::switches::{self, Writes};
    use addon::widgets::Widgets;
    use protocol::Action;
    let fake = Fake::start(vec![Serve]).await;
    let switches = ["light.invented", "vacuum.invented"];
    let widgets = json!([{}, {}, {}, {}, {}, {}, {"widget": "actions", "switches": switches}]);
    let widgets = Widgets::read(Some(&widgets)).unwrap();
    let options: std::sync::Arc<[_]> = widgets.switches().into();
    let (states_tx, states) = watch::channel(Default::default());
    let (shown_tx, mut shown) = watch::channel(Vec::new());
    let (state_tx, state) = watch::channel(None);
    let _following = tokio::spawn(switches::follow(options.clone(), states, shown_tx));
    let writes = Writes {
        options,
        shown: shown.clone(),
        state,
    };
    let (_task, client) = client(&fake);
    let handler = requests::home_assistant(client, None, Some(writes), None, None);
    // The widget's switches as a state would have them: each one's id and whether it is on.
    let buttons = |shown: &switches::Followed| {
        let shown = shown.borrow().clone();
        let widgets = switches::actions(&widgets.fixed, &shown);
        let switches = widgets[0].1.iter().map(|action| match action {
            Action::Switch(switch) => (switch.id, switch.on),
            other => panic!("not a switch: {other:?}"),
        });
        switches.collect::<Vec<_>>()
    };
    switched(&states_tx, "light.invented", "on");
    switched(&states_tx, "vacuum.invented", "docked");
    shown.wait_for(|shown| shown.len() == 2).await.unwrap();
    let [(light, true), (vacuum, false)] = buttons(&shown)[..] else {
        panic!("not a light that is on and a vacuum that is not");
    };

    // A switch already as asked, and one that is none of the widgets', make no call.
    let set = |id, on| handler(RequestKind::SetSwitch { id, on });
    assert_eq!(set(light, true).await.1, RequestResult::Done);
    assert_eq!(set(7, true).await.1, RequestResult::Changed);

    let mut request = tokio::spawn(set(vacuum, true));
    let call = loop {
        let seen = fake.seen.lock().unwrap().clone();
        if let Some(call) = seen.iter().find(|m| m["type"] == "call_service") {
            break call.clone();
        }
        tokio::task::yield_now().await;
    };
    assert_eq!(call["domain"], "vacuum");
    assert_eq!(call["service"], "start");
    assert_eq!(
        call["service_data"],
        json!({"entity_id": "vacuum.invented"})
    );
    let waited = tokio::time::timeout(std::time::Duration::from_millis(100), &mut request);
    assert!(waited.await.is_err(), "done before the state followed");
    // The vacuum says it cleans, and the state made from that is written.
    switched(&states_tx, "vacuum.invented", "cleaning");
    shown.changed().await.unwrap();
    assert_eq!(buttons(&shown)[1], (vacuum, true));
    state_tx.send(Some([0u8][..].into())).unwrap();
    assert_eq!(request.await.unwrap().1, RequestResult::Done);

    // A switch stays as it was while its entity is unavailable, and when Home Assistant goes
    // away and its states with it.
    switched(&states_tx, "vacuum.invented", "unavailable");
    switched(&states_tx, "light.invented", "off");
    shown.changed().await.unwrap();
    assert_eq!(buttons(&shown), [(light, false), (vacuum, true)]);
    states_tx.send_modify(|s| s.clear());
    switched(&states_tx, "light.invented", "on");
    shown.changed().await.unwrap();
    assert_eq!(buttons(&shown), [(light, true), (vacuum, true)]);
}

#[tokio::test]
async fn a_timer_request_does_its_action_on_the_timer_list_before_the_timers_change() {
    use protocol::{TimerState, UtcSeconds};
    let fake = Fake::start(vec![Serve]).await;
    let entity = "timer_list.invented";
    reply(
        &fake,
        "timer_list.create_timer",
        json!({entity: {"timer_id": "t1"}}),
    );
    let (_task, client) = client(&fake);
    let list = addon::timers::Remote {
        client,
        entity: entity.into(),
        reread: Default::default(),
    };
    let timers = watch::Sender::default();
    let now = UtcSeconds(1000);
    let within = std::time::Duration::from_secs(5);
    let ask = |kind| addon::timers::apply_on(&timers, &list, kind, now, within);
    // The data of the last call of `service`.
    let sent = |service: &str| {
        let seen = fake.seen.lock().unwrap();
        let call = seen.iter().rev().find(|m| m["service"] == service);
        call.map(|m| m["service_data"].clone())
    };
    let state = || timers.borrow().shown(now).first().map(|t| t.state);

    let start = RequestKind::StartTimer {
        key: 7,
        step: 2,
        seconds: 600,
        recipe: ShortName::cut("Mushroom risotto"),
    };
    assert_eq!(ask(start).await, Some(RequestResult::Done));
    let name = "Step 2 \u{b7} Mushroom risotto";
    let created = json!({"entity_id": entity, "duration": {"seconds": 600}, "name": name});
    assert_eq!(sent("create_timer"), Some(created));
    let named = json!({"entity_id": entity, "timer_id": "t1"});
    assert_eq!(
        ask(RequestKind::Pause { id: 1 }).await,
        Some(RequestResult::Done)
    );
    assert_eq!(sent("pause_timer"), Some(named.clone()));
    assert_eq!(state(), Some(TimerState::Paused { left_s: 600 }));

    // A refusal leaves the timer as it was.
    fake.set_reply("timer_list.unpause_timer", Reply::Refuse("invented"));
    assert_eq!(
        ask(RequestKind::Resume { id: 1 }).await,
        Some(RequestResult::Home)
    );
    assert_eq!(state(), Some(TimerState::Paused { left_s: 600 }));

    // A timer that has not finished is cancelled, and a request that changes nothing asks
    // nothing of Home Assistant.
    assert_eq!(
        ask(RequestKind::Dismiss { id: 1 }).await,
        Some(RequestResult::Done)
    );
    assert_eq!((sent("cancel_timer"), state()), (Some(named), None));
    assert_eq!(
        ask(RequestKind::Dismiss { id: 1 }).await,
        Some(RequestResult::Done)
    );
    assert_eq!(sent("remove_timer"), None);
}
