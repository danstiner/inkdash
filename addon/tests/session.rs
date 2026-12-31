mod fixtures;

use std::time::{Duration, Instant};

use addon::ha::Place;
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
    let config_read = Event::Config {
        time_zone: "Europe/Berlin".into(),
        language: Some("de".into()),
        temperature_scale: protocol::TemperatureScale::Fahrenheit,
        place: Some(Place {
            latitude: 52.5,
            longitude: 13.4,
            elevation: Some(34.0),
        }),
    };
    assert_eq!(config.events, [config_read]);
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
fn a_command_or_a_sign_in_unanswered_for_30_s_fails() {
    let (token, t0) = (Secret::new(TOKEN), Instant::now());
    let mut s = Session::new(&token, &[], t0);
    assert_eq!(s.tick(t0 + secs(29)), Ok(Step::default()));
    assert!(matches!(s.tick(t0 + secs(30)), Err(Fail::Broken(_))));

    let t0 = Instant::now();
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
fn a_non_empty_list_alone_is_subscribed_after_sign_in() {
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
    // An empty list is not subscribed.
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

/// A session signed in at `t0` that has been sent the template subscription for the report
/// time, as id 3, and the forecast subscription, as id 4. Neither is answered.
fn asked<'a>(token: &'a Secret, t0: Instant) -> Session<'a> {
    let mut s = Session::new(token, &[], t0).with_forecast("weather.example");
    feed(&mut s, "auth_required", 0, t0).unwrap();
    let ok = feed(&mut s, "auth_ok", 0, t0).unwrap();
    assert_eq!(sent(&ok)[2], (3, "render_template".to_string()));
    assert_eq!(sent(&ok)[3], (4, "weather/subscribe_forecast".to_string()));
    feed(&mut s, "config_result", 1, t0).unwrap();
    feed(&mut s, "subscribe_result", 2, t0).unwrap();
    s
}

/// Answers the template subscription `id`: accepted, then the `rendered` event, whose step is
/// returned. The unsubscribe it sends is answered too.
fn render(s: &mut Session, rendered: &str, id: u64, at: Instant) -> Step {
    feed(s, "subscribe_result", id, at).unwrap();
    let step = feed(s, rendered, id, at).unwrap();
    for (ended, kind) in sent(&step) {
        assert_eq!(kind, "unsubscribe_events");
        feed(s, "subscribe_result", ended, at).unwrap();
    }
    step
}

/// As `asked`, with the template rendering an error, as for a Home Assistant that has no
/// `last_reported`.
fn with_forecast<'a>(token: &'a Secret, t0: Instant) -> Session<'a> {
    let mut s = asked(token, t0);
    render(&mut s, "template_error", 3, t0);
    s
}

/// Ticks at `at`, answering a ping and a template subscription if they go out, and returns what
/// else was sent.
fn tick_at(s: &mut Session, at: Instant) -> Vec<(u64, String)> {
    let step = s.tick(at).unwrap();
    let mut others = Vec::new();
    for (id, kind) in sent(&step) {
        if kind == "ping" {
            feed(s, "pong", id, at).unwrap();
        } else if kind == "render_template" {
            render(s, "template_error", id, at);
        } else {
            others.push((id, kind));
        }
    }
    others
}

/// Ticks each second from `now` until something goes out, and returns when and the forecast
/// subscription's id (a ping takes ids too).
fn until_subscribed(s: &mut Session, mut now: Instant) -> (Instant, u64) {
    loop {
        now += secs(1);
        let step = tick_at(s, now);
        if let [(id, kind)] = step.as_slice() {
            assert_eq!(kind, "weather/subscribe_forecast");
            return (now, *id);
        }
        assert!(step.is_empty());
    }
}

#[test]
fn a_refused_forecast_is_asked_again_after_30_s_then_60_s_up_to_10_min() {
    let (token, t0) = (Secret::new(TOKEN), Instant::now());
    let mut s = with_forecast(&token, t0);
    let (mut now, mut id) = (t0, 4);
    let mut waits = Vec::new();
    for _ in 0..7 {
        let refused = feed(&mut s, "forecast_not_found", id, now).unwrap();
        assert_eq!(
            refused.events,
            [Event::ForecastRefused("invalid_entity_id".into())]
        );
        let (at, asked) = until_subscribed(&mut s, now);
        waits.push((at - now).as_secs());
        (now, id) = (at, asked);
    }
    assert_eq!(waits, [30, 60, 120, 240, 480, 600, 600]);
}

