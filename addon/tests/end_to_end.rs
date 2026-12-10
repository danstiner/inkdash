//! The fake Home Assistant, the add-on's tasks and a device's link client, in one process.
//!
//! The clock is paused once the first state is in. The client reads in real time on its own
//! thread; waiting on it in `spawn_blocking` keeps the paused clock from running ahead.

mod fake_ha;
mod fixtures;

use std::net::SocketAddr;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use addon::app::{self, Parts, Source};
use addon::ha::Home;
use addon::server::Timing;
use fake_ha::{Behaviour::Serve, Fake};
use jiff::Timestamp;
use link::{Change, Link};
use protocol::{Secret, Widget};
use tokio::net::TcpListener;
use tokio::time::{Instant, advance, pause};

const TOKEN: &str = "invented-token-0123456789abcdef0123456789";
// Long enough that the paused clock's jumps never close the connection.
const TIMING: Timing = Timing {
    heartbeat_every: Duration::from_secs(3600),
    quiet_limit: Duration::from_secs(30 * 24 * 3600),
    upgrade_within: Duration::from_secs(10),
};
/// Still the 8th in New York; its midnight is two hours on.
const START: &str = "2025-12-09T03:00:00Z";
const REAL_WAIT: Duration = Duration::from_secs(10);
const QUIET: Duration = Duration::from_millis(300);

struct Rig {
    fake: Fake,
    /// The date the clock calls today, as each state arrives.
    dates: Arc<Mutex<Receiver<String>>>,
}

/// The paused clock, from `START`.
fn clock() -> impl Fn() -> Timestamp + Clone + Send + Sync + 'static {
    let begun = Instant::now();
    let start: Timestamp = START.parse().unwrap();
    move || start + begun.elapsed()
}

/// Runs the add-on as `main` does, and a client that dials it.
async fn run_with(source: impl FnOnce(&Fake) -> Source, fake: Fake) -> Rig {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let home = source(&fake);
    tokio::spawn(app::run(Parts {
        listener,
        token: Secret::new(TOKEN),
        home,
        now: clock(),
        timing: TIMING,
    }));
    Rig {
        fake,
        dates: dial(addr),
    }
}

/// Starts against a fake Home Assistant that serves `zone`.
async fn start(zone: &str) -> Rig {
    let fake = Fake::start(vec![Serve]).await;
    fake.set_time_zone(zone);
    run_with(
        |fake| Source::HomeAssistant {
            url: fake.url.clone(),
            token: Secret::new("invented-supervisor"),
        },
        fake,
    )
    .await
}

/// A device on its own thread; each new state's date goes to the receiver.
fn dial(addr: SocketAddr) -> Arc<Mutex<Receiver<String>>> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let settings = link::Settings {
            host: addr.ip().to_string(),
            port: addr.port(),
            token: Secret::new(TOKEN),
            pin: None,
            device: "test".into(),
            firmware: "0.0.0".into(),
        };
        let timing = link::Timing::default();
        let stream = link::plain(&settings, &timing).unwrap();
        let mut sink = |change: Change, link: &Link| {
            if change != Change::State {
                return;
            }
            let state = link.state().unwrap();
            for slot in state.slots.iter() {
                if let Widget::Clock(clock) = slot.widget {
                    let _ = tx.send(clock.today.date.to_string());
                }
            }
        };
        link::session(
            stream,
            &settings,
            &timing,
            &mut Link::new(8 * 1024),
            &mut sink,
        );
    });
    Arc::new(Mutex::new(rx))
}

impl Rig {
    /// The next date, or none if nothing arrives within `wait`.
    async fn next(&self, wait: Duration) -> Option<String> {
        let dates = self.dates.clone();
        tokio::task::spawn_blocking(move || dates.lock().unwrap().recv_timeout(wait).ok())
            .await
            .unwrap()
    }
}

#[tokio::test]
async fn the_homes_date_reaches_a_device() {
    let rig = start("America/New_York").await;
    assert_eq!(rig.next(REAL_WAIT).await.as_deref(), Some("8 December"));
}

#[tokio::test]
async fn midnight_sends_the_next_day_once() {
    let rig = start("America/New_York").await;
    assert_eq!(rig.next(REAL_WAIT).await.as_deref(), Some("8 December"));
    pause();
    advance(Duration::from_secs(2 * 3600 + 2)).await;
    assert_eq!(rig.next(REAL_WAIT).await.as_deref(), Some("9 December"));
    assert_eq!(rig.next(QUIET).await, None);
    advance(Duration::from_secs(120)).await;
    assert_eq!(rig.next(QUIET).await, None);
    // The next midnight is a day on.
    advance(Duration::from_secs(23 * 3600)).await;
    assert_eq!(rig.next(QUIET).await, None);
}

#[tokio::test]
async fn a_new_time_zone_sends_a_new_state() {
    let rig = start("America/New_York").await;
    assert_eq!(rig.next(REAL_WAIT).await.as_deref(), Some("8 December"));
    // Already the 9th in Kolkata.
    rig.fake.set_time_zone("Asia/Kolkata");
    rig.fake.push_config_change();
    assert_eq!(rig.next(REAL_WAIT).await.as_deref(), Some("9 December"));
}

#[tokio::test]
async fn an_unknown_time_zone_sends_nothing() {
    let rig = start("Not/A_Zone").await;
    // The config was asked for: auth, subscription and config.
    while rig.fake.seen.lock().unwrap().len() < 3 {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(rig.next(QUIET).await, None);
    // The tasks are alive: a zone the database knows is then shaped.
    rig.fake.set_time_zone("America/New_York");
    rig.fake.push_config_change();
    assert_eq!(rig.next(REAL_WAIT).await.as_deref(), Some("8 December"));
}

#[tokio::test]
async fn a_home_change_mid_wait_does_not_move_midnight() {
    let rig = start("America/New_York").await;
    assert_eq!(rig.next(REAL_WAIT).await.as_deref(), Some("8 December"));
    pause();
    advance(Duration::from_secs(3600)).await;
    // The same zone again: Home changes, the day does not.
    rig.fake.push_config_change();
    assert_eq!(rig.next(QUIET).await, None);
    advance(Duration::from_secs(3600 + 2)).await;
    assert_eq!(rig.next(REAL_WAIT).await.as_deref(), Some("9 December"));
}

#[tokio::test]
async fn a_fixed_home_needs_no_home_assistant() {
    let fake = Fake::start(vec![Serve]).await;
    let rig = run_with(
        |_| {
            Source::Fixed(Home {
                connected: true,
                time_zone: Some("Asia/Kolkata".into()),
            })
        },
        fake,
    )
    .await;
    assert_eq!(rig.next(REAL_WAIT).await.as_deref(), Some("9 December"));
    assert!(rig.fake.seen.lock().unwrap().is_empty());
}
