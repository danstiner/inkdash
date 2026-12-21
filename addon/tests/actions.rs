//! A device's actions, end to end over a socket: the table, the times, one at a time for a
//! target, and the home rule.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::time::Duration;

use addon::actions::{Actions, Bulk, Handled, Kind, READ_WITHIN, WRITE_WITHIN};
use addon::server::{Encoded, Server, Timing, token_matches};
use futures_util::{SinkExt, StreamExt};
use protocol::cooking::RecipeId;
use protocol::{
    Act, ActResult, Acted, Action, CURRENT, Context, FromDevice, Hello, Read, Secret, TimeZone,
    ToDevice, UtcMillis, decode, encode,
};
use tokio::io::{DuplexStream, duplex};
use tokio::sync::watch;
use tokio::time::{Instant, sleep, timeout};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::http::Request;
use tokio_tungstenite::{WebSocketStream, client_async};

const TOKEN: &str = "invented-token-0123456789abcdef0123456789";
const TIMING: Timing = Timing {
    heartbeat_every: Duration::from_secs(600),
    quiet_limit: Duration::from_secs(1800),
    upgrade_within: Duration::from_secs(10),
};

type Client = WebSocketStream<DuplexStream>;

fn context() -> Context {
    Context {
        now: UtcMillis(7),
        tz: TimeZone {
            offset_s: 0,
            next: None,
        },
    }
}

async fn connect(actions: Actions) -> Client {
    let (states, rx) = watch::channel(None);
    tokio::spawn(async move {
        let _states = states;
        std::future::pending::<()>().await
    });
    connect_on(actions, rx).await
}

type Rig = Arc<Server<fn(&Hello, &Secret) -> bool, fn() -> Context>>;

async fn connect_on(actions: Actions, rx: watch::Receiver<Encoded>) -> Client {
    join(&rig(actions, rx)).await
}

fn rig(actions: Actions, rx: watch::Receiver<Encoded>) -> Rig {
    fn allow(_: &Hello, token: &Secret) -> bool {
        token_matches(&Secret::new(TOKEN), token)
    }
    let server = Server::new(
        allow as fn(&Hello, &Secret) -> bool,
        rx,
        context as fn() -> Context,
        TIMING,
    )
    .actions(actions);
    Arc::new(server)
}

/// A new connection of the same device to `server`.
async fn join(server: &Rig) -> Client {
    let server = server.clone();
    let (near, far) = duplex(64 * 1024);
    tokio::spawn(async move { server.handle(far).await });
    let hello = Hello {
        protocol: CURRENT,
        device: "inkdash-a1b2c3".into(),
        firmware: "0.0.0".into(),
    };
    let mut request = Request::builder()
        .uri("ws://house/live")
        .header("Host", "house")
        .header("Connection", "Upgrade")
        .header("Upgrade", "websocket")
        .header("Sec-WebSocket-Version", "13")
        .header(
            "Sec-WebSocket-Key",
            tokio_tungstenite::tungstenite::handshake::client::generate_key(),
        )
        .header("Authorization", format!("Bearer {TOKEN}"));
    for (name, value) in hello.headers() {
        request = request.header(name, value);
    }
    client_async(request.body(()).unwrap(), near)
        .await
        .expect("upgrade")
        .0
}

async fn ask(ws: &mut Client, seq: u16, action: Action) {
    let frame = encode(&FromDevice::Act(Act { seq, action }));
    ws.send(Message::Binary(frame.into())).await.unwrap();
}

/// The next answer, and when it came after `since`.
async fn answer(ws: &mut Client, since: Instant) -> (Acted, Duration) {
    loop {
        let Message::Binary(bytes) = ws.next().await.expect("open").expect("frame") else {
            continue;
        };
        if let Ok(Read::Message(ToDevice::Acted(acted))) = decode::<ToDevice>(&bytes) {
            return (acted, since.elapsed());
        }
    }
}

