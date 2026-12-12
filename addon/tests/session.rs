mod fixtures;

use std::time::{Duration, Instant};

use addon::ha::session::{Backoff, Event, Fail, Session, Step};
use fixtures::fixture;
use protocol::Secret;

const TOKEN: &str = "invented-token-0123456789abcdef0123456789";

fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

/// Feeds a fixture, as Home Assistant would send it.
fn feed(s: &mut Session, name: &str, id: u64, at: Instant) -> Result<Step, Fail> {
    s.on_text(&fixture(name, id).to_string(), at)
}

/// The messages sent, as (id, type); an id is 0 where there is none.
fn sent(step: &Step) -> Vec<(u64, String)> {
    step.send
        .iter()
        .map(|text| {
            let m: serde_json::Value = serde_json::from_str(text).unwrap();
            (
                m["id"].as_u64().unwrap_or(0),
                m["type"].as_str().unwrap().into(),
            )
        })
        .collect()
}

/// A session signed in at `t0`, with the config and the subscription answered.
fn answered<'a>(token: &'a Secret, t0: Instant) -> Session<'a> {
    let mut s = Session::new(token, &[], t0);
    feed(&mut s, "auth_required", 0, t0).unwrap();
    feed(&mut s, "auth_ok", 0, t0).unwrap();
    feed(&mut s, "config_result", 1, t0).unwrap();
    feed(&mut s, "subscribe_result", 2, t0).unwrap();
    s
}

#[test]
fn sign_in_sends_the_token_then_reads_the_config_with_rising_ids() {
    let (token, t0) = (Secret::new(TOKEN), Instant::now());
    let mut s = Session::new(&token, &[], t0);
    let auth = feed(&mut s, "auth_required", 0, t0).unwrap();
    assert_eq!(sent(&auth), [(0, "auth".to_string())]);
    let sent_token = serde_json::from_str::<serde_json::Value>(&auth.send[0]).unwrap();
    assert!(
        sent_token["access_token"] == TOKEN,
        "the token was not sent"
    );
    let ok = feed(&mut s, "auth_ok", 0, t0).unwrap();
    assert_eq!(ok.events, [Event::SignedIn]);
    assert_eq!(
        sent(&ok),
        [
            (1, "get_config".to_string()),
            (2, "subscribe_events".to_string())
        ]
    );
    let config = feed(&mut s, "config_result", 1, t0).unwrap();
    assert_eq!(config.events, [Event::TimeZone("Europe/Berlin".into())]);
}

#[test]
fn a_refused_token_is_refused() {
    let (token, t0) = (Secret::new(TOKEN), Instant::now());
    let mut s = Session::new(&token, &[], t0);
    feed(&mut s, "auth_required", 0, t0).unwrap();
    assert_eq!(
        feed(&mut s, "auth_invalid", 0, t0).unwrap_err(),
        Fail::Refused
    );
}

#[test]
fn an_error_result_is_an_error() {
    let (token, t0) = (Secret::new(TOKEN), Instant::now());
    let mut s = Session::new(&token, &[], t0);
    feed(&mut s, "auth_required", 0, t0).unwrap();
    feed(&mut s, "auth_ok", 0, t0).unwrap();
    let Err(Fail::Broken(why)) = feed(&mut s, "error_result", 1, t0) else {
        panic!("an error result must fail");
    };
    assert!(why.contains("unknown_command"), "{why}");
    // The message can name an entity, so it is never passed on.
    assert!(!why.contains("Unknown command."), "{why}");
}

#[test]
fn a_config_event_reads_the_config_again() {
    let (token, t0) = (Secret::new(TOKEN), Instant::now());
    let mut s = answered(&token, t0);
    let step = feed(&mut s, "config_updated_event", 2, t0).unwrap();
    assert_eq!(sent(&step), [(3, "get_config".to_string())]);
}

#[test]
fn a_command_unanswered_for_30_s_fails() {
    let (token, t0) = (Secret::new(TOKEN), Instant::now());
    let mut s = Session::new(&token, &[], t0);
    feed(&mut s, "auth_required", 0, t0).unwrap();
    feed(&mut s, "auth_ok", 0, t0).unwrap();
    assert_eq!(
        s.tick(t0 + Duration::from_millis(29_999)),
        Ok(Step::default())
    );
    assert!(matches!(s.tick(t0 + secs(30)), Err(Fail::Broken(_))));
}

#[test]
fn a_sign_in_unanswered_for_30_s_fails() {
    let (token, t0) = (Secret::new(TOKEN), Instant::now());
    let mut s = Session::new(&token, &[], t0);
    assert_eq!(s.tick(t0 + secs(29)), Ok(Step::default()));
    assert!(matches!(s.tick(t0 + secs(30)), Err(Fail::Broken(_))));
}

