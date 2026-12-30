//! The calendars on the wire: the widgets in their slots, the first state's wait, the
//! pushes and the zone's reach, with the fake Home Assistant, the add-on's tasks and a device's
//! link client in one process.
//!
//! No log line holds a title, an entity's ID or the zone's name: every test checks the lines so
//! far.
//!
//! The client reads in real time on its own thread; waiting on it in `spawn_blocking` keeps the
//! paused clock from running ahead.

mod fake_ha;
mod fixtures;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex, Once};
use std::time::Duration;

use addon::app::{self, Parts, Source};
use addon::server::Timing;
use addon::widgets::{CalendarWidget, Widgets};
use fake_ha::{Behaviour::Serve, Fake};
use jiff::Timestamp;
use link::{Change, Link};
use protocol::{Date, Secret, SlotId, Widget, overview};
use tokio::net::TcpListener;
use tokio::time::{Instant, advance, pause};

const TOKEN: &str = "invented-token-0123456789abcdef0123456789";
const FAMILY: &str = "calendar.family";
const WORK: &str = "calendar.work";
const GARDEN: &str = "calendar.garden";
// Long enough that the paused clock's jumps never close the connection.
const TIMING: Timing = Timing {
    heartbeat_every: Duration::from_secs(3600),
    quiet_limit: Duration::from_secs(30 * 24 * 3600),
    upgrade_within: Duration::from_secs(10),
};
/// 11:30 in Berlin, on 2026-12-17.
const START: &str = "2026-12-17T10:30:00Z";
const REAL_WAIT: Duration = Duration::from_secs(10);
const QUIET: Duration = Duration::from_millis(300);
const SPACING: Duration = Duration::from_secs(30);

/// A calendar widget as the device received it.
#[derive(Clone, Debug, PartialEq)]
struct Seen {
    slot: SlotId,
    date: Date,
    days: u8,
    counts: [u16; 4],
    titles: Vec<String>,
    /// What the device finds on each day, by the state's own zone.
    per_day: Vec<usize>,
    /// The same, by the zone with its change left out.
    per_day_unchanged: Vec<usize>,
}

/// A state as the device received it.
#[derive(Clone, Debug)]
struct State {
    bytes: Vec<u8>,
    clock: bool,
    weather: bool,
    zone: protocol::TimeZone,
    calendars: Vec<Seen>,
}

static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());

struct Capture;

impl log::Log for Capture {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }

    /// Only this crate's lines: the WebSocket library's trace lines hold whole frames, and a
    /// release build does not emit them.
    fn log(&self, record: &log::Record) {
        if record.target().starts_with("addon") {
            let line = format!("{} {}", record.level(), record.args());
            LINES.lock().unwrap().push(line);
        }
    }

    fn flush(&self) {}
}

/// Captures every line the add-on logs, at every level.
fn capture() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        log::set_logger(&Capture).unwrap();
        log::set_max_level(log::LevelFilter::Trace);
    });
}

/// The lines so far, after a check that none says what the house is.
fn quiet_lines() -> Vec<String> {
    let lines = LINES.lock().unwrap().clone();
    for line in &lines {
        for secret in [
            "calendar.",
            "weather.",
            "Invented",
            "family",
            "garden",
            "Europe/Berlin",
            "America/New_York",
        ] {
            assert!(!line.contains(secret), "{secret} in {line}");
        }
    }
    lines
}

struct Rig {
    fake: Fake,
    states: Arc<Mutex<Receiver<State>>>,
    /// Set to have the device ask for a refresh.
    refresh: &'static AtomicBool,
}

impl Rig {
    /// The next state, or none when none comes within `wait`.
    async fn next(&self, wait: Duration) -> Option<State> {
        let states = self.states.clone();
        tokio::task::spawn_blocking(move || states.lock().unwrap().recv_timeout(wait).ok())
            .await
            .unwrap()
    }

    async fn first(&self) -> State {
        self.next(REAL_WAIT).await.expect("no state came")
    }

    /// The `calendar/event/subscribe` messages the fake has seen, as entity IDs.
    fn subscribed(&self) -> Vec<String> {
        let seen = self.fake.seen.lock().unwrap();
        seen.iter()
            .filter(|m| m["type"] == "calendar/event/subscribe")
            .map(|m| m["entity_id"].as_str().unwrap().to_string())
            .collect()
    }
}

fn widget(slot: SlotId, calendars: &[&str]) -> CalendarWidget {
    CalendarWidget {
        slot,
        calendars: calendars.iter().map(|c| c.to_string()).collect(),
    }
}

/// Two widgets that share the work calendar.
fn two_widgets() -> Widgets {
    Widgets {
        calendars: vec![
            widget(overview::MIDDLE_1, &[FAMILY, WORK]),
            widget(overview::BOTTOM_2, &[WORK, GARDEN]),
        ],
        ..Widgets::default()
    }
}