/// Whether no answer arrives within `wait`.
async fn quiet_for(ws: &mut Client, wait: Duration) -> bool {
    timeout(wait, answer(ws, Instant::now())).await.is_err()
}

fn recipe(n: u8) -> RecipeId {
    RecipeId([n; 16])
}

fn cookbook() -> Action {
    Action::Cookbook { held: None }
}

fn after(wait: Duration, result: ActResult) -> impl Fn(Action, Bulk) -> Handled + Send + Sync {
    move |_, _| {
        Box::pin(async move {
            sleep(wait).await;
            result
        })
    }
}

fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

#[tokio::test(start_paused = true)]
async fn a_handler_that_works_answers_done() {
    let mut ws = connect(Actions::canned(false)).await;
    let start = Instant::now();
    ask(&mut ws, 7, cookbook()).await;
    let (acted, at) = answer(&mut ws, start).await;
    assert_eq!(
        acted,
        Acted {
            seq: 7,
            result: ActResult::Done
        }
    );
    assert!(at < secs(1));
}

#[tokio::test(start_paused = true)]
async fn a_handler_that_fails_answers_its_reason() {
    let mut ws = connect(Actions::canned(false)).await;
    let start = Instant::now();
    ask(
        &mut ws,
        9,
        Action::Recipe {
            id: recipe(1),
            held: Some(3),
        },
    )
    .await;
    let (acted, _) = answer(&mut ws, start).await;
    assert_eq!(
        acted,
        Acted {
            seq: 9,
            result: ActResult::Home
        }
    );
}

#[tokio::test(start_paused = true)]
async fn a_handler_that_never_answers_is_silent_until_its_time_is_out() {
    let mut ws = connect(Actions::canned(false)).await;
    let start = Instant::now();
    ask(
        &mut ws,
        4,
        Action::Photo {
            id: recipe(2),
            rev: 1,
        },
    )
    .await;
    assert!(
        quiet_for(&mut ws, READ_WITHIN - secs(1)).await,
        "nothing before the time"
    );
    let (acted, at) = answer(&mut ws, start).await;
    assert_eq!(acted.result, ActResult::TimedOut);
    assert_eq!(acted.seq, 4);
    assert_eq!(at, READ_WITHIN, "a read has 30 s from arrival");
    assert!(
        READ_WITHIN < secs(40),
        "inside the device's wait for a read"
    );
    assert!(
        WRITE_WITHIN < secs(20),
        "inside the device's wait for a write"
    );
}

#[tokio::test(start_paused = true)]
async fn two_targets_run_side_by_side() {
    let actions = Actions::new(false).on(Kind::Pause, false, |action, _| {
        let slow = matches!(action, Action::Pause { id: 1 });
        Box::pin(async move {
            if slow {
                sleep(secs(5)).await;
            }
            ActResult::Done
        })
    });
    let mut ws = connect(actions).await;
    let start = Instant::now();
    ask(&mut ws, 1, Action::Pause { id: 1 }).await;
    ask(&mut ws, 2, Action::Pause { id: 2 }).await;
    let (first, at) = answer(&mut ws, start).await;
    assert_eq!(first.seq, 2, "the quick one does not wait for the slow one");
    assert!(at < secs(1));
    let (second, at) = answer(&mut ws, start).await;
    assert_eq!(second.seq, 1);
    assert_eq!(at, secs(5));
}

#[tokio::test(start_paused = true)]
async fn a_second_action_on_one_target_waits_for_the_first() {
    let actions = Actions::new(false)
        .on(Kind::Pause, false, after(secs(5), ActResult::Done))
        .on(Kind::Dismiss, false, after(secs(1), ActResult::Done));
    let mut ws = connect(actions).await;
    let start = Instant::now();
    ask(&mut ws, 1, Action::Pause { id: 3 }).await;
    ask(&mut ws, 2, Action::Dismiss { id: 3 }).await;
    let (first, at) = answer(&mut ws, start).await;
    assert_eq!((first.seq, at), (1, secs(5)));
    let (second, at) = answer(&mut ws, start).await;
    assert_eq!((second.seq, at), (2, secs(6)), "it ran after the first");
}