#[test]
fn a_ping_goes_out_every_30_s() {
    let (token, t0) = (Secret::new(TOKEN), Instant::now());
    let mut s = answered(&token, t0);
    assert_eq!(s.deadline(), t0 + secs(30));
    assert_eq!(s.tick(t0 + secs(29)), Ok(Step::default()));
    let first = s.tick(t0 + secs(30)).unwrap();
    assert_eq!(sent(&first), [(3, "ping".to_string())]);
    feed(&mut s, "pong", 3, t0 + secs(31)).unwrap();
    assert_eq!(s.tick(t0 + secs(59)), Ok(Step::default()));
    let second = s.tick(t0 + secs(60)).unwrap();
    assert_eq!(sent(&second), [(4, "ping".to_string())]);
}

#[test]
fn two_unanswered_pings_close_it_when_the_third_is_due() {
    let (token, t0) = (Secret::new(TOKEN), Instant::now());
    let mut s = answered(&token, t0);
    assert_eq!(
        sent(&s.tick(t0 + secs(30)).unwrap()),
        [(3, "ping".to_string())]
    );
    assert_eq!(
        sent(&s.tick(t0 + secs(60)).unwrap()),
        [(4, "ping".to_string())]
    );
    assert_eq!(s.tick(t0 + secs(89)), Ok(Step::default()));
    assert!(matches!(s.tick(t0 + secs(90)), Err(Fail::Broken(_))));
}

#[test]
fn the_waits_double_to_60_s_and_a_read_config_starts_them_again() {
    let mut b = Backoff::new();
    let waits: Vec<u64> = (0..9).map(|_| b.wait().as_secs()).collect();
    assert_eq!(waits, [1, 2, 4, 8, 16, 32, 60, 60, 60]);
    b.reset();
    assert_eq!(b.wait(), secs(1));
}

#[test]
fn a_sign_in_that_reads_no_config_does_not_start_the_waits_again() {
    let (token, t0) = (Secret::new(TOKEN), Instant::now());
    let mut b = Backoff::new();
    for expect in [1, 2, 4, 8] {
        // Each connection signs in, and the config command fails.
        let mut s = Session::new(&token, &[], t0);
        feed(&mut s, "auth_required", 0, t0).unwrap();
        let ok = feed(&mut s, "auth_ok", 0, t0).unwrap();
        assert_eq!(ok.events, [Event::SignedIn]);
        let failed = feed(&mut s, "error_result", 1, t0);
        assert!(matches!(failed, Err(Fail::Broken(_))));
        assert_eq!(b.after(false).as_secs(), expect);
    }
    assert_eq!(b.after(true).as_secs(), 1);
}

#[test]
fn a_non_empty_list_is_subscribed_after_sign_in() {
    let (token, t0) = (Secret::new(TOKEN), Instant::now());
    let wanted = vec!["light.example_lamp".to_string()];
    let mut s = Session::new(&token, &wanted, t0);
    feed(&mut s, "auth_required", 0, t0).unwrap();
    let ok = feed(&mut s, "auth_ok", 0, t0).unwrap();
    assert_eq!(
        sent(&ok),
        [
            (1, "get_config".to_string()),
            (2, "subscribe_events".to_string()),
            (3, "subscribe_entities".to_string()),
        ]
    );
    let subscribe: serde_json::Value = serde_json::from_str(&ok.send[2]).unwrap();
    assert_eq!(
        subscribe["entity_ids"],
        serde_json::json!(["light.example_lamp"])
    );
}

#[test]
fn an_empty_list_is_not_subscribed() {
    let (token, t0) = (Secret::new(TOKEN), Instant::now());
    let mut s = Session::new(&token, &[], t0);
    feed(&mut s, "auth_required", 0, t0).unwrap();
    let ok = feed(&mut s, "auth_ok", 0, t0).unwrap();
    assert!(sent(&ok).iter().all(|(_, t)| t != "subscribe_entities"));
}

#[test]
fn entities_are_emitted_only_for_the_subscription() {
    let (token, t0) = (Secret::new(TOKEN), Instant::now());
    let wanted = vec!["light.example_lamp".to_string()];
    let mut s = Session::new(&token, &wanted, t0);
    feed(&mut s, "auth_required", 0, t0).unwrap();
    feed(&mut s, "auth_ok", 0, t0).unwrap();
    feed(&mut s, "config_result", 1, t0).unwrap();
    feed(&mut s, "subscribe_result", 2, t0).unwrap();
    feed(&mut s, "subscribe_result", 3, t0).unwrap();

    let other = feed(&mut s, "entities-added", 99, t0).unwrap();
    assert!(
        other
            .events
            .iter()
            .all(|e| !matches!(e, Event::Entities(_)))
    );

    let mine = feed(&mut s, "entities-added", 3, t0).unwrap();
    assert_eq!(mine.events.len(), 1);
    assert!(matches!(&mine.events[0], Event::Entities(e) if e["a"].is_object()));
}
