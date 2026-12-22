//! The calendar subscriptions: the session's messages and clocks, and the client against the
//! fake Home Assistant.

mod fake_ha;
mod fixtures;

/// `cargo test -p addon calendar` runs the tests in these modules.
mod session {
    use std::sync::atomic::{AtomicI64, Ordering::Relaxed};
    use std::time::{Duration, Instant};

    use super::fixtures::fixture;
    use addon::ha::session::{Event, Fail, Session, Step};
    use jiff::Timestamp;
    use protocol::Secret;
    use serde_json::Value;

    const TOKEN: &str = "invented-token-0123456789abcdef0123456789";
    const FAMILY: &str = "calendar.family";
    const WORK: &str = "calendar.work";

    /// 11:30 in Berlin, on 2026-12-17.
    fn noon() -> i64 {
        "2026-12-17T10:30:00Z"
            .parse::<Timestamp>()
            .unwrap()
            .as_second()
    }

    /// 23:30 in Berlin, on 2026-12-17.
    fn late() -> i64 {
        noon() + 12 * 3600
    }

    fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    /// A wall clock that stands where the test puts it.
    struct Wall(AtomicI64);

    impl Wall {
        fn at(unix: i64) -> Self {
            Self(AtomicI64::new(unix))
        }

        fn now(&self) -> Timestamp {
            Timestamp::from_second(self.0.load(Relaxed)).unwrap()
        }
    }

    fn feed(s: &mut Session, name: &str, id: u64, at: Instant) -> Result<Step, Fail> {
        s.on_text(&fixture(name, id).to_string(), at)
    }

    fn json(text: &str) -> Value {
        serde_json::from_str(text).unwrap()
    }

    /// The messages sent, as (id, type); an id is 0 where there is none.
    fn sent(step: &Step) -> Vec<(u64, String)> {
        step.send
            .iter()
            .map(|text| {
                let m = json(text);
                (
                    m["id"].as_u64().unwrap_or(0),
                    m["type"].as_str().unwrap().into(),
                )
            })
            .collect()
    }