#[tokio::test(start_paused = true)]
async fn the_wait_for_a_target_counts_against_the_actions_own_time() {
    let actions = Actions::new(false)
        .on(Kind::Pause, false, after(secs(8), ActResult::Done))
        .on(Kind::Resume, false, after(secs(8), ActResult::Done));
    let mut ws = connect(actions).await;
    let start = Instant::now();
    ask(&mut ws, 1, Action::Pause { id: 3 }).await;
    ask(&mut ws, 2, Action::Resume { id: 3 }).await;
    let (first, at) = answer(&mut ws, start).await;
    assert_eq!((first.seq, first.result, at), (1, ActResult::Done, secs(8)));
    let (second, at) = answer(&mut ws, start).await;
    assert_eq!(
        (second.seq, second.result, at),
        (2, ActResult::TimedOut, WRITE_WITHIN)
    );
}

#[tokio::test(start_paused = true)]
async fn a_home_handler_is_refused_without_tls_and_never_runs() {
    let ran = Arc::new(AtomicUsize::new(0));
    let table = |tls| {
        let ran = ran.clone();
        Actions::new(tls).on(Kind::StartTimer, true, move |_, _| {
            ran.fetch_add(1, SeqCst);
            Box::pin(async { ActResult::Done })
        })
    };
    let start_timer = Action::StartTimer {
        key: 5,
        step: 0,
        seconds: 60,
    };

    let mut plain = connect(table(false)).await;
    ask(&mut plain, 1, start_timer).await;
    let (acted, _) = answer(&mut plain, Instant::now()).await;
    assert_eq!(acted.result, ActResult::NotAllowed);
    assert_eq!(ran.load(SeqCst), 0);

    let mut secure = connect(table(true)).await;
    ask(&mut secure, 1, start_timer).await;
    let (acted, _) = answer(&mut secure, Instant::now()).await;
    assert_eq!(acted.result, ActResult::Done);
    assert_eq!(ran.load(SeqCst), 1);
}

#[tokio::test(start_paused = true)]
async fn a_kind_with_no_handler_and_a_kind_nobody_knows_are_unknown() {
    let mut ws = connect(Actions::canned(false)).await;
    ask(&mut ws, 1, Action::Pause { id: 1 }).await;
    ask(&mut ws, 2, Action::Unknown { kind: 99 }).await;
    let mut got = [
        answer(&mut ws, Instant::now()).await.0,
        answer(&mut ws, Instant::now()).await.0,
    ];
    got.sort_by_key(|a| a.seq);
    assert_eq!(
        got.map(|a| (a.seq, a.result)),
        [(1, ActResult::Unknown), (2, ActResult::Unknown)]
    );
}

#[tokio::test(start_paused = true)]
async fn a_ninth_running_action_is_refused() {
    let actions = Actions::new(false).on(Kind::Pause, false, after(secs(5), ActResult::Done));
    let mut ws = connect(actions).await;
    let start = Instant::now();
    for id in 0..9 {
        ask(&mut ws, id, Action::Pause { id }).await;
    }
    let (refused, at) = answer(&mut ws, start).await;
    assert_eq!((refused.seq, refused.result), (8, ActResult::NotAllowed));
    assert!(at < secs(1));
    for _ in 0..8 {
        assert_eq!(answer(&mut ws, start).await.0.result, ActResult::Done);
    }
}

/// The kinds of the next `n` frames after the first state: `'b'` bulk, `'s'` state, `'a'` answer.
async fn frames(ws: &mut Client, n: usize) -> Vec<char> {
    let mut seen = Vec::new();
    while seen.len() < n {
        let Message::Binary(bytes) = ws.next().await.expect("open").expect("frame") else {
            continue;
        };
        match decode::<ToDevice>(&bytes) {
            Ok(Read::Message(ToDevice::Cookbook(_))) => seen.push('b'),
            Ok(Read::Message(ToDevice::State(_))) => seen.push('s'),
            Ok(Read::Message(ToDevice::Acted(_))) => seen.push('a'),
            _ => {}
        }
    }
    seen
}

