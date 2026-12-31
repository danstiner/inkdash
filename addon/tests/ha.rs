mod fake_ha;
mod fixtures;

use std::time::Duration;

use addon::ha::call::{CallError, Client};
use addon::ha::forecast::Period;
use addon::ha::states::{EntityId, States};
use addon::ha::{Fatal, Home, Weather, run};
use addon::weather::figures::FigureOption;
use fake_ha::{Behaviour::*, Fake, Reply};
use protocol::weather::Condition::{self, ClearNight, PartlyCloudy, Snowy};
use protocol::{Secret, UtcMillis};
use serde_json::json;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::sleep;

const TOKEN: &str = "invented-token-0123456789abcdef0123456789";

fn start(fake: &Fake) -> (JoinHandle<Fatal>, watch::Receiver<Home>) {
    start_wanting(fake, Vec::new())
}

fn start_wanting(fake: &Fake, wanted: Vec<EntityId>) -> (JoinHandle<Fatal>, watch::Receiver<Home>) {
    let (tx, rx) = watch::channel(Home::default());
    let (states, _) = watch::channel(States::default());
    let url = fake.url.clone();
    let task = tokio::spawn(async move {
        run(
            &url,
            Secret::new(TOKEN),
            tx,
            states,
            wanted,
            None,
            None,
            None,
            addon::ha::call::channel().1,
        )
        .await
    });
    (task, rx)
}

async fn zone_is(rx: &mut watch::Receiver<Home>, zone: &str) {
    let wait = rx.wait_for(|h| h.time_zone.as_deref() == Some(zone));
    bounded("the time zone", wait).await.unwrap();
}

/// A wait that is not met in 10 s of real time is a failure, not a hang. The bound is a thread's
/// sleep, as a paused clock would skip a timer while the runtime waits on a socket.
async fn bounded<T>(what: &str, wait: impl Future<Output = T>) -> T {
    let (late, expired) = tokio::sync::oneshot::channel::<()>();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(10));
        let _ = late.send(());
    });
    tokio::select! {
        got = wait => got,
        _ = expired => panic!("{what} never came"),
    }
}

/// What the task keeps: the latest forecast's periods, none when Home Assistant has none.
type Forecast = Option<Vec<Period>>;

/// The forecast, once `ok` holds for it.
async fn forecast_is(
    rx: &mut watch::Receiver<Forecast>,
    ok: impl Fn(&Forecast) -> bool,
) -> Forecast {
    bounded("the awaited forecast", rx.wait_for(ok))
        .await
        .unwrap()
        .clone()
}

/// The forecast's periods, once it has some and `ok` holds for them.
async fn periods_are(
    rx: &mut watch::Receiver<Forecast>,
    ok: impl Fn(&[Period]) -> bool,
) -> Vec<Period> {
    let some = forecast_is(rx, |f| f.as_deref().is_some_and(&ok)).await;
    some.expect("waited for periods")
}

/// Polling is instant: the paused clock jumps ahead while the runtime idles.
async fn until_connects(fake: &Fake, n: usize) {
    let wait = async {
        while fake.connects.lock().unwrap().len() < n {
            sleep(Duration::from_millis(100)).await;
        }
    };
    bounded("the connection", wait).await;
}

#[tokio::test]
async fn sign_in_then_the_config_gives_the_time_zone() {
    let fake = Fake::start(vec![Serve]).await;
    let (_task, mut home) = start(&fake);
    zone_is(&mut home, "Europe/Berlin").await;
    assert!(home.borrow().connected);
    assert_eq!(home.borrow().language.as_deref(), Some("de"));
    // The zone comes with the answer to the second message; the third may still be on its way.
    let third = async {
        while fake.seen.lock().unwrap().len() < 3 {
            sleep(Duration::from_millis(10)).await;
        }
    };
    bounded("the subscription", third).await;
    let seen = fake.seen.lock().unwrap();
    assert!(seen[0]["access_token"] == TOKEN, "the token was not sent");
    let ids: Vec<_> = seen.iter().map(|m| m["id"].as_u64()).collect();
    assert_eq!(ids, [None, Some(1), Some(2)]);
    drop(seen);
    assert_eq!(
        fake.seen_types(),
        ["auth", "get_config", "subscribe_events"]
    );
}

