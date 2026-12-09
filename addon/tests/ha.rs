mod fake_ha;

use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use addon::ha::session::{Event, Fail, Session};
use addon::ha::{Fatal, House, run};
use fake_ha::{Behaviour::*, Fake, fixture};
use protocol::Secret;
use tokio::sync::watch;
use tokio::task::{JoinHandle, yield_now};
use tokio::time::{Instant, advance};

const TOKEN: &str = "invented-token-0123456789abcdef0123456789";

fn start(fake: &Fake) -> (tokio::task::JoinHandle<Fatal>, watch::Receiver<House>) {
    let (tx, rx) = watch::channel(House::default());
    let url = fake.url.clone();
    (
        tokio::spawn(async move { run(&url, Secret::new(TOKEN), tx).await }),
        rx,
    )
}

async fn zone_is(rx: &mut watch::Receiver<House>, zone: &str) {
    rx.wait_for(|h| h.time_zone.as_deref() == Some(zone))
        .await
        .unwrap();
}

/// The seconds between each connection and the one before.
fn gaps(fake: &Fake) -> Vec<u64> {
    let at = fake.connects.lock().unwrap();
    at.windows(2).map(|w| (w[1] - w[0]).as_secs()).collect()
}

/// Keeps the runtime busy, so the paused clock moves only through `pass`. Left idle, the
/// runtime jumps the clock ahead while a socket's bytes are still in flight.
fn hold_clock() {
    tokio::spawn(async {
        loop {
            std::thread::sleep(Duration::from_micros(200));
            yield_now().await;
        }
    });
}

/// Lets the sockets and tasks run to a standstill.
async fn settle() {
    for _ in 0..10 {
        std::thread::sleep(Duration::from_millis(1));
        yield_now().await;
    }
}

/// Moves the clock on by `secs`, a second at a time.
async fn pass(secs: u64) {
    for _ in 0..secs {
        settle().await;
        advance(Duration::from_secs(1)).await;
    }
    settle().await;
}

async fn until_connects(fake: &Fake, n: usize) {
    while fake.connects.lock().unwrap().len() < n {
        pass(1).await;
    }
}

async fn ended(task: JoinHandle<Fatal>) -> Fatal {
    while !task.is_finished() {
        pass(1).await;
    }
    task.await.unwrap()
}

#[tokio::test(start_paused = true)]
async fn sign_in_then_the_config_gives_the_time_zone() {
    hold_clock();
    let fake = Fake::start(vec![Serve]).await;
    let (_task, mut house) = start(&fake);
    zone_is(&mut house, "Europe/Berlin").await;
    assert!(house.borrow().connected);
    let seen = fake.seen.lock().unwrap();
    assert_eq!(seen[0]["type"], "auth", "{seen:?}");
    assert_eq!(seen[0]["access_token"], TOKEN);
    assert_eq!(
        (seen[1]["id"].clone(), seen[1]["type"].clone()),
        (1.into(), "get_config".into())
    );
    assert_eq!(
        (seen[2]["id"].clone(), seen[2]["event_type"].clone()),
        (2.into(), "core_config_updated".into())
    );
}

#[tokio::test(start_paused = true)]
async fn a_refused_token_ends_it_for_good() {
    hold_clock();
    let fake = Fake::start(vec![Refuse]).await;
    let (task, house) = start(&fake);
    assert_eq!(ended(task).await, Fatal::TokenRefused);
    assert!(!house.borrow().connected);
    assert_eq!(fake.connects.lock().unwrap().len(), 1);
}

#[test]
fn an_error_result_is_an_error() {
    let token = Secret::new(TOKEN);
    let now = Instant::now();
    let mut session = Session::new(&token, now);
    session
        .on_text(&fixture("auth_required", 0).to_string(), now)
        .unwrap();
    let signed_in = session
        .on_text(&fixture("auth_ok", 0).to_string(), now)
        .unwrap();
    assert_eq!(signed_in.events, [Event::SignedIn]);
    let Err(Fail::Broken(why)) = session.on_text(&fixture("error_result", 1).to_string(), now)
    else {
        panic!("an error result must fail");
    };
    assert!(why.contains("Unknown command."), "{why}");
}

#[tokio::test(start_paused = true)]
async fn a_config_change_is_read_again() {
    hold_clock();
    let fake = Fake::start(vec![Serve]).await;
    let (_task, mut house) = start(&fake);
    zone_is(&mut house, "Europe/Berlin").await;
    fake.set_time_zone("America/New_York");
    fake.push_config_change();
    zone_is(&mut house, "America/New_York").await;
    let types = fake.seen_types();
    assert_eq!(types.iter().filter(|t| *t == "get_config").count(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_dropped_socket_comes_back_after_1_2_4_s() {
    hold_clock();
    // The fourth connection signs in and closes, so the fifth waits 1 s again.
    let fake = Fake::start(vec![Drop, Drop, Drop, SignInThenClose, Drop]).await;
    let (_task, _house) = start(&fake);
    until_connects(&fake, 5).await;
    assert_eq!(gaps(&fake), [1, 2, 4, 1]);
}

#[tokio::test(start_paused = true)]
async fn a_silent_server_is_left() {
    hold_clock();
    let fake = Fake::start(vec![Mute]).await;
    let (_task, _house) = start(&fake);
    until_connects(&fake, 2).await;
    // 30 s without an answer to get_config, then the 1 s retry.
    assert_eq!(gaps(&fake), [31]);
}

#[tokio::test(start_paused = true)]
async fn only_reads_are_sent() {
    hold_clock();
    let fake = Fake::start(vec![Serve]).await;
    let (_task, mut house) = start(&fake);
    zone_is(&mut house, "Europe/Berlin").await;
    fake.push_config_change();
    pass(100).await;
    let types = fake.seen_types();
    assert!(types.iter().any(|t| t == "ping"), "{types:?}");
    for t in &types {
        assert!(
            ["auth", "get_config", "subscribe_events", "ping"].contains(&t.as_str()),
            "{t}"
        );
    }
}

static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());

struct Capture;

impl log::Log for Capture {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }
    fn log(&self, record: &log::Record) {
        LINES
            .lock()
            .unwrap()
            .push(format!("{}: {}", record.level(), record.args()));
    }
    fn flush(&self) {}
}

#[tokio::test(start_paused = true)]
async fn the_token_is_in_no_log_line() {
    hold_clock();
    static ONCE: OnceLock<()> = OnceLock::new();
    ONCE.get_or_init(|| {
        log::set_logger(&Capture).unwrap();
        // What the add-on sets; tungstenite's own trace lines carry frame bodies, token included.
        log::set_max_level(log::LevelFilter::Info);
    });
    // A refused connection, a silent one, a sign-in that closes, and the refusal.
    let fake = Fake::start(vec![Drop, Mute, SignInThenClose, Refuse]).await;
    let (task, _house) = start(&fake);
    assert_eq!(ended(task).await, Fatal::TokenRefused);
    let lines = LINES.lock().unwrap();
    assert!(lines.len() >= 3, "{lines:?}");
    assert!(lines.iter().all(|l| !l.contains(TOKEN)), "{lines:?}");
    assert!(!format!("{:?}", Secret::new(TOKEN)).contains(TOKEN));
}