    /// A session signed in at `t0` whose config has been read, and what it sent then.
    fn signed_in<'a>(
        token: &'a Secret,
        entities: &'a [String],
        wall: &'a (dyn Fn() -> Timestamp + Sync),
        t0: Instant,
    ) -> (Session<'a>, Step) {
        let mut s = Session::new(token, &[], t0).with_calendars(entities, wall);
        feed(&mut s, "auth_required", 0, t0).unwrap();
        let ok = feed(&mut s, "auth_ok", 0, t0).unwrap();
        // The window needs the zone, so nothing is subscribed before the config.
        assert_eq!(
            sent(&ok),
            [
                (1, "get_config".to_string()),
                (2, "subscribe_events".to_string())
            ]
        );
        feed(&mut s, "subscribe_result", 2, t0).unwrap();
        let config = feed(&mut s, "config_result", 1, t0).unwrap();
        (s, config)
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|n| n.to_string()).collect()
    }

    /// Ticks at `at`, answering a ping if one goes out, and returns what else was sent.
    fn tick_at(s: &mut Session, at: Instant) -> Vec<Value> {
        let step = s.tick(at).unwrap();
        let mut others = Vec::new();
        for text in step.send {
            let m = json(&text);
            if m["type"] == "ping" {
                feed(s, "pong", m["id"].as_u64().unwrap(), at).unwrap();
            } else {
                others.push(m);
            }
        }
        others
    }

    /// Answers the unsubscribes and subscriptions in `sent`, as Home Assistant does.
    fn accept(s: &mut Session, sent: &[Value], at: Instant) {
        for m in sent {
            feed(s, "subscribe_result", m["id"].as_u64().unwrap(), at).unwrap();
        }
    }

    fn types(sent: &[Value]) -> Vec<&str> {
        sent.iter().map(|m| m["type"].as_str().unwrap()).collect()
    }

    #[test]
    fn a_subscription_is_sent_per_entity_once_the_zone_is_known() {
        let (token, t0) = (Secret::new(TOKEN), Instant::now());
        let (wall, entities) = (Wall::at(noon()), names(&[FAMILY, WORK, FAMILY]));
        let clock = || wall.now();
        let (_s, config) = signed_in(&token, &entities, &clock, t0);
        assert_eq!(
            sent(&config),
            [
                (3, "calendar/event/subscribe".to_string()),
                (4, "calendar/event/subscribe".to_string())
            ]
        );
        let first = json(&config.send[0]);
        assert_eq!(first["entity_id"], FAMILY);
        assert_eq!(first["start"], "2026-12-17T00:00:00+01:00");
        assert_eq!(first["end"], "2026-12-21T00:00:00+01:00");
        assert_eq!(json(&config.send[1])["entity_id"], WORK);
    }

    #[test]
    fn events_are_passed_on_by_entity_and_other_subscriptions_are_not() {
        let (token, t0) = (Secret::new(TOKEN), Instant::now());
        let (wall, entities) = (Wall::at(noon()), names(&[FAMILY, WORK]));
        let clock = || wall.now();
        let (mut s, _) = signed_in(&token, &entities, &clock, t0);
        let got = feed(&mut s, "calendar_null", 4, t0).unwrap();
        let Some(Event::Calendar { entity, events }) = got.events.first() else {
            panic!("{:?}", got.events);
        };
        assert_eq!((entity.as_str(), events), (WORK, &Some(Value::Null)));
        assert!(
            feed(&mut s, "calendar_null", 99, t0)
                .unwrap()
                .events
                .is_empty()
        );
    }

    /// Ticks each second from `now` until a calendar subscription goes out, and returns when and
    /// the message.
    fn until_subscribed(s: &mut Session, mut now: Instant) -> (Instant, Value) {
        loop {
            now += secs(1);
            let sent = tick_at(s, now);
            if let [m] = sent.as_slice() {
                assert_eq!(m["type"], "calendar/event/subscribe");
                return (now, m.clone());
            }
            assert!(sent.is_empty());
        }
    }

    #[test]
    fn a_refused_subscription_is_asked_again_after_30_s_then_60_s_up_to_10_min() {
        let (token, t0) = (Secret::new(TOKEN), Instant::now());
        let (wall, entities) = (Wall::at(noon()), names(&[FAMILY]));
        let clock = || wall.now();
        let (mut s, _) = signed_in(&token, &entities, &clock, t0);
        let (mut now, mut id) = (t0, 3);
        let mut waits = Vec::new();
        for _ in 0..7 {
            let refused = feed(&mut s, "calendar_not_found", id, now).unwrap();
            assert_eq!(
                refused.events,
                [Event::CalendarRefused {
                    entity: FAMILY.into(),
                    code: "not_found".into()
                }]
            );
            let (at, asked) = until_subscribed(&mut s, now);
            waits.push((at - now).as_secs());
            (now, id) = (at, asked["id"].as_u64().unwrap());
        }
        assert_eq!(waits, [30, 60, 120, 240, 480, 600, 600]);
    }

    /// The wait before the refused family calendar is asked again, with the builders in an order.
    fn wait_after_refusal(retry_first_then_calendars: bool) -> u64 {
        let (token, t0) = (Secret::new(TOKEN), Instant::now());
        let (wall, entities) = (Wall::at(noon()), names(&[FAMILY]));
        let clock = || wall.now();
        let s = Session::new(&token, &[], t0);
        let mut s = if retry_first_then_calendars {
            s.with_calendar_retry(secs(5))
                .with_calendars(&entities, &clock)
        } else {
            s.with_calendars(&entities, &clock)
                .with_calendar_retry(secs(5))
        };
        feed(&mut s, "auth_required", 0, t0).unwrap();
        feed(&mut s, "auth_ok", 0, t0).unwrap();
        feed(&mut s, "subscribe_result", 2, t0).unwrap();
        feed(&mut s, "config_result", 1, t0).unwrap();
        feed(&mut s, "calendar_not_found", 3, t0).unwrap();
        (until_subscribed(&mut s, t0).0 - t0).as_secs()
    }

    #[test]
    fn the_builders_give_the_same_waits_in_either_order() {
        assert_eq!(wait_after_refusal(false), 5);
        assert_eq!(wait_after_refusal(true), 5);
    }

    #[test]
    fn a_zone_that_cannot_be_read_fails_the_calendars_until_one_can() {
        let (token, t0) = (Secret::new(TOKEN), Instant::now());
        let (wall, entities) = (Wall::at(noon()), names(&[FAMILY]));
        let clock = || wall.now();
        let mut s = Session::new(&token, &[], t0).with_calendars(&entities, &clock);
        feed(&mut s, "auth_required", 0, t0).unwrap();
        feed(&mut s, "auth_ok", 0, t0).unwrap();
        feed(&mut s, "subscribe_result", 2, t0).unwrap();
        let mut config = json(&fixture("config_result", 1).to_string());
        config["result"]["time_zone"] = "Nowhere/Invented".into();
        let step = s.on_text(&config.to_string(), t0).unwrap();
        assert!(step.send.is_empty());
        assert!(step.events.contains(&Event::CalendarsWithoutZone));
        // A readable zone is subscribed as normal.
        let asked = feed(&mut s, "config_updated_event", 2, t0).unwrap();
        assert_eq!(sent(&asked), [(3, "get_config".to_string())]);
        let step = feed(&mut s, "config_result", 3, t0).unwrap();
        assert_eq!(sent(&step), [(4, "calendar/event/subscribe".to_string())]);
    }

    #[test]
    fn a_refresh_after_midnight_asks_for_the_window_last_asked() {
        let (token, t0) = (Secret::new(TOKEN), Instant::now());
        let (wall, entities) = (Wall::at(noon()), names(&[FAMILY, WORK]));
        let clock = || wall.now();
        let (mut s, config) = signed_in(&token, &entities, &clock, t0);
        let first: Vec<Value> = config.send.iter().map(|t| json(t)).collect();
        accept(&mut s, &first, t0);
        // The clock steps over local midnight before the day's change has been made.
        wall.0.store(noon() + 14 * 3600, Relaxed);
        let step = s.refresh_calendars(t0 + secs(1));
        let asked: Vec<Value> = step.send.iter().map(|t| json(t)).collect();
        let subscribes: Vec<&Value> = asked
            .iter()
            .filter(|m| m["type"] == "calendar/event/subscribe")
            .collect();
        assert_eq!(subscribes.len(), 2);
        for m in subscribes {
            assert_eq!(m["start"], first[0]["start"]);
            assert_eq!(m["end"], first[0]["end"]);
        }
        assert!(step.events.is_empty());
    }

    #[test]
    fn a_refresh_leaves_a_subscription_that_is_still_unanswered() {
        let (token, t0) = (Secret::new(TOKEN), Instant::now());
        let (wall, entities) = (Wall::at(noon()), names(&[FAMILY, WORK]));
        let clock = || wall.now();
        let (mut s, config) = signed_in(&token, &entities, &clock, t0);
        let first: Vec<Value> = config.send.iter().map(|t| json(t)).collect();
        // Neither has answered: nothing is ended or asked again.
        assert!(s.refresh_calendars(t0 + secs(1)).send.is_empty());
        // The family calendar answers; only it is made again.
        feed(
            &mut s,
            "subscribe_result",
            first[0]["id"].as_u64().unwrap(),
            t0,
        )
        .unwrap();
        let step = s.refresh_calendars(t0 + secs(2));
        let asked: Vec<Value> = step.send.iter().map(|t| json(t)).collect();
        let types: Vec<&str> = asked.iter().map(|m| m["type"].as_str().unwrap()).collect();
        assert_eq!(types, ["unsubscribe_events", "calendar/event/subscribe"]);
        assert_eq!(asked[1]["entity_id"], first[0]["entity_id"]);
    }

    #[test]
    fn each_calendar_waits_on_its_own() {
        let (token, t0) = (Secret::new(TOKEN), Instant::now());
        let (wall, entities) = (Wall::at(noon()), names(&[FAMILY, WORK]));
        let clock = || wall.now();
        let (mut s, _) = signed_in(&token, &entities, &clock, t0);
        feed(&mut s, "calendar_not_found", 3, t0).unwrap();
        feed(&mut s, "subscribe_result", 4, t0).unwrap();
        let (at, asked) = until_subscribed(&mut s, t0);
        assert_eq!((at - t0).as_secs(), 30);
        // Only the refused one is asked again.
        assert_eq!(asked["entity_id"], FAMILY);
    }

    #[test]
    fn an_accepted_subscription_starts_the_waits_again() {
        let (token, t0) = (Secret::new(TOKEN), Instant::now());
        let (wall, entities) = (Wall::at(noon()), names(&[FAMILY]));
        let clock = || wall.now();
        let (mut s, _) = signed_in(&token, &entities, &clock, t0);
        feed(&mut s, "calendar_not_found", 3, t0).unwrap();
        let (now, asked) = until_subscribed(&mut s, t0);
        feed(
            &mut s,
            "calendar_not_found",
            asked["id"].as_u64().unwrap(),
            now,
        )
        .unwrap();
        let (now, asked) = until_subscribed(&mut s, now);
        feed(
            &mut s,
            "subscribe_result",
            asked["id"].as_u64().unwrap(),
            now,
        )
        .unwrap();
        // Silent for an hour, so asked again, and refused: the wait is the first one.
        let at = now + secs(3600);
        let sent = tick_at(&mut s, at);
        assert_eq!(
            types(&sent),
            ["unsubscribe_events", "calendar/event/subscribe"]
        );
        accept(&mut s, &sent[..1], at);
        feed(
            &mut s,
            "calendar_not_found",
            sent[1]["id"].as_u64().unwrap(),
            at,
        )
        .unwrap();
        let (later, _) = until_subscribed(&mut s, at);
        assert_eq!((later - at).as_secs(), 30);
    }

    #[test]
    fn a_subscription_silent_for_an_hour_is_made_again() {
        let (token, t0) = (Secret::new(TOKEN), Instant::now());
        let (wall, entities) = (Wall::at(noon()), names(&[FAMILY]));
        let clock = || wall.now();
        let (mut s, _) = signed_in(&token, &entities, &clock, t0);
        feed(&mut s, "subscribe_result", 3, t0).unwrap();
        feed(&mut s, "calendar_events", 3, t0).unwrap();
        for at in (30..=1800).step_by(30) {
            assert!(tick_at(&mut s, t0 + secs(at)).is_empty());
        }
        // An event half an hour in moves the hour on.
        feed(&mut s, "calendar_changed", 3, t0 + secs(1800)).unwrap();
        for at in (1830..=5370).step_by(30) {
            assert!(tick_at(&mut s, t0 + secs(at)).is_empty(), "{at}");
        }
        let sent = tick_at(&mut s, t0 + secs(5400));
        assert_eq!(
            types(&sent),
            ["unsubscribe_events", "calendar/event/subscribe"]
        );
        assert_eq!(sent[0]["subscription"], 3);
        assert_eq!(sent[1]["entity_id"], FAMILY);
        accept(&mut s, &sent, t0 + secs(5400));
        let id = sent[1]["id"].as_u64().unwrap();
        assert_ne!(id, 3);
        // The old subscription's events are no longer the calendar's.
        let old = feed(&mut s, "calendar_changed", 3, t0 + secs(5400)).unwrap();
        assert!(old.events.is_empty());
        let new = feed(&mut s, "calendar_changed", id, t0 + secs(5400)).unwrap();
        assert_eq!(new.events.len(), 1);
    }

    #[test]
    fn at_local_midnight_every_subscription_is_made_again_for_the_new_day() {
        let (token, t0) = (Secret::new(TOKEN), Instant::now());
        let (wall, entities) = (Wall::at(late()), names(&[FAMILY, WORK]));
        let clock = || wall.now();
        let (mut s, _) = signed_in(&token, &entities, &clock, t0);
        feed(&mut s, "subscribe_result", 3, t0).unwrap();
        feed(&mut s, "subscribe_result", 4, t0).unwrap();
        // Berlin's midnight is 30 min on; the session waits a second past it.
        for at in (30..=1800).step_by(30) {
            wall.0.store(late() + at as i64, Relaxed);
            // Each hour of events is kept alive, so silence is not what moves the window.
            if at % 600 == 0 {
                feed(&mut s, "calendar_events", 3, t0 + secs(at)).unwrap();
                feed(&mut s, "calendar_events", 4, t0 + secs(at)).unwrap();
            }
            assert!(tick_at(&mut s, t0 + secs(at)).is_empty(), "{at}");
        }
        wall.0.store(late() + 1801, Relaxed);
        let sent = tick_at(&mut s, t0 + secs(1801));
        assert_eq!(
            types(&sent),
            [
                "unsubscribe_events",
                "calendar/event/subscribe",
                "unsubscribe_events",
                "calendar/event/subscribe"
            ]
        );
        assert_eq!(sent[1]["entity_id"], FAMILY);
        assert_eq!(sent[1]["start"], "2026-12-18T00:00:00+01:00");
        assert_eq!(sent[1]["end"], "2026-12-22T00:00:00+01:00");
        assert_eq!(sent[3]["entity_id"], WORK);
        accept(&mut s, &sent, t0 + secs(1801));
        // The next midnight is a day on.
        for at in (1830..=1801 + 24 * 3600 - 30).step_by(30) {
            wall.0.store(late() + at as i64, Relaxed);
            for id in [
                sent[1]["id"].as_u64().unwrap(),
                sent[3]["id"].as_u64().unwrap(),
            ] {
                if at % 600 == 0 {
                    feed(&mut s, "calendar_events", id, t0 + secs(at)).unwrap();
                }
            }
            assert!(tick_at(&mut s, t0 + secs(at)).is_empty(), "{at}");
        }
    }
}