#[tokio::test(start_paused = true)]
async fn a_handlers_bulk_message_arrives_before_its_done() {
    let mut ws = connect(Actions::canned(false)).await;
    ask(&mut ws, 1, cookbook()).await;
    assert_eq!(frames(&mut ws, 2).await, ['b', 'a']);
}

#[tokio::test(start_paused = true)]
async fn a_state_changed_by_a_write_arrives_before_its_done() {
    let (tx, rx) = watch::channel(None::<Arc<[u8]>>);
    let tx = Arc::new(tx);
    let actions = Actions::new(false).on(Kind::Pause, false, move |_, _| {
        let tx = tx.clone();
        Box::pin(async move {
            let next = protocol::DashState {
                context: context(),
                layout: protocol::LayoutId(2),
                slots: protocol::Slots::from(Vec::new()),
                locale: None,
            };
            tx.send_replace(Some(encode(&ToDevice::State(next)).into()));
            ActResult::Done
        })
    });
    let mut ws = connect_on(actions, rx).await;
    ask(&mut ws, 1, Action::Pause { id: 1 }).await;
    assert_eq!(frames(&mut ws, 2).await, ['s', 'a']);
}

#[tokio::test(start_paused = true)]
async fn a_timed_out_write_keeps_its_target_until_it_ends() {
    let order = Arc::new(std::sync::Mutex::new(Vec::new()));
    let first = order.clone();
    let second = order.clone();
    let actions = Actions::new(false)
        .on(Kind::Pause, false, move |_, _| {
            let first = first.clone();
            Box::pin(async move {
                sleep(secs(12)).await;
                first.lock().unwrap().push("pause ended");
                ActResult::Done
            })
        })
        .on(Kind::Dismiss, false, move |_, _| {
            let second = second.clone();
            Box::pin(async move {
                second.lock().unwrap().push("dismiss ran");
                ActResult::Done
            })
        });
    let mut ws = connect(actions).await;
    let start = Instant::now();
    ask(&mut ws, 1, Action::Pause { id: 3 }).await;
    ask(&mut ws, 2, Action::Dismiss { id: 3 }).await;
    let (a, at) = answer(&mut ws, start).await;
    assert_eq!(
        (a.seq, a.result, at),
        (1, ActResult::TimedOut, WRITE_WITHIN)
    );
    let (b, _) = answer(&mut ws, start).await;
    assert_eq!((b.seq, b.result), (2, ActResult::TimedOut));
    sleep(secs(5)).await;
    assert_eq!(
        *order.lock().unwrap(),
        ["pause ended"],
        "the write ran to its end, and the late one never ran"
    );
}

#[tokio::test(start_paused = true)]
async fn a_write_runs_to_its_end_when_the_device_goes() {
    let ended = Arc::new(AtomicUsize::new(0));
    let flag = ended.clone();
    let actions = Actions::new(false).on(Kind::Pause, false, move |_, _| {
        let flag = flag.clone();
        Box::pin(async move {
            sleep(secs(3)).await;
            flag.fetch_add(1, SeqCst);
            ActResult::Done
        })
    });
    let mut ws = connect(actions).await;
    ask(&mut ws, 1, Action::Pause { id: 1 }).await;
    sleep(secs(1)).await;
    drop(ws);
    sleep(secs(5)).await;
    assert_eq!(ended.load(SeqCst), 1);
}

#[tokio::test(start_paused = true)]
async fn a_panicking_handler_is_not_blamed_on_the_home() {
    let actions = Actions::new(false).on(Kind::Pause, false, |_, _| {
        Box::pin(async { panic!("a bug") })
    });
    let mut ws = connect(actions).await;
    ask(&mut ws, 1, Action::Pause { id: 1 }).await;
    let (acted, _) = answer(&mut ws, Instant::now()).await;
    assert_eq!(acted.result, ActResult::TimedOut);
}

