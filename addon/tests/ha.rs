mod fake_ha;
mod fixtures;

use std::time::Duration;

use addon::ha::forecast::Period;
use addon::ha::states::{EntityId, States};
use addon::ha::{Fatal, Home, Weather, run};
use fake_ha::{Behaviour::*, Fake};
use protocol::Secret;
use protocol::UtcMillis;
use protocol::weather::Condition;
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

/// The periods, once `ok` holds for them.
async fn periods_are(
    rx: &mut watch::Receiver<Option<Vec<Period>>>,
    ok: impl Fn(&[Period]) -> bool,
) -> Vec<Period> {
    let wait = rx.wait_for(|p| p.as_deref().is_some_and(&ok));
    bounded("the awaited periods", wait)
        .await
        .unwrap()
        .clone()
        .expect("waited for periods")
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

fn start_forecast(
    fake: &Fake,
) -> (
    JoinHandle<Fatal>,
    watch::Receiver<Home>,
    watch::Receiver<Option<Vec<Period>>>,
) {
    start_forecast_wanting(fake, Vec::new())
}

fn start_forecast_wanting(
    fake: &Fake,
    wanted: Vec<EntityId>,
) -> (
    JoinHandle<Fatal>,
    watch::Receiver<Home>,
    watch::Receiver<Option<Vec<Period>>>,
) {
    let (home, home_rx) = watch::channel(Home::default());
    let (states, _) = watch::channel(States::default());
    let (out, periods_rx) = watch::channel(None);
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
            wanted,
            Some(weather),
        )
        .await
    });
    (task, home_rx, periods_rx)
}

async fn has_periods(rx: &mut watch::Receiver<Option<Vec<Period>>>) -> Vec<Period> {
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
        condition,
    }
}

/// Lets what the fake has pushed reach the task.
async fn settle() {
    sleep(Duration::from_millis(300)).await;
}