/// The client against the fake Home Assistant.
mod client {
    use std::time::Duration;

    use super::fake_ha::{Behaviour::*, Fake};
    use addon::ha::calendar::{Answer, Answers};
    use addon::ha::{Calendars, Fatal, Home, run};
    use jiff::{SignedDuration, Timestamp};
    use protocol::Secret;
    use serde_json::Value;
    use tokio::sync::watch;
    use tokio::task::JoinHandle;
    use tokio::time::{Instant, sleep};

    const TOKEN: &str = "invented-token-0123456789abcdef0123456789";
    const FAMILY: &str = "calendar.family";
    const WORK: &str = "calendar.work";

    struct Rig {
        _task: JoinHandle<Fatal>,
        home: watch::Receiver<Home>,
        answers: watch::Receiver<Answers>,
    }

    /// Follows `entities`, with the wall clock at 10:30 UTC on 2026-12-17 when the task starts.
    fn follow(fake: &Fake, entities: &[&str]) -> Rig {
        follow_from(fake, entities, "2026-12-17T10:30:00Z")
    }

    /// As `follow`, with the wall clock at `from` when the task starts, and moving with the clock.
    fn follow_from(fake: &Fake, entities: &[&str], from: &str) -> Rig {
        let (home, home_rx) = watch::channel(Home::default());
        let (states, _) = watch::channel(Default::default());
        let (out, answers) = watch::channel(Answers::new());
        let start: Timestamp = from.parse().unwrap();
        let began = Instant::now();
        let calendars = Calendars {
            entities: entities.iter().map(|e| e.to_string()).collect(),
            out,
            retry_first: Duration::from_secs(1),
            wall: Box::new(move || start + SignedDuration::try_from(began.elapsed()).unwrap()),
            refresh: Default::default(),
        };
        let url = fake.url.clone();
        let task = tokio::spawn(async move {
            run(
                &url,
                Secret::new(TOKEN),
                home,
                states,
                Vec::new(),
                None,
                Some(calendars),
            )
            .await
        });
        Rig {
            _task: task,
            home: home_rx,
            answers,
        }
    }