#[test]
fn a_refused_hourly_forecast_is_asked_again_and_leaves_the_twice_daily_one() {
    let (token, t0) = (Secret::new(TOKEN), Instant::now());
    let mut s = Session::new(&token, &[], t0)
        .with_forecast("weather.example")
        .with_hours("weather.example");
    feed(&mut s, "auth_required", 0, t0).unwrap();
    let ok = feed(&mut s, "auth_ok", 0, t0).unwrap();
    let command: serde_json::Value = serde_json::from_str(&ok.send[4]).unwrap();
    assert_eq!(command["forecast_type"], "hourly");
    feed(&mut s, "config_result", 1, t0).unwrap();
    feed(&mut s, "subscribe_result", 2, t0).unwrap();
    render(&mut s, "template_error", 3, t0);
    feed(&mut s, "subscribe_result", 4, t0).unwrap();
    let refused = feed(&mut s, "forecast_not_found", 5, t0).unwrap();
    assert_eq!(
        refused.events,
        [Event::HoursRefused("invalid_entity_id".into())]
    );
    let days = feed(&mut s, "forecast_twice_daily", 4, t0).unwrap();
    assert!(matches!(days.events[..], [Event::Forecast(_)]));
    let (at, id) = until_subscribed(&mut s, t0);
    assert_eq!((at - t0).as_secs(), 30);
    feed(&mut s, "subscribe_result", id, at).unwrap();
    let hours = feed(&mut s, "forecast_hourly", id, at).unwrap();
    assert!(matches!(hours.events[..], [Event::Hours(_)]));
}

#[test]
fn an_accepted_forecast_starts_the_waits_again() {
    let (token, t0) = (Secret::new(TOKEN), Instant::now());
    let mut s = with_forecast(&token, t0);
    feed(&mut s, "forecast_not_found", 4, t0).unwrap();
    let (now, id) = until_subscribed(&mut s, t0);
    feed(&mut s, "forecast_not_found", id, now).unwrap();
    let (now, id) = until_subscribed(&mut s, now);
    feed(&mut s, "subscribe_result", id, now).unwrap();
    // Silent for 3 h, so asked again, and refused: the wait is the first one.
    let at = now + secs(3 * 3600);
    let step = tick_at(&mut s, at);
    feed(&mut s, "subscribe_result", step[0].0, at).unwrap();
    let refused = feed(&mut s, "forecast_not_found", step[1].0, at).unwrap();
    assert_eq!(
        refused.events,
        [Event::ForecastRefused("invalid_entity_id".into())]
    );
    let (later, _) = until_subscribed(&mut s, at);
    assert_eq!((later - at).as_secs(), 30);
}

#[test]
fn a_forecast_event_that_is_not_a_list_or_null_is_broken() {
    let (token, t0) = (Secret::new(TOKEN), Instant::now());
    for event in [
        r#"{"id":4,"type":"event","event":{"type":"twice_daily"}}"#,
        r#"{"id":4,"type":"event","event":{"type":"twice_daily","forecast":"none"}}"#,
        r#"{"id":4,"type":"event","event":{"type":"twice_daily","forecast":{}}}"#,
    ] {
        let mut s = with_forecast(&token, t0);
        assert!(
            matches!(s.on_text(event, t0), Err(Fail::Broken(_))),
            "{event}"
        );
    }
    let mut s = with_forecast(&token, t0);
    let null = r#"{"id":4,"type":"event","event":{"type":"twice_daily","forecast":null}}"#;
    assert_eq!(
        s.on_text(null, t0).unwrap().events,
        [Event::Forecast(serde_json::Value::Null)]
    );
}

