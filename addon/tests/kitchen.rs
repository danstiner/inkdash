//! The kitchen timers, end to end over a socket: the store, its file, the four handlers, and
//! the state each change reaches the device in.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering::SeqCst};
use std::sync::{Arc, Mutex, Once};
use std::time::Duration;

use addon::actions::Actions;
use addon::kitchen::{KEPT_S, Timers};
use addon::server::{Encoded, Server, Timing, token_matches};
use futures_util::{SinkExt, StreamExt};
use protocol::{
    Act, ActResult, Action, CURRENT, Context, DashState, FromDevice, Hello, LayoutId, Read, Secret,
    Slots, TimeZone, Timer, TimerState, ToDevice, UtcMillis, UtcSeconds, decode, encode,
};
use tokio::io::{DuplexStream, duplex};
use tokio::sync::watch;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::http::Request;
use tokio_tungstenite::{WebSocketStream, client_async};

const TOKEN: &str = "invented-token-0123456789abcdef0123456789";
const TIMING: Timing = Timing {
    heartbeat_every: Duration::from_secs(600),
    quiet_limit: Duration::from_secs(1800),
    upgrade_within: Duration::from_secs(10),
};
/// When the tests begin, in seconds.
const T0: i64 = 1_800_000_000;

type Client = WebSocketStream<DuplexStream>;

fn context() -> Context {
    Context {
        now: UtcMillis(T0 * 1000),
        tz: TimeZone {
            offset_s: 0,
            next: None,
        },
    }
}

/// A base state, as the shaping sends it, which differs with `layout`.
fn base(layout: u8) -> Encoded {
    let state = DashState {
        context: context(),
        layout: LayoutId(layout),
        slots: Slots::from(Vec::new()),
        locale: None,
        kitchen: None,
    };
    Some(encode(&ToDevice::State(state)).into())
}

/// One add-on: the timers, their clock, the shaping's state and a connected device.
struct Rig {
    ws: Client,
    clock: Arc<AtomicI64>,
    shaping: watch::Sender<Encoded>,
}

fn file(name: &str) -> PathBuf {
    let file = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("kitchen-{name}.json"));
    let _ = std::fs::remove_file(&file);
    file
}

/// Starts the add-on with the timers in `file` and the clock at `T0` plus `at`.
async fn launch(file: &Path, at: i64) -> Rig {
    let clock = Arc::new(AtomicI64::new(T0 + at));
    let now = clock.clone();
    let timers = Timers::open(Some(file.to_path_buf()), move || {
        UtcSeconds(now.load(SeqCst))
    });
    let (shaping, shaped) = watch::channel(base(2));
    let (out, states) = watch::channel(None);
    let publishing = timers.clone();
    tokio::spawn(async move { publishing.show(shaped, out).await });
    fn allow(_: &Hello, token: &Secret) -> bool {
        token_matches(&Secret::new(TOKEN), token)
    }
    let server = Server::new(
        allow as fn(&Hello, &Secret) -> bool,
        states,
        context as fn() -> Context,
        TIMING,
    )
    .actions(timers.handle(Actions::new(false)));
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
    let ws = client_async(request.body(()).unwrap(), near)
        .await
        .expect("upgrade")
        .0;
    Rig { ws, clock, shaping }
}

/// What the device saw up to one answer: the states, as bytes and as timers, then the answer.
struct Heard {
    states: Vec<Seen>,
    result: ActResult,
}

impl Heard {
    fn timers(&self) -> &[Timer] {
        &self.states.last().expect("a state came first").timers
    }
}

/// A state the device was sent.
struct Seen {
    bytes: Vec<u8>,
    layout: u8,
    timers: Vec<Timer>,
}

fn seen(bytes: &[u8]) -> Option<Seen> {
    let Ok(Read::Message(ToDevice::State(state))) = decode::<ToDevice>(bytes) else {
        return None;
    };
    Some(Seen {
        bytes: bytes.to_vec(),
        layout: state.layout.0,
        timers: state
            .kitchen
            .map_or(Vec::new(), |k| k.timers.iter().collect()),
    })
}