    /// A wait that is not met in 10 s of real time is a failure, not a hang.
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

    impl Rig {
        /// The answers, once `ok` holds for them.
        async fn answers_are(&mut self, ok: impl Fn(&Answers) -> bool) -> Answers {
            let wait = self.answers.wait_for(ok);
            bounded("the awaited answers", wait).await.unwrap().clone()
        }
    }

    /// The `calendar/event/subscribe` messages the fake has seen.
    fn subscriptions(fake: &Fake) -> Vec<Value> {
        let seen = fake.seen.lock().unwrap();
        let all = seen.iter();
        all.filter(|m| m["type"] == "calendar/event/subscribe")
            .cloned()
            .collect()
    }

    async fn until_subscriptions(fake: &Fake, n: usize) {
        let wait = async {
            while subscriptions(fake).len() < n {
                sleep(Duration::from_millis(10)).await;
            }
        };
        bounded("the subscriptions", wait).await;
    }

    fn events(answers: &Answers, entity: &str) -> Vec<String> {
        match &answers[entity] {
            Answer::Events(list) => list
                .iter()
                .map(|e| e.summary().unwrap().to_string())
                .collect(),
            Answer::Failed => panic!("failed"),
        }
    }

    #[tokio::test]
    async fn each_entity_is_subscribed_once_for_four_local_days() {
        let fake = Fake::start(vec![Serve]).await;
        // Two widgets name the family calendar.
        let mut rig = follow(&fake, &[FAMILY, WORK, FAMILY]);
        rig.answers_are(|a| a.len() == 2).await;
        let got = subscriptions(&fake);
        assert_eq!(got.len(), 2);
        let entities: Vec<_> = got
            .iter()
            .map(|m| m["entity_id"].as_str().unwrap())
            .collect();
        assert_eq!(entities, [FAMILY, WORK]);
        for m in &got {
            assert_eq!(m["start"], "2026-12-17T00:00:00+01:00");
            assert_eq!(m["end"], "2026-12-21T00:00:00+01:00");
        }
    }