#[tokio::test]
async fn a_refused_token_ends_it_for_good() {
    let fake = Fake::start(vec![Refuse]).await;
    let (task, home) = start(&fake);
    assert_eq!(task.await.unwrap(), Fatal::TokenRefused);
    assert!(!home.borrow().connected);
    assert_eq!(fake.connects.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_config_change_is_read_again() {
    let fake = Fake::start(vec![Serve]).await;
    let (_task, mut home) = start(&fake);
    zone_is(&mut home, "Europe/Berlin").await;
    fake.set_time_zone("America/New_York");
    fake.push_config_change();
    zone_is(&mut home, "America/New_York").await;
    let types = fake.seen_types();
    assert_eq!(types.iter().filter(|t| *t == "get_config").count(), 2);
}

#[tokio::test]
async fn only_reads_are_sent() {
    let fake = Fake::start(vec![Serve]).await;
    let (_task, mut home) = start_wanting(&fake, vec!["light.example_lamp".into()]);
    zone_is(&mut home, "Europe/Berlin").await;
    fake.set_time_zone("America/New_York");
    fake.push_config_change();
    zone_is(&mut home, "America/New_York").await;
    for t in fake.seen_types() {
        assert!(
            [
                "auth",
                "get_config",
                "subscribe_events",
                "subscribe_entities",
                "ping"
            ]
            .contains(&t.as_str()),
            "{t}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_dropped_socket_comes_back() {
    let fake = Fake::start(vec![Drop, Drop, Serve]).await;
    let (_task, mut home) = start(&fake);
    zone_is(&mut home, "Europe/Berlin").await;
    assert!(fake.connects.lock().unwrap().len() >= 3);
}

#[tokio::test(start_paused = true)]
async fn a_client_that_reads_no_config_keeps_backing_off() {
    let fake = Fake::start(vec![Fail]).await;
    let (_task, _home) = start(&fake);
    until_connects(&fake, 6).await;
    let at = fake.connects.lock().unwrap().clone();
    // 1 + 2 + 4 + 8 + 16 s; a reset on sign-in would give 5 s.
    assert!(at[5] - at[0] >= Duration::from_secs(31));
}

fn start_forecast(
    fake: &Fake,
) -> (
    JoinHandle<Fatal>,
    watch::Receiver<Home>,
    watch::Receiver<Forecast>,
) {
    start_forecast_wanting(fake, Vec::new())
}

fn start_forecast_wanting(
    fake: &Fake,
    wanted: Vec<EntityId>,
) -> (
    JoinHandle<Fatal>,
    watch::Receiver<Home>,
    watch::Receiver<Forecast>,
) {
    let (home, home_rx) = watch::channel(Home::default());
    let (states, _) = watch::channel(States::default());
    let (out, forecast_rx) = watch::channel(None);
    let weather = Weather {
        entity: "weather.example".into(),
        out,
        hours: watch::channel(None).0,
        retry_first: Duration::from_secs(1),
    };
    let url = fake.url.clone();
    let task = tokio::spawn(async move {
        run(
            &url,
            Secret::new(TOKEN),
            home,
            states,
            wanted,
            Some(weather),
            None,
            None,
            addon::ha::call::channel().1,
        )
        .await
    });
    (task, home_rx, forecast_rx)
}

async fn has_periods(rx: &mut watch::Receiver<Forecast>) -> Vec<Period> {
    periods_are(rx, |_| true).await
}

fn period(
    start: i64,
    daytime: bool,
    temperature: Option<i16>,
    condition: Option<Condition>,
) -> Period {
    Period {
        start: UtcMillis(start),
        daytime,
        temperature,
        chance: None,
        condition,
    }
}

#[tokio::test]
async fn the_twice_daily_forecast_is_subscribed_and_kept() {
    let fake = Fake::start(vec![Serve]).await;
    let (_task, _home, mut forecast) = start_forecast(&fake);
    let got = has_periods(&mut forecast).await;
    // The last item has no day/night flag, so it is skipped; the unknown word is none.
    assert_eq!(
        got,
        [
            period(1_797_080_400_000, true, Some(7), Some(PartlyCloudy)),
            period(1_797_123_600_000, false, Some(1), Some(ClearNight)),
            period(1_797_166_800_000, true, Some(6), None),
        ]
    );
    let seen = fake.seen.lock().unwrap();
    let subscribe = seen
        .iter()
        .find(|m| m["type"] == "weather/subscribe_forecast");
    let subscribe = subscribe.expect("no forecast subscription");
    assert_eq!(subscribe["entity_id"], "weather.example");
    assert_eq!(subscribe["forecast_type"], "twice_daily");
}

#[tokio::test]
async fn the_weather_entity_is_subscribed_once_wanted_or_not() {
    for wanted in [vec![], vec!["weather.example".into()]] {
        let fake = Fake::start(vec![Serve]).await;
        let (_task, _home, mut forecast) = start_forecast_wanting(&fake, wanted);
        has_periods(&mut forecast).await;
        let seen = fake.seen.lock().unwrap();
        let subscribe = seen.iter().find(|m| m["type"] == "subscribe_entities");
        let subscribe = subscribe.expect("no entities subscription");
        assert_eq!(subscribe["entity_ids"], json!(["weather.example"]));
    }
}

#[tokio::test]
async fn a_null_or_empty_forecast_means_none_and_a_new_one_replaces_it() {
    for fixture in ["forecast_null", "forecast_empty"] {
        let fake = Fake::start(vec![Serve]).await;
        let (_task, home, mut forecast) = start_forecast(&fake);
        has_periods(&mut forecast).await;
        // A changed forecast replaces the one held.
        fake.push_forecast("forecast_changed");
        periods_are(&mut forecast, |p| p.len() == 1).await;
        fake.push_forecast(fixture);
        forecast_is(&mut forecast, Option::is_none).await;
        fake.push_forecast("forecast_changed");
        let got = periods_are(&mut forecast, |p| p.len() == 1).await;
        assert_eq!(got[0].condition, Some(Snowy));
        // Had it dropped the socket, the new forecast could only come over a second connection.
        assert!(home.borrow().connected, "{fixture}");
        assert_eq!(fake.connects.lock().unwrap().len(), 1, "{fixture}");
    }
}

#[tokio::test]
async fn a_null_empty_or_missing_forecast_at_the_start_is_none() {
    // A missing entity is none as well, with no reconnect.
    for fixture in ["forecast_null", "forecast_empty", "forecast_not_found"] {
        let fake = Fake::start(vec![Serve]).await;
        fake.set_forecast(fixture);
        let (_task, mut home, forecast) = start_forecast(&fake);
        zone_is(&mut home, "Europe/Berlin").await;
        sleep(Duration::from_millis(300)).await;
        assert_eq!(*forecast.borrow(), None, "{fixture}");
        assert!(home.borrow().connected);
        assert_eq!(fake.connects.lock().unwrap().len(), 1);
    }
}

#[tokio::test]
async fn a_refused_subscription_is_tried_again_on_the_same_connection() {
    let fake = Fake::start(vec![Serve]).await;
    fake.set_forecast("forecast_not_found");
    let (_task, _home, mut forecast) = start_forecast(&fake);
    let wait = async {
        while fake.forecasts_asked("twice_daily") == 0 {
            sleep(Duration::from_millis(10)).await;
        }
    };
    bounded("the first subscription", wait).await;
    // The entity has come back, as after a restart of Home Assistant.
    fake.set_forecast("forecast_twice_daily");
    let got = has_periods(&mut forecast).await;
    assert_eq!(got.len(), 3);
    assert_eq!(fake.forecasts_asked("twice_daily"), 2);
    assert_eq!(fake.connects.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_reconnect_whose_subscription_is_refused_stays_without_a_forecast() {
    let fake = Fake::start(vec![Lose, Serve]).await;
    let (_task, _home, mut forecast) = start_forecast(&fake);
    has_periods(&mut forecast).await;
    // The next connection's subscription is refused.
    fake.set_forecast("forecast_not_found");
    forecast_is(&mut forecast, Option::is_none).await;
    until_connects(&fake, 2).await;
    assert_eq!(*forecast.borrow(), None);
}

#[tokio::test]
async fn a_dropped_connection_means_no_forecast_until_resubscribed() {
    // Every connection after the first is dropped, so none holds for as long as the test looks.
    let fake = Fake::start(vec![Lose, Drop]).await;
    let (_task, _home, mut forecast) = start_forecast(&fake);
    has_periods(&mut forecast).await;
    forecast_is(&mut forecast, Option::is_none).await;
    until_connects(&fake, 3).await;
    assert_eq!(*forecast.borrow(), None);
}

#[tokio::test]
async fn a_reconnect_subscribes_again_and_serves_the_new_forecast() {
    let fake = Fake::start(vec![Lose, Serve]).await;
    let (_task, _home, mut forecast) = start_forecast(&fake);
    has_periods(&mut forecast).await;
    fake.set_forecast("forecast_changed");
    until_connects(&fake, 2).await;
    let got = periods_are(&mut forecast, |p| p.len() == 1).await;
    assert_eq!(got[0].condition, Some(Snowy));
    assert_eq!(fake.forecasts_asked("twice_daily"), 2);
}

/// The page is made when a device asks, from the hours, the periods and the entity's unit as
/// the client has them. The fixtures' hours start at 14:00 UTC on 2026-12-12.
#[tokio::test]
async fn the_weather_page_is_made_from_what_the_client_has_when_it_is_asked_for() {
    use addon::requests::{self, PageSource};
    use protocol::{Read, RequestKind, RequestResult, ToDevice, UtcSeconds, decode};

    let fake = Fake::start(vec![Serve]).await;
    fake.set_entities("weather-added");
    let entity: EntityId = "weather.example".into();
    let (home, _home) = watch::channel(Home::default());
    let (states, states_rx) = watch::channel(States::default());
    let (out, periods) = watch::channel(None);
    let (hours_tx, hours) = watch::channel(None);
    let weather = Weather {
        entity: entity.clone(),
        out,
        hours: hours_tx,
        retry_first: Duration::from_secs(1),
    };
    let url = fake.url.clone();
    let calls = addon::ha::call::channel().1;
    let _task = tokio::spawn(async move {
        run(
            &url,
            Secret::new(TOKEN),
            home,
            states,
            Vec::new(),
            Some(weather),
            None,
            None,
            calls,
        )
        .await
    });
    let source = |hours| PageSource {
        entity: entity.clone(),
        hours,
        periods: periods.clone(),
        states: states_rx.clone(),
        zone: watch::channel(jiff::tz::TimeZone::UTC).1,
        now: || "2026-12-12T15:20:00Z".parse().unwrap(),
        figures: vec![FigureOption {
            entity: entity.clone(),
            attribute: Some("humidity".into()),
            label: "Humidity".into(),
            unit: Some("%".into()),
        }],
        flags: Vec::new(),
        alerts: Some("sensor.example_alerts".into()),
    };
    let none = requests::with_weather_page(requests::sample(), source(watch::channel(None).1));
    assert_eq!(
        none(RequestKind::WeatherPage).await,
        (None, RequestResult::Home)
    );

    let asked = requests::with_weather_page(requests::sample(), source(hours.clone()));
    let (mut hours, mut periods, mut states) = (hours, periods.clone(), states_rx.clone());
    let arrived = async {
        hours.wait_for(Option::is_some).await.unwrap();
        periods.wait_for(Option::is_some).await.unwrap();
        states.wait_for(|s| s.get(&entity).is_some()).await.unwrap();
    };
    tokio::time::timeout(WITHIN, arrived).await.unwrap();
    let (frame, result) = asked(RequestKind::WeatherPage).await;
    assert_eq!(result, RequestResult::Done);
    let frame = frame.unwrap();
    let Ok(Read::Message(ToDevice::WeatherPage(page))) = decode::<ToDevice>(&frame) else {
        panic!("not a page");
    };
    // 15:00, the hour in progress.
    assert_eq!(page.first_hour, UtcSeconds(1_797_087_600));
    assert_eq!(
        page.degrees.iter().collect::<Vec<_>>(),
        [4, 5, 6, 3, 4, 5, 6]
    );
    assert_eq!(page.freezing, 0);
    assert_eq!(page.days[0].night, Some(ClearNight));
    let figures: Vec<_> = page.figures.iter().map(|f| (f.label, f.value)).collect();
    assert_eq!(figures, [("Humidity", "61%")]);
    assert_eq!(page.alerts.len(), 0);

    // An alert that arrives later is on the next page asked for.
    fake.push_entities("alerts-added");
    let alerts: EntityId = "sensor.example_alerts".into();
    let arrived = states.wait_for(|s| s.get(&alerts).is_some());
    tokio::time::timeout(WITHIN, arrived)
        .await
        .unwrap()
        .unwrap();
    let (frame, _) = asked(RequestKind::WeatherPage).await;
    let frame = frame.unwrap();
    let Ok(Read::Message(ToDevice::WeatherPage(page))) = decode::<ToDevice>(&frame) else {
        panic!("not a page");
    };
    let alerts: Vec<_> = page.alerts.iter().map(|a| (a.name, a.text)).collect();
    assert_eq!(alerts, [("Invented Watch", "Something may happen.")]);
}

fn client(fake: &Fake) -> (JoinHandle<Fatal>, Client) {
    let (client, calls) = addon::ha::call::channel();
    let (home, _) = watch::channel(Home::default());
    let (states, _) = watch::channel(States::default());
    let url = fake.url.clone();
    let task = tokio::spawn(async move {
        run(
            &url,
            Secret::new(TOKEN),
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

const WITHIN: Duration = Duration::from_secs(5);

fn recipes() -> serde_json::Value {
    json!({"context": {"id": "invented"}, "response": {"recipes": []}})
}

#[tokio::test]
async fn a_service_call_returns_its_response_and_sends_the_data_asked_for() {
    let fake = Fake::start(vec![Serve]).await;
    fake.set_reply("mealie.get_recipes", Reply::Result(recipes()));
    let (_task, client) = client(&fake);
    let data = json!({"config_entry_id": "e1", "result_limit": 5});
    let answer = client.call_service("mealie", "get_recipes", data.clone(), WITHIN);
    assert_eq!(
        bounded("the answer", answer).await,
        Ok(json!({"recipes": []}))
    );
    let seen = fake.seen.lock().unwrap();
    let call = seen.iter().find(|m| m["type"] == "call_service").unwrap();
    assert_eq!(call["domain"], "mealie");
    assert_eq!(call["service"], "get_recipes");
    assert_eq!(call["service_data"], data);
    assert_eq!(call["return_response"], true);
}

#[tokio::test]
async fn a_refused_call_gives_the_code_and_a_silent_one_times_out_on_one_connection() {
    let fake = Fake::start(vec![Serve]).await;
    fake.set_reply("mealie.get_recipe", Reply::Refuse("not_found"));
    fake.set_reply("mealie.get_recipes", Reply::Silence);
    let (_task, client) = client(&fake);
    let refused = client.call_service("mealie", "get_recipe", json!({}), WITHIN);
    assert_eq!(
        bounded("the refusal", refused).await,
        Err(CallError::Refused("not_found".into()))
    );
    let silent = Duration::from_millis(300);
    let slow = client.call_service("mealie", "get_recipes", json!({}), silent);
    assert_eq!(bounded("the timeout", slow).await, Err(CallError::TimedOut));
    fake.set_reply("mealie.get_recipes", Reply::Result(recipes()));
    let next = client.call_service("mealie", "get_recipes", json!({}), WITHIN);
    assert!(bounded("the next answer", next).await.is_ok());
    assert_eq!(fake.connects.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_call_open_when_the_connection_drops_is_lost_and_the_next_one_is_answered() {
    let fake = Fake::start(vec![Serve]).await;
    fake.set_reply("mealie.get_recipes", Reply::Close);
    let (_task, client) = client(&fake);
    let lost = client.call_service("mealie", "get_recipes", json!({}), WITHIN);
    assert_eq!(bounded("the loss", lost).await, Err(CallError::Lost));
    fake.set_reply("mealie.get_recipes", Reply::Result(recipes()));
    // Made while the client reconnects: it waits for the connection, and is not made twice.
    let again = client.call_service("mealie", "get_recipes", json!({}), WITHIN);
    assert!(
        bounded("the answer after the reconnect", again)
            .await
            .is_ok()
    );
    let seen = fake.seen.lock().unwrap();
    let calls = seen.iter().filter(|m| m["type"] == "call_service");
    assert_eq!(calls.count(), 2);
}

#[tokio::test]
async fn a_call_that_timed_out_while_disconnected_is_never_sent() {
    let fake = Fake::start(vec![Drop, Serve]).await;
    fake.set_reply("mealie.get_recipes", Reply::Result(recipes()));
    let (_task, client) = client(&fake);
    let short = Duration::from_millis(200);
    let call = client.call_service("mealie", "get_recipes", json!({}), short);
    assert_eq!(bounded("the timeout", call).await, Err(CallError::TimedOut));
    // The client reconnects after its first wait of 1 s.
    sleep(Duration::from_millis(2500)).await;
    assert_eq!(fake.connects.lock().unwrap().len(), 2);
    assert!(!fake.seen_types().contains(&"call_service".to_string()));
}

#[tokio::test]
async fn the_config_entry_lookup_gives_the_first_loaded_entry_or_none() {
    let fake = Fake::start(vec![Serve]).await;
    let entries = json!([
        {"entry_id": "e0", "domain": "mealie", "state": "setup_error"},
        {"entry_id": "e1", "domain": "mealie", "state": "loaded"},
        {"entry_id": "e2", "domain": "mealie", "state": "loaded"},
    ]);
    fake.set_reply("config_entries/get", Reply::Result(entries));
    let (_task, client) = client(&fake);
    let found = client.config_entry("mealie", WITHIN);
    assert_eq!(bounded("the entry", found).await, Ok(Some("e1".into())));
    let asked = fake.seen.lock().unwrap().last().cloned().unwrap();
    assert_eq!(asked["domain"], "mealie");
    let not_loaded = json!([{"entry_id": "e0", "domain": "mealie", "state": "not_loaded"}]);
    fake.set_reply("config_entries/get", Reply::Result(not_loaded));
    let none = client.config_entry("mealie", WITHIN);
    assert_eq!(bounded("the answer", none).await, Ok(None));
}