impl Rig {
    async fn act(&mut self, action: Action) -> Heard {
        let frame = encode(&FromDevice::Act(Act { seq: 1, action }));
        self.ws.send(Message::Binary(frame.into())).await.unwrap();
        let mut states = Vec::new();
        loop {
            let Message::Binary(bytes) = self.ws.next().await.expect("open").expect("frame") else {
                continue;
            };
            if let Ok(Read::Message(ToDevice::Acted(acted))) = decode::<ToDevice>(&bytes) {
                return Heard {
                    states,
                    result: acted.result,
                };
            }
            states.extend(seen(&bytes));
        }
    }

    /// The next state the device is sent.
    async fn state(&mut self) -> Seen {
        loop {
            let Message::Binary(bytes) = self.ws.next().await.expect("open").expect("frame") else {
                continue;
            };
            if let Some(state) = seen(&bytes) {
                return state;
            }
        }
    }

    /// The state the device gets when the shaping sends one of this `layout`: it is built
    /// then, so it shows what the timers are now.
    async fn rebuilt(&mut self, layout: u8) -> Seen {
        self.shaping.send_replace(base(layout));
        loop {
            let state = self.state().await;
            if state.layout == layout {
                return state;
            }
        }
    }

    async fn start(&mut self, key: u32, seconds: u32) -> Heard {
        self.act(Action::StartTimer {
            key,
            step: 1,
            seconds,
        })
        .await
    }

    fn pass(&self, seconds: i64) {
        self.clock.fetch_add(seconds, SeqCst);
    }
}

fn ends(timer: &Timer) -> i64 {
    match timer.state {
        TimerState::Running { ends } => ends.0,
        TimerState::Paused { .. } => panic!("paused"),
    }
}

#[tokio::test(start_paused = true)]
async fn a_started_timer_runs_to_its_end_in_the_lowest_free_place() {
    let mut rig = launch(&file("start"), 0).await;
    let first = rig.start(11, 300).await;
    assert_eq!(first.result, ActResult::Done);
    let [timer] = first.timers() else {
        panic!("one timer");
    };
    assert_eq!((timer.place, timer.key, timer.step), (0, 11, 1));
    assert_eq!(ends(timer), T0 + 300);
    let second = rig.start(12, 60).await;
    assert_eq!(
        second.timers().iter().map(|t| t.place).collect::<Vec<_>>(),
        [0, 1]
    );
}

#[tokio::test(start_paused = true)]
async fn a_timer_keeps_its_place_and_a_freed_place_is_taken_first() {
    let mut rig = launch(&file("places"), 0).await;
    for key in [1, 2, 3] {
        rig.start(key, 120).await;
    }
    let id_of = |heard: &Heard, key| heard.timers().iter().find(|t| t.key == key).unwrap().id;
    let all = rig.start(4, 120).await;
    let dismissed = rig.act(Action::Dismiss { id: id_of(&all, 2) }).await;
    assert_eq!(dismissed.result, ActResult::Done);
    let places = |heard: &Heard| {
        let mut p: Vec<_> = heard.timers().iter().map(|t| (t.key, t.place)).collect();
        p.sort();
        p
    };
    assert_eq!(places(&dismissed), [(1, 0), (3, 2), (4, 3)]);
    let again = rig.start(5, 120).await;
    assert_eq!(places(&again), [(1, 0), (3, 2), (4, 3), (5, 1)]);
}

#[tokio::test(start_paused = true)]
async fn a_fifth_timer_fails_and_the_four_stay() {
    let mut rig = launch(&file("fifth"), 0).await;
    for key in 1..=4 {
        assert_eq!(rig.start(key, 120).await.result, ActResult::Done);
    }
    assert_eq!(rig.start(5, 120).await.result, ActResult::Changed);
    assert_eq!(rig.rebuilt(3).await.timers.len(), 4);
}