    #[tokio::test]
    async fn events_are_kept_as_sent_and_the_next_ones_replace_them() {
        let fake = Fake::start(vec![Serve]).await;
        let mut rig = follow(&fake, &[FAMILY, WORK]);
        let got = rig.answers_are(|a| a.len() == 2).await;
        assert_eq!(
            events(&got, FAMILY),
            ["Invented standup", "Invented holiday"]
        );
        let Answer::Events(list) = &got[FAMILY] else {
            panic!()
        };
        assert_eq!(list[0].start(), Some("2026-12-17T09:00:00+01:00"));
        assert_eq!(list[0].all_day(), Some(false));
        assert_eq!(list[1].end(), Some("2026-12-19"));
        assert_eq!(list[1].status(), Some("tentative"));
        assert_eq!(list[0].field("uid"), Some(&Value::from("invented-1")));
        fake.push_calendar(FAMILY, "calendar_changed");
        let got = rig
            .answers_are(|a| matches!(a.get(FAMILY), Some(Answer::Events(l)) if l.len() == 1))
            .await;
        assert_eq!(events(&got, FAMILY), ["Invented dinner"]);
        // The other calendar is as it was.
        assert_eq!(events(&got, WORK).len(), 2);
    }

    #[tokio::test]
    async fn null_marks_a_calendar_failed_until_a_list_comes() {
        let fake = Fake::start(vec![Serve]).await;
        fake.set_calendar(FAMILY, "calendar_null");
        let mut rig = follow(&fake, &[FAMILY, WORK]);
        let got = rig.answers_are(|a| a.len() == 2).await;
        assert_eq!(got[FAMILY], Answer::Failed);
        assert_eq!(events(&got, WORK).len(), 2);
        fake.push_calendar(FAMILY, "calendar_changed");
        let got = rig
            .answers_are(|a| a.get(FAMILY).is_some_and(|x| *x != Answer::Failed))
            .await;
        assert_eq!(events(&got, FAMILY), ["Invented dinner"]);
        // The connection stayed.
        assert_eq!(fake.connects.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn an_answer_that_is_not_a_list_or_null_is_failed() {
        let fake = Fake::start(vec![Serve]).await;
        fake.set_calendar(FAMILY, "calendar_odd");
        let mut rig = follow(&fake, &[FAMILY]);
        let got = rig.answers_are(|a| a.len() == 1).await;
        assert_eq!(got[FAMILY], Answer::Failed);
        assert!(rig.home.borrow().connected);
        assert_eq!(fake.connects.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_refused_subscription_is_failed_and_tried_again_on_the_same_connection() {
        let fake = Fake::start(vec![Serve]).await;
        fake.set_calendar(FAMILY, "calendar_not_found");
        let mut rig = follow(&fake, &[FAMILY, WORK]);
        let got = rig.answers_are(|a| a.len() == 2).await;
        assert_eq!(got[FAMILY], Answer::Failed);
        assert_eq!(events(&got, WORK).len(), 2);
        // The entity has come back, as after a restart of Home Assistant.
        fake.set_calendar(FAMILY, "calendar_events");
        let got = rig
            .answers_are(|a| a.get(FAMILY).is_some_and(|x| *x != Answer::Failed))
            .await;
        assert_eq!(events(&got, FAMILY).len(), 2);
        let family: Vec<_> = subscriptions(&fake)
            .into_iter()
            .filter(|m| m["entity_id"] == FAMILY)
            .collect();
        assert!(family.len() >= 2);
        assert_eq!(fake.connects.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn at_local_midnight_the_window_moves_and_every_subscription_is_made_again() {
        let fake = Fake::start(vec![Serve]).await;
        // Two seconds before midnight in Berlin.
        let mut rig = follow_from(&fake, &[FAMILY, WORK], "2026-12-17T22:59:58Z");
        let day = rig.answers_are(|a| a.len() == 2).await;
        assert_eq!(day.window(), Some("2026-12-17T00:00:00+01:00"));
        let first = subscriptions(&fake);
        assert_eq!(first[0]["start"], "2026-12-17T00:00:00+01:00");
        until_subscriptions(&fake, 4).await;
        // The answers of the new day are for the new window.
        let next = rig
            .answers_are(|a| a.window() == Some("2026-12-18T00:00:00+01:00") && a.len() == 2)
            .await;
        assert_eq!(next.len(), 2);
        let got = subscriptions(&fake);
        assert_eq!(got.len(), 4);
        for m in &got[2..] {
            assert_eq!(m["start"], "2026-12-18T00:00:00+01:00");
            assert_eq!(m["end"], "2026-12-22T00:00:00+01:00");
        }
        let entities: Vec<_> = got
            .iter()
            .map(|m| m["entity_id"].as_str().unwrap())
            .collect();
        assert_eq!(entities, [FAMILY, WORK, FAMILY, WORK]);
        let types = fake.seen_types();
        assert_eq!(
            types.iter().filter(|t| *t == "unsubscribe_events").count(),
            2
        );
    }

    #[tokio::test]
    async fn a_new_zone_moves_the_window_and_the_same_zone_does_not() {
        let fake = Fake::start(vec![Serve]).await;
        let mut rig = follow(&fake, &[FAMILY, WORK]);
        rig.answers_are(|a| a.len() == 2).await;
        // The config is read again with the zone it had.
        fake.push_config_change();
        let wait = async {
            while fake
                .seen_types()
                .iter()
                .filter(|t| *t == "get_config")
                .count()
                < 2
            {
                sleep(Duration::from_millis(10)).await;
            }
        };
        bounded("the second config", wait).await;
        sleep(Duration::from_millis(100)).await;
        assert_eq!(subscriptions(&fake).len(), 2);
        fake.set_time_zone("America/New_York");
        fake.push_config_change();
        until_subscriptions(&fake, 4).await;
        let got = subscriptions(&fake);
        for m in &got[2..] {
            assert_eq!(m["start"], "2026-12-17T00:00:00-05:00");
            assert_eq!(m["end"], "2026-12-21T00:00:00-05:00");
        }
        let types = fake.seen_types();
        assert_eq!(
            types.iter().filter(|t| *t == "unsubscribe_events").count(),
            2
        );
        // The new subscriptions answer.
        fake.push_calendar(FAMILY, "calendar_changed");
        rig.answers_are(|a| matches!(a.get(FAMILY), Some(Answer::Events(l)) if l.len() == 1))
            .await;
    }

    #[tokio::test]
    async fn a_dropped_connection_clears_the_answers_and_the_next_one_fills_them() {
        let fake = Fake::start(vec![Lose, Serve]).await;
        let mut rig = follow(&fake, &[FAMILY]);
        rig.answers_are(|a| a.len() == 1).await;
        rig.answers_are(|a| a.is_empty()).await;
        let got = rig.answers_are(|a| a.len() == 1).await;
        assert_eq!(events(&got, FAMILY).len(), 2);
        assert_eq!(fake.connects.lock().unwrap().len(), 2);
    }
}