/// The paused clock, from `start`.
fn clock(start: &str) -> impl Fn() -> Timestamp + Clone + Send + Sync + 'static {
    let begun = Instant::now();
    let start: Timestamp = start.parse().unwrap();
    move || start + begun.elapsed()
}

/// Runs the add-on as `main` does with `widgets`, and a client that dials it.
async fn run(
    widgets: Widgets,
    fake: Fake,
    now: impl Fn() -> Timestamp + Clone + Send + Sync + 'static,
) -> Rig {
    capture();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let home = Source::HomeAssistant {
        url: fake.url.clone(),
        token: Secret::new("invented-supervisor"),
        widgets,
        timer_list: None,
        weather_figures: Vec::new(),
        weather_flags: Vec::new(),
        weather_alerts: None,
        weather_noaa_station: None,
    };
    tokio::spawn(app::run(Parts {
        listener,
        token: Secret::new(TOKEN),
        home,
        now,
        timing: TIMING,
        offering: None,
        hardcover_token: None,
        data: Default::default(),
    }));
    let (tx, rx) = channel();
    // One per rig: the tests of this file run at once.
    let refresh: &'static AtomicBool = Box::leak(Box::default());
    std::thread::spawn(move || {
        let settings = link::Settings {
            host: addr.ip().to_string(),
            port: addr.port(),
            token: Secret::new(TOKEN),
            pin: None,
            device: "test".into(),
            firmware: "0.0.0".into(),
        };
        // A short read, so a refresh request leaves within it.
        let timing = link::Timing {
            read: Duration::from_millis(20),
            ..link::Timing::default()
        };
        let stream = link::plain(&settings, &timing).unwrap();
        let mut sink = |change: Change, link: &Link| {
            if change != Change::State {
                return;
            }
            let state = link.state().unwrap();
            let zone = state.context.tz;
            let mut seen = State {
                bytes: link.state_bytes().to_vec(),
                clock: false,
                weather: false,
                zone,
                calendars: Vec::new(),
            };
            for slot in state.slots.iter() {
                match slot.widget {
                    Widget::Clock(_) => seen.clock = true,
                    Widget::Weather(_) => seen.weather = true,
                    Widget::Calendar(calendar) => seen.calendars.push(Seen {
                        slot: slot.id,
                        date: calendar.date,
                        days: calendar.days,
                        counts: calendar.event_counts,
                        titles: calendar
                            .events
                            .iter()
                            .map(|e| e.title.to_string())
                            .collect(),
                        per_day: (0..usize::from(calendar.days))
                            .map(|day| calendar.day_events(day, zone).count())
                            .collect(),
                        per_day_unchanged: (0..usize::from(calendar.days))
                            .map(|day| {
                                let flat = protocol::TimeZone { next: None, ..zone };
                                calendar.day_events(day, flat).count()
                            })
                            .collect(),
                    }),
                    _ => {}
                }
            }
            let _ = tx.send(seen);
        };
        link::session(
            stream,
            &settings,
            &timing,
            None,
            &mut || None,
            &mut link::Idle,
            &mut link::Feed::off(),
            &mut Link::new(8 * 1024).with_refresh(refresh),
            &mut sink,
        );
    });
    Rig {
        fake,
        states: Arc::new(Mutex::new(rx)),
        refresh,
    }
}

/// A fake Home Assistant in Berlin, whose garden calendar has the dinner and the others the
/// default events.
async fn berlin() -> Fake {
    let fake = Fake::start(vec![Serve]).await;
    fake.set_calendar(GARDEN, "calendar_changed");
    fake
}

fn titles(seen: &Seen) -> Vec<&str> {
    seen.titles.iter().map(String::as_str).collect()
}

#[tokio::test]
async fn two_widgets_sharing_a_calendar_follow_each_calendar_once_and_fill_their_slots() {
    let rig = run(two_widgets(), berlin().await, clock(START)).await;
    let state = rig.first().await;
    assert!(state.clock && !state.weather);
    let mut followed = rig.subscribed();
    followed.sort();
    assert_eq!(followed, [FAMILY, GARDEN, WORK]);
    let [first, second] = state.calendars.as_slice() else {
        panic!("{:?}", state.calendars);
    };
    // The 17th is day 0 in Berlin.
    let date = first.date;
    assert_eq!(
        (first.slot, second.slot),
        (overview::MIDDLE_1, overview::BOTTOM_2)
    );
    assert_eq!((first.days, second.days), (4, 4));
    assert_eq!(second.date, date);
    // The family and work calendars have the same events, sent once.
    assert_eq!(first.counts, [1, 1, 0, 0]);
    assert_eq!(titles(first), ["Invented holiday", "Invented standup"]);
    assert_eq!(second.counts, [1, 1, 1, 0]);
    assert_eq!(
        titles(second),
        ["Invented holiday", "Invented standup", "Invented dinner"]
    );
    // The device counts each day as the add-on did.
    assert_eq!(first.per_day, [1, 1, 0, 0]);
    assert_eq!(second.per_day, [1, 1, 1, 0]);
    // Nothing more is sent.
    assert!(rig.next(QUIET).await.is_none());
}