#[tokio::test(start_paused = true)]
async fn a_start_twice_with_one_key_gives_one_timer() {
    let mut rig = launch(&file("twice"), 0).await;
    let first = rig.start(7, 300).await;
    rig.pass(30);
    let again = rig.start(7, 300).await;
    assert_eq!(
        (first.result, again.result),
        (ActResult::Done, ActResult::Done)
    );
    assert!(
        again.states.is_empty(),
        "nothing changed, so no state was sent"
    );
    let [kept] = &rig.rebuilt(3).await.timers[..] else {
        panic!("one timer");
    };
    assert_eq!(kept, &first.timers()[0], "the first timer, not restarted");
}

#[tokio::test(start_paused = true)]
async fn a_pause_keeps_the_time_left_and_a_resume_runs_it_out() {
    let mut rig = launch(&file("pause"), 0).await;
    let id = rig.start(1, 300).await.timers()[0].id;
    rig.pass(100);
    let paused = rig.act(Action::Pause { id }).await;
    assert_eq!(paused.result, ActResult::Done);
    assert_eq!(paused.timers()[0].state, TimerState::Paused { left_s: 200 });
    rig.pass(1000);
    let kept = rig.rebuilt(3).await;
    assert_eq!(kept.timers[0].state, TimerState::Paused { left_s: 200 });
    let resumed = rig.act(Action::Resume { id }).await;
    assert_eq!(resumed.result, ActResult::Done);
    assert_eq!(ends(&resumed.timers()[0]), T0 + 1100 + 200);
}

#[tokio::test(start_paused = true)]
async fn a_pause_after_the_end_is_changed_and_so_is_one_for_a_timer_that_is_gone() {
    let mut rig = launch(&file("late"), 0).await;
    let id = rig.start(1, 60).await.timers()[0].id;
    rig.pass(60);
    let late = rig.act(Action::Pause { id }).await;
    assert_eq!(late.result, ActResult::Changed, "ended at this second");
    assert!(
        late.states.is_empty(),
        "nothing changed, so nothing was sent"
    );
    assert_eq!(
        rig.rebuilt(3).await.timers.len(),
        1,
        "it is still there, finished"
    );
    assert_eq!(
        rig.act(Action::Pause { id: id + 1 }).await.result,
        ActResult::Changed
    );
    assert_eq!(
        rig.act(Action::Dismiss { id }).await.result,
        ActResult::Done
    );
    assert_eq!(
        rig.act(Action::Dismiss { id }).await.result,
        ActResult::Done,
        "a timer already gone is dismissed"
    );
}

#[tokio::test(start_paused = true)]
async fn the_state_with_the_change_arrives_before_done() {
    let mut rig = launch(&file("order"), 0).await;
    let started = rig.start(1, 120).await;
    assert_eq!(
        started.timers().len(),
        1,
        "the last state before the answer"
    );
    let id = started.timers()[0].id;
    for action in [
        Action::Pause { id },
        Action::Resume { id },
        Action::Dismiss { id },
    ] {
        let heard = rig.act(action).await;
        assert_eq!(heard.result, ActResult::Done);
        assert!(!heard.states.is_empty(), "the change came first");
    }
    assert!(rig.rebuilt(3).await.timers.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_restart_gives_the_same_state_bytes() {
    let path = file("restart");
    let mut rig = launch(&path, 0).await;
    rig.start(1, 600).await;
    rig.start(2, 900).await;
    let id = rig.start(3, 1200).await.timers()[2].id;
    rig.pass(40);
    let paused = rig.act(Action::Pause { id }).await;
    let before = paused.states.last().expect("the change's state");
    assert_eq!(before.timers.len(), 3);
    let mut again = launch(&path, 40).await;
    assert_eq!(again.state().await.bytes, before.bytes);
    // A timer started after the restart is a new one, with an id no timer holds.
    let next = again.start(4, 60).await;
    let mut ids: Vec<_> = next.timers().iter().map(|t| t.id).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 4);
}

#[tokio::test(start_paused = true)]
async fn a_timer_is_dropped_twelve_hours_after_its_end_and_not_before() {
    let path = file("twelve");
    let mut rig = launch(&path, 0).await;
    rig.start(1, 60).await;
    rig.pass(60 + KEPT_S - 1);
    assert_eq!(
        rig.rebuilt(3).await.timers.len(),
        1,
        "a second short of twelve hours"
    );
    rig.pass(1);
    let gone = rig.rebuilt(4).await;
    assert!(gone.timers.is_empty());
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("\"timers\":[]"), "the file follows: {text}");
    // Its place is free for a new one.
    assert_eq!(rig.start(2, 60).await.timers()[0].place, 0);
}