#[test]
#[should_panic(expected = "has a handler")]
fn a_kind_registered_twice_panics() {
    let _ = Actions::canned(false).on(Kind::Cookbook, false, |_, _| {
        Box::pin(async { ActResult::Done })
    });
}

#[tokio::test(start_paused = true)]
async fn a_write_that_sends_after_its_timeout_sends_nothing_and_frees_its_target() {
    let actions = Actions::new(false)
        .on(Kind::Pause, false, |_, bulk| {
            Box::pin(async move {
                sleep(secs(12)).await;
                for _ in 0..10 {
                    bulk.send(&ToDevice::Heartbeat(context())).await;
                }
                ActResult::Done
            })
        })
        .on(Kind::Dismiss, false, |_, _| {
            Box::pin(async { ActResult::Done })
        });
    let mut ws = connect(actions).await;
    let start = Instant::now();
    ask(&mut ws, 1, Action::Pause { id: 3 }).await;
    let (first, _) = answer(&mut ws, start).await;
    assert_eq!(first.result, ActResult::TimedOut);
    sleep(secs(4)).await;
    ask(&mut ws, 2, Action::Dismiss { id: 3 }).await;
    // The only frames are heartbeats from the clock, never ten from the old write.
    let mut beats = 0;
    let second = loop {
        let Message::Binary(bytes) = ws.next().await.unwrap().unwrap() else {
            continue;
        };
        match decode::<ToDevice>(&bytes) {
            Ok(Read::Message(ToDevice::Acted(a))) => break a,
            Ok(Read::Message(ToDevice::Heartbeat(_))) => beats += 1,
            _ => {}
        }
    };
    assert_eq!((second.seq, second.result), (2, ActResult::Done));
    assert_eq!(beats, 0, "nothing from the over action reached the device");
}

#[tokio::test(start_paused = true)]
async fn after_a_reconnect_a_retried_write_waits_for_the_one_still_running() {
    let starts = Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = starts.clone();
    let actions = Actions::new(false).on(Kind::Pause, false, move |_, _| {
        let seen = seen.clone();
        Box::pin(async move {
            seen.lock().unwrap().push(Instant::now());
            sleep(secs(5)).await;
            ActResult::Done
        })
    });
    let (states, rx) = watch::channel(None);
    let server = rig(actions, rx);
    let start = Instant::now();
    let mut first = join(&server).await;
    ask(&mut first, 1, Action::Pause { id: 1 }).await;
    sleep(secs(1)).await;
    drop(first);
    sleep(secs(1)).await;
    let mut second = join(&server).await;
    ask(&mut second, 1, Action::Pause { id: 1 }).await;
    let (acted, _) = answer(&mut second, start).await;
    assert_eq!(acted.result, ActResult::Done);
    let starts = starts.lock().unwrap().clone();
    assert_eq!(
        starts.iter().map(|s| *s - start).collect::<Vec<_>>(),
        [secs(0), secs(5)],
        "the retry began when the old write ended"
    );
    drop(states);
}

#[tokio::test(start_paused = true)]
async fn work_that_never_ends_fills_the_limit_after_its_answers_are_sent() {
    let actions =
        Actions::new(false).on(Kind::Pause, false, |_, _| Box::pin(std::future::pending()));
    let mut ws = connect(actions).await;
    let start = Instant::now();
    for id in 0..8 {
        ask(&mut ws, id, Action::Pause { id }).await;
    }
    for _ in 0..8 {
        assert_eq!(answer(&mut ws, start).await.0.result, ActResult::TimedOut);
    }
    ask(&mut ws, 9, Action::Pause { id: 9 }).await;
    let (acted, at) = answer(&mut ws, start).await;
    assert_eq!((acted.seq, acted.result), (9, ActResult::NotAllowed));
    assert_eq!(at, WRITE_WITHIN, "refused at once, not after waiting");
}