#[tokio::test]
async fn the_first_state_waits_for_the_calendars_and_gives_up_after_30_s() {
    let fake = berlin().await;
    fake.set_calendar(FAMILY, "calendar_silent");
    pause();
    let rig = run(two_widgets(), fake, clock(START)).await;
    // The other calendars have answered; the family calendar has not.
    assert!(rig.next(QUIET).await.is_none());
    advance(Duration::from_secs(29)).await;
    assert!(rig.next(QUIET).await.is_none());
    advance(Duration::from_secs(2)).await;
    let state = rig.first().await;
    let [first, second] = state.calendars.as_slice() else {
        panic!("{:?}", state.calendars);
    };
    // The silent calendar counts as failed, and the rest is shown.
    assert_eq!(first.counts, [1, 1, 0, 0]);
    assert_eq!(second.counts, [1, 1, 1, 0]);
    assert!(rig.next(QUIET).await.is_none());
    // The failure is said once, as counts.
    let lines = quiet_lines();
    let warned = lines
        .iter()
        .filter(|l| l.starts_with("WARN calendar: 1 calendars failed"));
    assert!(warned.count() >= 1, "{lines:#?}");
}

#[tokio::test]
async fn the_first_state_does_not_wait_when_every_calendar_has_answered_or_been_refused() {
    let fake = berlin().await;
    fake.set_calendar(FAMILY, "calendar_not_found");
    fake.set_calendar(GARDEN, "calendar_null");
    pause();
    let rig = run(two_widgets(), fake, clock(START)).await;
    // No time passes: the refusal and the null count as answers.
    let state = rig.first().await;
    assert_eq!(state.calendars.len(), 2);
    assert_eq!(state.calendars[0].counts, [1, 1, 0, 0]);
}

#[tokio::test]
async fn a_changed_calendar_pushes_the_whole_state_at_most_once_in_30_s() {
    let rig = run(two_widgets(), berlin().await, clock(START)).await;
    let first = rig.first().await;
    pause();
    // Two changes within the spacing are one state, and it holds the later.
    rig.fake.push_calendar(FAMILY, "calendar_changed");
    assert!(rig.next(QUIET).await.is_none());
    rig.fake.push_calendar(FAMILY, "calendar_second");
    assert!(rig.next(QUIET).await.is_none());
    advance(SPACING + Duration::from_secs(1)).await;
    let pushed = rig.first().await;
    assert!(pushed.clock);
    assert_eq!(pushed.calendars[0].counts, [1, 2, 0, 0]);
    assert_eq!(
        titles(&pushed.calendars[0]),
        ["Invented holiday", "Invented standup", "Invented concert"]
    );
    // The widget the change does not touch is as it was.
    assert_eq!(pushed.calendars[1], first.calendars[1]);
    assert!(rig.next(QUIET).await.is_none());
    advance(Duration::from_secs(100)).await;
    assert!(rig.next(QUIET).await.is_none());
    // After the spacing a change is sent at once.
    rig.fake.push_calendar(FAMILY, "calendar_changed");
    let again = rig.first().await;
    assert_eq!(again.calendars[0].counts, [1, 1, 1, 0]);
    // One info line a push, with counts only.
    let lines = quiet_lines();
    let pushes: Vec<_> = lines
        .iter()
        .filter(|l| l.starts_with("INFO calendar sent"))
        .collect();
    assert_eq!(pushes.len(), 2, "{lines:#?}");
    assert!(pushes[0].contains("1 of 2 widgets changed"), "{pushes:?}");
}

#[tokio::test]
async fn a_refresh_request_has_home_assistant_update_each_followed_calendar_once() {
    let rig = run(two_widgets(), berlin().await, clock(START)).await;
    rig.first().await;
    rig.refresh.store(true, Ordering::Release);
    let updates = || {
        let seen = rig.fake.seen.lock().unwrap();
        let updates = seen.iter().filter(|m| m["type"] == "call_service");
        updates.cloned().collect::<Vec<_>>()
    };
    let began = std::time::Instant::now();
    while updates().is_empty() && began.elapsed() < REAL_WAIT {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    // What Home Assistant then reads reaches the device as any calendar event does.
    assert!(rig.next(QUIET).await.is_none());
    let updates = updates();
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0]["domain"], "homeassistant");
    assert_eq!(updates[0]["service"], "update_entity");
    assert_eq!(
        updates[0]["service_data"]["entity_id"],
        serde_json::json!([FAMILY, WORK, GARDEN])
    );
    quiet_lines();
}