#[tokio::test(start_paused = true)]
async fn a_file_the_add_on_cannot_use_means_no_timers_and_is_written_over() {
    let path = file("bad");
    std::fs::write(
        &path,
        r#"{"next_id":0,"timers":[{"id":1,"place":9,"key":1,"step":0,"ends":5}]}"#,
    )
    .unwrap();
    let mut rig = launch(&path, 0).await;
    assert!(rig.state().await.timers.is_empty());
    assert_eq!(rig.start(1, 60).await.result, ActResult::Done);
    assert!(
        std::fs::read_to_string(&path)
            .unwrap()
            .contains("\"place\":0")
    );
}

static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());

struct Capture;

impl log::Log for Capture {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }
    fn log(&self, record: &log::Record) {
        LINES.lock().unwrap().push(format!("{}", record.args()));
    }
    fn flush(&self) {}
}

fn capture() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        log::set_logger(&Capture).unwrap();
        log::set_max_level(log::LevelFilter::Trace);
    });
}

#[tokio::test(start_paused = true)]
async fn a_clock_stepped_back_leaves_a_day_long_timer_out_until_it_is_valid_again() {
    capture();
    let mut rig = launch(&file("stepped"), 0).await;
    assert_eq!(rig.start(1, 24 * 60 * 60).await.result, ActResult::Done);
    rig.clock.fetch_sub(60, SeqCst);
    let left_out = rig.rebuilt(3).await;
    assert!(
        left_out.timers.is_empty(),
        "it ends over a day from the earlier time"
    );
    assert!(
        LINES
            .lock()
            .unwrap()
            .iter()
            .any(|l| l.contains("over a day from now, left out")),
        "the log says so"
    );
    rig.clock.fetch_add(60, SeqCst);
    assert_eq!(rig.rebuilt(4).await.timers.len(), 1, "it is back");
}

/// A file with one running timer that ends at `T0 + ends`.
fn file_with(name: &str, ends: &str) -> PathBuf {
    let path = file(name);
    let timer = format!(r#"{{"id":0,"place":0,"key":1,"step":0,"ends":{ends},"left_s":null}}"#);
    std::fs::write(&path, format!(r#"{{"next_id":1,"timers":[{timer}]}}"#)).unwrap();
    path
}

#[tokio::test(start_paused = true)]
async fn a_finished_timer_goes_at_its_time_without_any_other_change() {
    let path = file_with("wake", &(T0 + 60).to_string());
    let clock = Arc::new(AtomicI64::new(T0));
    let now = clock.clone();
    let timers = Timers::open(Some(path), move || UtcSeconds(now.load(SeqCst)));
    let (_base, shaped) = watch::channel(base(2));
    let (out, mut states) = watch::channel(None);
    tokio::spawn(async move { timers.show(shaped, out).await });
    let timers_in = |s: &Encoded| seen(s.as_deref().unwrap()).unwrap().timers.len();
    states.changed().await.unwrap();
    assert_eq!(timers_in(&states.borrow()), 1);
    clock.store(T0 + 60 + KEPT_S, SeqCst);
    states.changed().await.unwrap();
    assert_eq!(timers_in(&states.borrow()), 0, "gone, with no other change");
}

#[tokio::test(start_paused = true)]
async fn a_file_with_an_end_no_timer_could_have_is_not_used() {
    for (name, ends) in [("max", i64::MAX), ("far", T0 + 24 * 60 * 60 + 1)] {
        let path = file_with(name, &ends.to_string());
        let mut rig = launch(&path, 0).await;
        assert!(rig.state().await.timers.is_empty(), "{name}");
        assert_eq!(rig.start(1, 60).await.result, ActResult::Done);
    }
}
