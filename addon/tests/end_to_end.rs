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

use addon::ha::states::States;
use addon::ha::{self, Home};
use addon::server::{self, Timing};
use addon::{home, shape};
use fake_ha::{Behaviour::Serve, Fake};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use link::{Change, Link};
use protocol::{Secret, Widget};
use tokio::net::TcpListener;
use tokio::sync::watch;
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

/// Starts the add-on's tasks against a fake that serves `zone`, and a client that dials it.
async fn start(zone: &str) -> Rig {
    let fake = Fake::start(vec![Serve]).await;
    fake.set_time_zone(zone);
    let begun = Instant::now();
    let start: Timestamp = START.parse().unwrap();
    let now = move || start + begun.elapsed();

    let (home_tx, home_rx) = watch::channel(Home::default());
    let (states, _) = watch::channel(States::default());
    let (zone_tx, zone_rx) = watch::channel(TimeZone::UTC);
    let (state_tx, state_rx) = watch::channel(None);
    let url = fake.url.clone();
    tokio::spawn(async move {
        ha::run(
            &url,
            Secret::new("invented-supervisor"),
            home_tx,
            states,
            vec![],
        )
        .await
    });
    tokio::spawn(home::run(home_rx, zone_tx, state_tx, now));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let expected = Secret::new(TOKEN);
    tokio::spawn(server::serve(
        listener,
        move |_, given| server::token_matches(&expected, given),
        state_rx,
        move || shape::context(&zone_rx.borrow(), now()),
        TIMING,
    ));
    Rig {
        fake,
        dates: dial(addr),
    }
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
                    tx.send(clock.today.date.to_string()).unwrap();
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
    advance(Duration::from_secs(2 * 3600 + 1)).await;
    assert_eq!(rig.next(REAL_WAIT).await.as_deref(), Some("9 December"));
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
    assert_eq!(rig.next(QUIET).await, None);
    // The tasks are alive: a zone the database knows is then shaped.
    rig.fake.set_time_zone("America/New_York");
    rig.fake.push_config_change();
    assert_eq!(rig.next(REAL_WAIT).await.as_deref(), Some("8 December"));
}
