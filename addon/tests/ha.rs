mod fake_ha;
mod fixtures;

use std::time::Duration;

use addon::ha::states::{EntityId, States};
use addon::ha::{Fatal, Home, Weather, run};
use fake_ha::{Behaviour::*, Fake};
use protocol::Secret;
use protocol::weather::{Condition, DAYS_MAX, Date, Day, Forecast, Reading, UtcSeconds};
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
    let task =
        tokio::spawn(async move { run(&url, Secret::new(TOKEN), tx, states, wanted, None).await });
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

/// The forecast, once `ok` holds for it.
async fn forecast_is(
    rx: &mut watch::Receiver<Option<Forecast>>,
    ok: impl Fn(&Forecast) -> bool,
) -> Forecast {
    let wait = rx.wait_for(|f| f.as_ref().is_some_and(&ok));
    bounded("the awaited forecast", wait)
        .await
        .unwrap()
        .expect("waited for a forecast")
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

/// When the weather entity last updated: 2026-12-12T12:00:00Z, 13:00 in the fake's zone.
const UPDATED: f64 = 1_797_076_800.0;
/// 2026-12-12, as days since the epoch.
const DAY: Date = Date(20_799);

fn start_forecast(
    fake: &Fake,
) -> (
    JoinHandle<Fatal>,
    watch::Receiver<Home>,
    watch::Receiver<Option<Forecast>>,
) {
    let (home, home_rx) = watch::channel(Home::default());
    let (states, _) = watch::channel(States::default());
    let (out, forecast_rx) = watch::channel(None);
    let weather = Weather {
        entity: "weather.example".into(),
        out,
        retry_first: Duration::from_secs(1),
    };
    let url = fake.url.clone();
    let task = tokio::spawn(async move {
        run(
            &url,
            Secret::new(TOKEN),
            home,
            states,
            Vec::new(),
            Some(weather),
        )
        .await
    });
    (task, home_rx, forecast_rx)
}

/// A fake whose weather entity is there from the start.
async fn fake_with_weather(script: Vec<fake_ha::Behaviour>) -> Fake {
    let fake = Fake::start(script).await;
    fake.set_weather("cloudy", Some(7.4), UPDATED);
    fake
}

async fn has_forecast(rx: &mut watch::Receiver<Option<Forecast>>) -> Forecast {
    forecast_is(rx, |_| true).await
}

fn day(condition: Option<Condition>, high: Option<i16>, low: Option<i16>) -> Day {
    Day {
        condition,
        high,
        low,
    }
}

/// Lets what the fake has pushed reach the task.
async fn settle() {
    sleep(Duration::from_millis(300)).await;
}

#[tokio::test]
async fn the_twice_daily_forecast_is_subscribed_and_kept() {
    let fake = fake_with_weather(vec![Serve]).await;
    let (_task, _home, mut forecast) = start_forecast(&fake);
    let got = has_forecast(&mut forecast).await;
    // The last item has no day/night flag, so it is skipped; the unknown word is none. The
    // night after midnight belongs to the day before.
    let mut days = [Day::EMPTY; DAYS_MAX];
    days[0] = day(Some(Condition::PartlyCloudy), Some(7), Some(1));
    days[1] = day(None, Some(6), None);
    assert_eq!(
        got,
        Forecast {
            as_of: UtcSeconds(UPDATED as i64),
            date: DAY,
            days,
            current: Some(Reading {
                degrees: 7,
                observed: UtcSeconds(UPDATED as i64)
            }),
        }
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
async fn the_weather_entitys_state_is_subscribed_with_the_forecast() {
    let fake = fake_with_weather(vec![Serve]).await;
    let (_task, _home, mut forecast) = start_forecast(&fake);
    has_forecast(&mut forecast).await;
    let seen = fake.seen.lock().unwrap();
    let subscribe = seen.iter().find(|m| m["type"] == "subscribe_entities");
    let subscribe = subscribe.expect("no entities subscription");
    assert_eq!(subscribe["entity_ids"], json!(["weather.example"]));
}

#[tokio::test]
async fn a_new_forecast_replaces_the_last() {
    let fake = fake_with_weather(vec![Serve]).await;
    let (_task, _home, mut forecast) = start_forecast(&fake);
    has_forecast(&mut forecast).await;
    fake.push_forecast("forecast_changed");
    let got = forecast_is(&mut forecast, |f| f.days[0].low == Some(-2)).await;
    let mut days = [Day::EMPTY; DAYS_MAX];
    days[0] = day(Some(Condition::Snowy), None, Some(-2));
    assert_eq!(got.days, days);
}

#[tokio::test]
async fn a_null_forecast_keeps_the_held_one_and_the_connection() {
    let fake = fake_with_weather(vec![Serve]).await;
    let (_task, home, mut forecast) = start_forecast(&fake);
    let held = has_forecast(&mut forecast).await;
    fake.push_forecast("forecast_null");
    settle().await;
    assert_eq!(*forecast.borrow(), Some(held));
    assert!(home.borrow().connected);
    assert_eq!(fake.connects.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn an_empty_forecast_keeps_the_held_one() {
    let fake = fake_with_weather(vec![Serve]).await;
    let (_task, _home, mut forecast) = start_forecast(&fake);
    let held = has_forecast(&mut forecast).await;
    fake.push_forecast("forecast_empty");
    settle().await;
    assert_eq!(*forecast.borrow(), Some(held));
}

#[tokio::test]
async fn an_empty_forecast_at_the_start_is_no_forecast() {
    let fake = fake_with_weather(vec![Serve]).await;
    fake.set_forecast("forecast_empty");
    let (_task, mut home, forecast) = start_forecast(&fake);
    zone_is(&mut home, "Europe/Berlin").await;
    settle().await;
    assert_eq!(*forecast.borrow(), None);
}

#[tokio::test]
async fn periods_waiting_for_the_state_do_not_outlive_the_connection() {
    // No weather state: the forecast waits for it, and then the connection drops.
    let fake = Fake::start(vec![Lose, Serve]).await;
    let (_task, _home, forecast) = start_forecast(&fake);
    // The next connection has no forecast, so the state there has nothing to build.
    fake.set_forecast("forecast_null");
    until_connects(&fake, 2).await;
    settle().await;
    let added =
        json!({"a": {"weather.example": fake_ha::weather_entity("cloudy", Some(3.0), UPDATED)}});
    fake.push_entities(added);
    settle().await;
    assert_eq!(*forecast.borrow(), None);
}

#[tokio::test]
async fn a_null_forecast_at_the_start_is_no_forecast() {
    let fake = fake_with_weather(vec![Serve]).await;
    fake.set_forecast("forecast_null");
    let (_task, mut home, forecast) = start_forecast(&fake);
    zone_is(&mut home, "Europe/Berlin").await;
    settle().await;
    assert_eq!(*forecast.borrow(), None);
    assert!(home.borrow().connected);
    assert_eq!(fake.connects.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_missing_entity_is_no_forecast_and_no_reconnect() {
    let fake = fake_with_weather(vec![Serve]).await;
    fake.set_forecast("forecast_not_found");
    let (_task, mut home, forecast) = start_forecast(&fake);
    zone_is(&mut home, "Europe/Berlin").await;
    settle().await;
    assert_eq!(*forecast.borrow(), None);
    assert!(home.borrow().connected);
    assert_eq!(fake.connects.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_refused_subscription_is_tried_again_on_the_same_connection() {
    let fake = fake_with_weather(vec![Serve]).await;
    fake.set_forecast("forecast_not_found");
    let (_task, _home, mut forecast) = start_forecast(&fake);
    let wait = async {
        while !fake
            .seen_types()
            .contains(&"weather/subscribe_forecast".into())
        {
            sleep(Duration::from_millis(10)).await;
        }
    };
    bounded("the first subscription", wait).await;
    // The entity has come back, as after a restart of Home Assistant.
    fake.set_forecast("forecast_twice_daily");
    let got = has_forecast(&mut forecast).await;
    assert_eq!(got.days[0].high, Some(7));
    let subscriptions = fake
        .seen_types()
        .iter()
        .filter(|t| *t == "weather/subscribe_forecast")
        .count();
    assert_eq!(subscriptions, 2);
    assert_eq!(fake.connects.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_refused_subscription_keeps_the_held_forecast() {
    let fake = fake_with_weather(vec![Lose, Serve]).await;
    let (_task, _home, mut forecast) = start_forecast(&fake);
    let held = has_forecast(&mut forecast).await;
    // The next connection's subscription is refused.
    fake.set_forecast("forecast_not_found");
    until_connects(&fake, 2).await;
    settle().await;
    assert_eq!(*forecast.borrow(), Some(held));
}

#[tokio::test]
async fn a_lost_connection_keeps_the_held_forecast() {
    // Every connection after the first is dropped, so none holds for as long as the test looks.
    let fake = fake_with_weather(vec![Lose, Drop]).await;
    let (_task, _home, mut forecast) = start_forecast(&fake);
    let held = has_forecast(&mut forecast).await;
    until_connects(&fake, 3).await;
    assert_eq!(*forecast.borrow(), Some(held));
}

#[tokio::test]
async fn a_reconnect_subscribes_again_and_serves_the_new_forecast() {
    let fake = fake_with_weather(vec![Lose, Serve]).await;
    let (_task, _home, mut forecast) = start_forecast(&fake);
    has_forecast(&mut forecast).await;
    fake.set_forecast("forecast_changed");
    until_connects(&fake, 2).await;
    let got = forecast_is(&mut forecast, |f| f.days[0].low == Some(-2)).await;
    assert_eq!(got.days[0].condition, Some(Condition::Snowy));
    let subscriptions = fake
        .seen_types()
        .iter()
        .filter(|t| *t == "weather/subscribe_forecast")
        .count();
    assert_eq!(subscriptions, 2);
}

#[tokio::test]
async fn a_forecast_before_the_entitys_state_waits_for_it() {
    // No weather state yet: the forecast arrives first.
    let fake = Fake::start(vec![Serve]).await;
    let (_task, mut home, mut forecast) = start_forecast(&fake);
    zone_is(&mut home, "Europe/Berlin").await;
    settle().await;
    assert_eq!(*forecast.borrow(), None);
    let added =
        json!({"a": {"weather.example": fake_ha::weather_entity("cloudy", Some(3.0), UPDATED)}});
    fake.push_entities(added);
    let got = has_forecast(&mut forecast).await;
    assert_eq!(got.as_of, UtcSeconds(UPDATED as i64));
    assert_eq!(got.days[0].high, Some(7));
    assert_eq!(got.current.map(|r| r.degrees), Some(3));
}

/// Pushes a change to the weather entity: its `lu` and the attributes and state given.
fn push_change(fake: &Fake, updated: f64, plus: serde_json::Value) {
    let mut plus = plus;
    plus["lu"] = updated.into();
    fake.push_entities(json!({"c": {"weather.example": {"+": plus}}}));
}

#[tokio::test]
async fn a_later_state_does_not_move_as_of_but_a_new_forecast_does() {
    let fake = fake_with_weather(vec![Serve]).await;
    let (_task, _home, mut forecast) = start_forecast(&fake);
    has_forecast(&mut forecast).await;
    settle().await;
    let later = UPDATED + 3600.0;
    push_change(&fake, later, json!({"a": {"temperature": 9.0}}));
    let got = forecast_is(&mut forecast, |f| f.current.map(|r| r.degrees) == Some(9)).await;
    assert_eq!(got.as_of, UtcSeconds(UPDATED as i64));
    fake.push_forecast("forecast_changed");
    let got = forecast_is(&mut forecast, |f| f.days[0].low == Some(-2)).await;
    assert_eq!(got.as_of, UtcSeconds(later as i64));
}

#[tokio::test]
async fn a_reading_updates_the_current_temperature_with_its_time() {
    let fake = fake_with_weather(vec![Serve]).await;
    let (_task, _home, mut forecast) = start_forecast(&fake);
    has_forecast(&mut forecast).await;
    settle().await;
    let later = UPDATED + 600.0;
    push_change(&fake, later, json!({"a": {"temperature": -1.2}}));
    let got = forecast_is(&mut forecast, |f| f.current.map(|r| r.degrees) == Some(-1)).await;
    assert_eq!(got.current.unwrap().observed, UtcSeconds(later as i64));
}

#[tokio::test]
async fn a_state_without_a_reading_clears_the_current_temperature() {
    let fake = fake_with_weather(vec![Serve]).await;
    let (_task, _home, mut forecast) = start_forecast(&fake);
    let held = has_forecast(&mut forecast).await;
    settle().await;
    push_change(&fake, UPDATED + 600.0, json!({"s": "unavailable"}));
    let got = forecast_is(&mut forecast, |f| f.current.is_none()).await;
    assert_eq!(
        Forecast {
            current: None,
            ..held
        },
        got
    );
}

#[tokio::test]
async fn no_known_time_zone_means_no_forecast() {
    let fake = fake_with_weather(vec![Serve]).await;
    fake.set_time_zone("Invented/Nowhere");
    let (_task, mut home, forecast) = start_forecast(&fake);
    zone_is(&mut home, "Invented/Nowhere").await;
    settle().await;
    assert_eq!(*forecast.borrow(), None);
}

#[tokio::test]
async fn a_restart_with_the_same_cache_gives_the_same_forecast() {
    let fake = fake_with_weather(vec![Serve]).await;
    let (task, _home, mut forecast) = start_forecast(&fake);
    let before = has_forecast(&mut forecast).await;
    task.abort();
    // Home Assistant sends the same cached forecast and the entity's same state again.
    let (_task, _home, mut forecast) = start_forecast(&fake);
    assert_eq!(has_forecast(&mut forecast).await, before);
}