#[test]
fn a_silent_forecast_subscription_is_made_again_after_3_h() {
    let (token, t0) = (Secret::new(TOKEN), Instant::now());
    let mut s = with_forecast(&token, t0);
    feed(&mut s, "subscribe_result", 4, t0).unwrap();
    feed(&mut s, "forecast_twice_daily", 4, t0).unwrap();
    // An event 2 h in moves the 3 h on.
    let t1 = t0 + secs(2 * 3600);
    for at in (30..=2 * 3600).step_by(30) {
        assert!(tick_at(&mut s, t0 + secs(at)).is_empty());
    }
    feed(&mut s, "forecast_changed", 4, t1).unwrap();
    for at in (2 * 3600 + 30..=5 * 3600 - 30).step_by(30) {
        assert!(tick_at(&mut s, t0 + secs(at)).is_empty());
    }
    let sent = tick_at(&mut s, t0 + secs(5 * 3600));
    let [(gone, unsubscribe), (id, subscribe)] = sent.as_slice() else {
        panic!("{sent:?}");
    };
    assert_eq!(unsubscribe, "unsubscribe_events");
    assert_eq!(subscribe, "weather/subscribe_forecast");
    // Events of the old subscription are no longer the forecast.
    let old = feed(&mut s, "forecast_changed", 4, t0 + secs(5 * 3600)).unwrap();
    assert!(old.events.is_empty());
    assert_ne!(*gone, *id);
    let new = feed(&mut s, "forecast_changed", *id, t0 + secs(5 * 3600)).unwrap();
    assert_eq!(new.events.len(), 1);
}

#[test]
fn the_report_time_is_rendered_at_sign_in_before_the_entities_and_every_30_min() {
    let (token, t0) = (Secret::new(TOKEN), Instant::now());
    let wanted = ["weather.example".to_string()];
    let mut s = Session::new(&token, &wanted, t0).with_forecast("weather.example");
    feed(&mut s, "auth_required", 0, t0).unwrap();
    let ok = feed(&mut s, "auth_ok", 0, t0).unwrap();
    let types: Vec<_> = sent(&ok).into_iter().map(|(_, t)| t).collect();
    assert_eq!(
        types,
        [
            "get_config",
            "subscribe_events",
            "render_template",
            "subscribe_entities",
            "weather/subscribe_forecast"
        ]
    );
    // The template reads the entity's live `last_reported`, and reports its errors.
    let command: serde_json::Value = serde_json::from_str(&ok.send[2]).unwrap();
    assert_eq!(
        command["template"],
        r#"{{ states["weather.example"].last_reported.isoformat() if states["weather.example"] else '' }}"#
    );
    assert_eq!(command["report_errors"], true);
    // Without a weather entity there is nothing to read.
    let mut plain = Session::new(&token, &[], t0);
    feed(&mut plain, "auth_required", 0, t0).unwrap();
    let ok = feed(&mut plain, "auth_ok", 0, t0).unwrap();
    assert!(!sent(&ok).iter().any(|(_, t)| t == "render_template"));

    let mut s = with_forecast(&token, t0);
    feed(&mut s, "subscribe_result", 4, t0).unwrap();
    feed(&mut s, "forecast_twice_daily", 4, t0).unwrap();
    let mut reads = Vec::new();
    for at in (30..=2 * 3600).step_by(30) {
        let now = t0 + secs(at);
        let step = s.tick(now).unwrap();
        for (id, kind) in sent(&step) {
            match kind.as_str() {
                "ping" => {
                    feed(&mut s, "pong", id, now).unwrap();
                }
                "render_template" => {
                    reads.push(at);
                    render(&mut s, "template_error", id, now);
                }
                other => panic!("{other}"),
            }
        }
    }
    assert_eq!(reads, [1800, 3600, 5400, 7200]);
}