#[tokio::test]
async fn the_twice_daily_forecast_is_subscribed_and_kept() {
    let fake = Fake::start(vec![Serve]).await;
    let (_task, _home, mut periods) = start_forecast(&fake);
    let got = has_periods(&mut periods).await;
    // The last item has no day/night flag, so it is skipped; the unknown word is none.
    assert_eq!(
        got,
        [
            period(
                1_797_080_400_000,
                true,
                Some(7),
                Some(Condition::PartlyCloudy)
            ),
            period(
                1_797_123_600_000,
                false,
                Some(1),
                Some(Condition::ClearNight)
            ),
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
async fn the_weather_entity_is_subscribed_with_the_forecast() {
    let fake = Fake::start(vec![Serve]).await;
    let (_task, _home, mut periods) = start_forecast(&fake);
    has_periods(&mut periods).await;
    let seen = fake.seen.lock().unwrap();
    let subscribe = seen.iter().find(|m| m["type"] == "subscribe_entities");
    let subscribe = subscribe.expect("no entities subscription");
    assert_eq!(subscribe["entity_ids"], json!(["weather.example"]));
}

#[tokio::test]
async fn a_wanted_weather_entity_is_subscribed_once() {
    let fake = Fake::start(vec![Serve]).await;
    let (_task, _home, mut periods) = start_forecast_wanting(&fake, vec!["weather.example".into()]);
    has_periods(&mut periods).await;
    let seen = fake.seen.lock().unwrap();
    let subscribe = seen.iter().find(|m| m["type"] == "subscribe_entities");
    let subscribe = subscribe.expect("no entities subscription");
    assert_eq!(subscribe["entity_ids"], json!(["weather.example"]));
}

#[tokio::test]
async fn a_new_forecast_replaces_the_periods() {
    let fake = Fake::start(vec![Serve]).await;
    let (_task, _home, mut periods) = start_forecast(&fake);
    has_periods(&mut periods).await;
    fake.push_forecast("forecast_changed");
    let got = periods_are(&mut periods, |p| p.len() == 1).await;
    assert_eq!(
        got,
        [period(
            1_797_123_600_000,
            false,
            Some(-2),
            Some(Condition::Snowy)
        )]
    );
}

/// The periods, once they are none.
async fn none_comes(rx: &mut watch::Receiver<Option<Vec<Period>>>) {
    bounded("none periods", rx.wait_for(Option::is_none))
        .await
        .unwrap();
}

#[tokio::test]
async fn a_null_forecast_makes_the_periods_none_and_a_new_one_replaces_none() {
    let fake = Fake::start(vec![Serve]).await;
    let (_task, home, mut periods) = start_forecast(&fake);
    has_periods(&mut periods).await;
    fake.push_forecast("forecast_null");
    none_comes(&mut periods).await;
    assert!(home.borrow().connected);
    assert_eq!(fake.connects.lock().unwrap().len(), 1);
    fake.push_forecast("forecast_changed");
    let got = periods_are(&mut periods, |p| p.len() == 1).await;
    assert_eq!(got[0].condition, Some(Condition::Snowy));
}

#[tokio::test]
async fn an_empty_forecast_makes_the_periods_none() {
    let fake = Fake::start(vec![Serve]).await;
    let (_task, _home, mut periods) = start_forecast(&fake);
    has_periods(&mut periods).await;
    fake.push_forecast("forecast_empty");
    none_comes(&mut periods).await;
}

#[tokio::test]
async fn a_null_or_empty_forecast_at_the_start_is_none() {
    for fixture in ["forecast_null", "forecast_empty"] {
        let fake = Fake::start(vec![Serve]).await;
        fake.set_forecast(fixture);
        let (_task, mut home, periods) = start_forecast(&fake);
        zone_is(&mut home, "Europe/Berlin").await;
        settle().await;
        assert_eq!(*periods.borrow(), None, "{fixture}");
        assert!(home.borrow().connected);
        assert_eq!(fake.connects.lock().unwrap().len(), 1);
    }
}

#[tokio::test]
async fn a_missing_entity_is_no_periods_and_no_reconnect() {
    let fake = Fake::start(vec![Serve]).await;
    fake.set_forecast("forecast_not_found");
    let (_task, mut home, periods) = start_forecast(&fake);
    zone_is(&mut home, "Europe/Berlin").await;
    settle().await;
    assert_eq!(*periods.borrow(), None);
    assert!(home.borrow().connected);
    assert_eq!(fake.connects.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_refused_subscription_is_tried_again_on_the_same_connection() {
    let fake = Fake::start(vec![Serve]).await;
    fake.set_forecast("forecast_not_found");
    let (_task, _home, mut periods) = start_forecast(&fake);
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
    let got = has_periods(&mut periods).await;
    assert_eq!(got.len(), 3);
    let subscriptions = fake
        .seen_types()
        .iter()
        .filter(|t| *t == "weather/subscribe_forecast")
        .count();
    assert_eq!(subscriptions, 2);
    assert_eq!(fake.connects.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_reconnect_whose_subscription_is_refused_stays_without_periods() {
    let fake = Fake::start(vec![Lose, Serve]).await;
    let (_task, _home, mut periods) = start_forecast(&fake);
    has_periods(&mut periods).await;
    // The next connection's subscription is refused.
    fake.set_forecast("forecast_not_found");
    none_comes(&mut periods).await;
    until_connects(&fake, 2).await;
    assert_eq!(*periods.borrow(), None);
}

#[tokio::test]
async fn a_lost_connection_makes_the_periods_none() {
    // Every connection after the first is dropped, so none holds for as long as the test looks.
    let fake = Fake::start(vec![Lose, Drop]).await;
    let (_task, _home, mut periods) = start_forecast(&fake);
    has_periods(&mut periods).await;
    none_comes(&mut periods).await;
    until_connects(&fake, 3).await;
    assert_eq!(*periods.borrow(), None);
}

#[tokio::test]
async fn a_reconnect_subscribes_again_and_serves_the_new_forecast() {
    let fake = Fake::start(vec![Lose, Serve]).await;
    let (_task, _home, mut periods) = start_forecast(&fake);
    has_periods(&mut periods).await;
    fake.set_forecast("forecast_changed");
    until_connects(&fake, 2).await;
    let got = periods_are(&mut periods, |p| p.len() == 1).await;
    assert_eq!(got[0].condition, Some(Condition::Snowy));
    let subscriptions = fake
        .seen_types()
        .iter()
        .filter(|t| *t == "weather/subscribe_forecast")
        .count();
    assert_eq!(subscriptions, 2);
}
