mod fake_ha;
mod fixtures;

use std::time::Duration;

use addon::ha::states::{EntityId, States};
use addon::ha::{Fatal, House, run};
use fake_ha::{Behaviour::*, Fake};
use protocol::Secret;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::sleep;

const TOKEN: &str = "invented-token-0123456789abcdef0123456789";

fn start(fake: &Fake) -> (JoinHandle<Fatal>, watch::Receiver<House>) {
    start_wanting(fake, Vec::new())
}

fn start_wanting(
    fake: &Fake,
    wanted: Vec<EntityId>,
) -> (JoinHandle<Fatal>, watch::Receiver<House>) {
    let (tx, rx) = watch::channel(House::default());
    let (states, _) = watch::channel(States::default());
    let url = fake.url.clone();
    let task = tokio::spawn(async move { run(&url, Secret::new(TOKEN), tx, states, wanted).await });
    (task, rx)
}

async fn zone_is(rx: &mut watch::Receiver<House>, zone: &str) {
    rx.wait_for(|h| h.time_zone.as_deref() == Some(zone))
        .await
        .unwrap();
}

/// Polling is instant: the paused clock jumps ahead while the runtime idles.
async fn until_connects(fake: &Fake, n: usize) {
    while fake.connects.lock().unwrap().len() < n {
        sleep(Duration::from_millis(100)).await;
    }
}

#[tokio::test]
async fn sign_in_then_the_config_gives_the_time_zone() {
    let fake = Fake::start(vec![Serve]).await;
    let (_task, mut house) = start(&fake);
    zone_is(&mut house, "Europe/Berlin").await;
    assert!(house.borrow().connected);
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
    let (task, house) = start(&fake);
    assert_eq!(task.await.unwrap(), Fatal::TokenRefused);
    assert!(!house.borrow().connected);
    assert_eq!(fake.connects.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_config_change_is_read_again() {
    let fake = Fake::start(vec![Serve]).await;
    let (_task, mut house) = start(&fake);
    zone_is(&mut house, "Europe/Berlin").await;
    fake.set_time_zone("America/New_York");
    fake.push_config_change();
    zone_is(&mut house, "America/New_York").await;
    let types = fake.seen_types();
    assert_eq!(types.iter().filter(|t| *t == "get_config").count(), 2);
}

#[tokio::test]
async fn only_reads_are_sent() {
    let fake = Fake::start(vec![Serve]).await;
    let (_task, mut house) = start_wanting(&fake, vec!["light.example_lamp".into()]);
    zone_is(&mut house, "Europe/Berlin").await;
    fake.set_time_zone("America/New_York");
    fake.push_config_change();
    zone_is(&mut house, "America/New_York").await;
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
    let (_task, mut house) = start(&fake);
    zone_is(&mut house, "Europe/Berlin").await;
    assert!(fake.connects.lock().unwrap().len() >= 3);
}

#[tokio::test(start_paused = true)]
async fn a_client_that_reads_no_config_keeps_backing_off() {
    let fake = Fake::start(vec![Fail]).await;
    let (_task, _house) = start(&fake);
    until_connects(&fake, 6).await;
    let at = fake.connects.lock().unwrap().clone();
    // 1 + 2 + 4 + 8 + 16 s; a reset on sign-in would give 5 s.
    assert!(at[5] - at[0] >= Duration::from_secs(31));
}