#[test]
fn the_first_rendered_value_gives_the_report_time_and_ends_the_subscription() {
    let (token, t0) = (Secret::new(TOKEN), Instant::now());
    let mut s = asked(&token, t0);
    feed(&mut s, "subscribe_result", 4, t0).unwrap();
    feed(&mut s, "subscribe_result", 3, t0).unwrap();
    // 14:40:00.25 UTC on 2026-12-12.
    let at = protocol::UtcMillis(1_797_086_400_250);
    let answer = feed(&mut s, "template_reported", 3, t0).unwrap();
    assert_eq!(answer.events, [Event::Reported(Some(at))]);
    let unsubscribe: serde_json::Value = serde_json::from_str(&answer.send[0]).unwrap();
    assert_eq!(unsubscribe["type"], "unsubscribe_events");
    assert_eq!(unsubscribe["subscription"], 3);
    feed(&mut s, "subscribe_result", sent(&answer)[0].0, t0).unwrap();
    // A render after that, which Home Assistant does when the state changes, is ignored.
    let later = feed(&mut s, "template_reported", 3, t0).unwrap();
    assert!(later.events.is_empty() && later.send.is_empty());
    // A value that is no time, and an error, end the read without a time.
    let mut now = t0;
    for rendered in ["template_empty", "template_error"] {
        now += secs(1800);
        let step = s.tick(now).unwrap();
        let mut read = 0;
        for (id, kind) in sent(&step) {
            match kind.as_str() {
                "ping" => {
                    feed(&mut s, "pong", id, now).unwrap();
                }
                "render_template" => read = id,
                other => panic!("{other}"),
            }
        }
        feed(&mut s, "subscribe_result", read, now).unwrap();
        let step = feed(&mut s, rendered, read, now).unwrap();
        assert_eq!(step.events, [Event::Reported(None)], "{rendered}");
        assert_eq!(sent(&step)[0].1, "unsubscribe_events");
        feed(&mut s, "subscribe_result", sent(&step)[0].0, now).unwrap();
    }
}

#[test]
fn a_subscription_without_a_value_is_ended_before_the_next_read() {
    let (token, t0) = (Secret::new(TOKEN), Instant::now());
    let mut s = asked(&token, t0);
    feed(&mut s, "subscribe_result", 4, t0).unwrap();
    feed(&mut s, "subscribe_result", 3, t0).unwrap();
    let t1 = t0 + secs(1800);
    let step = s.tick(t1).unwrap();
    let sent = sent(&step);
    let types: Vec<_> = sent.iter().map(|(_, t)| t.as_str()).collect();
    assert_eq!(types, ["ping", "unsubscribe_events", "render_template"]);
}

#[test]
fn a_refused_template_is_read_again_in_30_min_and_the_connection_stays() {
    let (token, t0) = (Secret::new(TOKEN), Instant::now());
    let mut s = asked(&token, t0);
    feed(&mut s, "subscribe_result", 4, t0).unwrap();
    let refused = feed(&mut s, "error_result", 3, t0).unwrap();
    assert_eq!(refused.events, [Event::Reported(None)]);
    let t1 = t0 + secs(1800);
    let step = s.tick(t1).unwrap();
    // Nothing is open to end.
    let reads: Vec<_> = sent(&step)
        .into_iter()
        .filter(|(_, t)| t == "render_template")
        .collect();
    assert_eq!(reads.len(), 1);
    assert!(!sent(&step).iter().any(|(_, t)| t == "unsubscribe_events"));
    let answer = render(&mut s, "template_reported", reads[0].0, t1);
    assert!(answer.events.len() == 1);
}

#[test]
fn a_late_refusal_of_an_earlier_read_leaves_the_current_one() {
    let (token, t0) = (Secret::new(TOKEN), Instant::now());
    let mut s = Session::new(&token, &[], t0)
        .with_forecast("weather.example")
        .with_reported_poll(secs(5));
    feed(&mut s, "auth_required", 0, t0).unwrap();
    feed(&mut s, "auth_ok", 0, t0).unwrap();
    feed(&mut s, "config_result", 1, t0).unwrap();
    feed(&mut s, "subscribe_result", 2, t0).unwrap();
    feed(&mut s, "subscribe_result", 4, t0).unwrap();
    // The first read, id 3, has not been answered when the next read goes out and ends it.
    let t1 = t0 + secs(5);
    let step = s.tick(t1).unwrap();
    let current = sent(&step)
        .into_iter()
        .find(|(_, t)| t == "render_template")
        .unwrap()
        .0;
    assert_ne!(current, 3);
    // Home Assistant refuses the first read after all: that is not the current read's.
    let late = feed(&mut s, "error_result", 3, t1 + secs(1)).unwrap();
    assert!(late.events.is_empty());
    // The current read still takes its value.
    feed(&mut s, "subscribe_result", current, t1 + secs(1)).unwrap();
    let answer = feed(&mut s, "template_reported", current, t1 + secs(1)).unwrap();
    assert!(matches!(answer.events[..], [Event::Reported(Some(_))]));
}