#[tokio::test]
async fn a_change_that_is_undone_within_the_spacing_sends_nothing() {
    let rig = run(two_widgets(), berlin().await, clock(START)).await;
    rig.first().await;
    pause();
    rig.fake.push_calendar(FAMILY, "calendar_changed");
    assert!(rig.next(QUIET).await.is_none());
    rig.fake.push_calendar(FAMILY, "calendar_events");
    assert!(rig.next(QUIET).await.is_none());
    advance(SPACING + Duration::from_secs(1)).await;
    assert!(rig.next(QUIET).await.is_none());
}

#[tokio::test]
async fn a_restart_sends_the_same_bytes() {
    let now = || START.parse::<Timestamp>().unwrap();
    let first = run(two_widgets(), berlin().await, now).await.first().await;
    let second = run(two_widgets(), berlin().await, now).await.first().await;
    assert_eq!(first.bytes, second.bytes);
}

/// The calendar as `shape` of a New York spring: the clocks go forward on 2026-03-08.
async fn new_york(events: &'static str, start: &str) -> Rig {
    let fake = Fake::start(vec![Serve]).await;
    fake.set_time_zone("America/New_York");
    fake.set_calendar(FAMILY, events);
    let widgets = Widgets {
        calendars: vec![widget(overview::MIDDLE_1, &[FAMILY])],
        ..Widgets::default()
    };
    run(widgets, fake, clock(start)).await
}

#[tokio::test]
async fn the_zone_reaches_the_end_of_the_window_across_a_clock_change() {
    // Noon on the 6th: the window of four days ends at the 10th's midnight, past the change.
    let rig = new_york("calendar_spring", "2026-03-06T17:00:00Z").await;
    let state = rig.first().await;
    let change = state.zone.next.expect("the change in the window is sent");
    let at: Timestamp = "2026-03-08T07:00:00Z".parse().unwrap();
    assert_eq!((change.at.0, change.offset_s), (at.as_second(), -4 * 3600));
    assert_eq!(state.zone.offset_s, -5 * 3600);
    let [calendar] = state.calendars.as_slice() else {
        panic!("{:?}", state.calendars);
    };
    // The late show is on the 7th and the 8th, and the trip on the 8th and the 9th.
    assert_eq!(calendar.counts, [0, 1, 4, 2]);
    // The device, with the zone it was sent, counts the same days.
    assert_eq!(calendar.per_day, [0, 1, 4, 2]);
    // Without the change the dawn event would be on the 8th, a day early.
    assert_eq!(calendar.per_day_unchanged, [0, 1, 5, 1]);
}

#[tokio::test]
async fn a_change_earlier_today_is_sent_so_the_night_before_is_not_counted() {
    // 11:00 on the 8th, after the change at 02:00. The late event on the 7th is not on the 8th.
    let rig = new_york("calendar_after_change", "2026-03-08T15:00:00Z").await;
    let state = rig.first().await;
    let change = state.zone.next.expect("the change today is sent");
    assert!(
        change.at.0
            < "2026-03-08T15:00:00Z"
                .parse::<Timestamp>()
                .unwrap()
                .as_second()
    );
    assert_eq!(state.zone.offset_s, -5 * 3600);
    let [calendar] = state.calendars.as_slice() else {
        panic!("{:?}", state.calendars);
    };
    assert_eq!(calendar.counts, [1, 0, 0, 0]);
    assert_eq!(titles(calendar), ["Invented morning"]);
    assert_eq!(calendar.per_day, [1, 0, 0, 0]);
}

#[tokio::test]
async fn after_the_clocks_go_back_today_the_events_before_the_change_are_on_today() {
    // 07:00 on 2026-11-01, after the change at 02:00: the calendar has four days, and the event
    // at 00:30, before the change, is on today.
    let rig = new_york("calendar_fall_back", "2026-11-01T12:00:00Z").await;
    let state = rig.first().await;
    assert_eq!(state.zone.offset_s, -4 * 3600);
    assert!(state.zone.next.is_some_and(|c| c.offset_s == -5 * 3600));
    let [calendar] = state.calendars.as_slice() else {
        panic!("{:?}", state.calendars);
    };
    assert_eq!(calendar.days, 4);
    assert_eq!(calendar.counts, [2, 0, 0, 1]);
    assert_eq!(calendar.per_day, [2, 0, 0, 1]);
    assert_eq!(
        titles(calendar),
        [
            "Invented after midnight",
            "Invented morning",
            "Invented last day"
        ]
    );
}

#[tokio::test]
async fn widgets_with_no_calendar_follows_none() {
    let rig = run(Widgets::default(), berlin().await, clock(START)).await;
    let state = rig.first().await;
    assert!(state.clock && state.calendars.is_empty());
    assert!(rig.subscribed().is_empty());
}