#[test]
fn a_request_is_answered_under_its_id_however_late_and_a_refusal_gives_the_code() {
    let (token, t0) = (Secret::new(TOKEN), Instant::now());
    let mut s = answered(&token, t0);
    let (id, step) = s.request("config_entries/get", serde_json::json!({"domain": "x"}), t0);
    let sent: serde_json::Value = serde_json::from_str(&step.send[0]).unwrap();
    assert_eq!(sent["id"], id);
    assert_eq!(sent["domain"], "x");
    // Any other command open this long ends the connection.
    let late = t0 + secs(45);
    let pong = serde_json::json!({"id": id + 1, "type": "pong"});
    assert!(s.tick(t0 + secs(31)).is_ok());
    s.on_text(&pong.to_string(), t0 + secs(31)).unwrap();
    assert!(s.tick(late).is_ok());
    let reply = serde_json::json!({"id": id, "type": "result", "success": true, "result": [1]});
    let outcome = Ok(serde_json::json!([1]));
    assert_eq!(
        s.on_text(&reply.to_string(), late).unwrap().events,
        [Event::Answered { id, outcome }]
    );
    let (id, _) = s.request("config_entries/get", serde_json::json!({}), late);
    let error = serde_json::json!({"code": "unknown_command", "message": "invented"});
    let reply = serde_json::json!({"id": id, "type": "result", "success": false, "error": error});
    let outcome = Err("unknown_command".into());
    assert_eq!(
        s.on_text(&reply.to_string(), late).unwrap().events,
        [Event::Answered { id, outcome }]
    );
}

#[test]
fn the_to_do_list_is_subscribed_again_after_a_refusal_and_when_its_entity_is_back() {
    use serde_json::json;
    const LIST: &str = "todo.example";
    const SUBSCRIBE: &str = "todo/item/subscribe";
    let (token, t0) = (Secret::new(TOKEN), Instant::now());
    let wanted = [LIST.to_string()];
    let mut s = Session::new(&token, &wanted, t0).with_todo(LIST);
    feed(&mut s, "auth_required", 0, t0).unwrap();
    let ok = feed(&mut s, "auth_ok", 0, t0).unwrap();
    assert_eq!(sent(&ok).last(), Some(&(4, SUBSCRIBE.to_string())));
    feed(&mut s, "config_result", 1, t0).unwrap();
    feed(&mut s, "subscribe_result", 2, t0).unwrap();
    feed(&mut s, "subscribe_result", 3, t0).unwrap();
    let hear = |s: &mut Session, message: serde_json::Value, at| {
        s.on_text(&message.to_string(), at).unwrap()
    };

    // Refused while the integration is not loaded: asked again in 30 s.
    let error = json!({"code": "invalid_entity_id", "message": "invented"});
    let refusal = json!({"id": 4, "type": "result", "success": false, "error": error});
    let refused = hear(&mut s, refusal, t0);
    assert_eq!(
        refused.events,
        [Event::TodoRefused("invalid_entity_id".into())]
    );
    let at = t0 + secs(30);
    let again = sent(&s.tick(at).unwrap());
    let (id, _) = again.iter().find(|(_, kind)| kind == SUBSCRIBE).unwrap();
    feed(&mut s, "subscribe_result", *id, at).unwrap();
    let items = json!([{"summary": "Invented", "uid": "u1", "status": "needs_action"}]);
    let event = json!({"id": id, "type": "event", "event": {"items": items}});
    assert_eq!(hear(&mut s, event, at).events, [Event::Todo(items)]);

    // A reload ends the subscription without a word: the entity's return makes it again, and
    // a change of its count alone does not.
    let state = |state: &str| {
        let change = json!({LIST: {"+": {"s": state}}});
        json!({"id": 3, "type": "event", "event": {"c": change}})
    };
    assert_eq!(sent(&hear(&mut s, state("unavailable"), at)), []);
    let back: Vec<String> = sent(&hear(&mut s, state("2"), at))
        .into_iter()
        .map(|(_, kind)| kind)
        .collect();
    assert_eq!(back, ["unsubscribe_events", SUBSCRIBE]);
    assert_eq!(sent(&hear(&mut s, state("3"), at)), []);
}
