//! The kitchen timers, end to end over a socket: the store, its file, the four handlers, and
//! the state each change reaches the device in.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering::SeqCst};
use std::sync::{Arc, Mutex, Once};
use std::time::Duration;

use addon::actions::Actions;
use addon::kitchen::{KEPT_S, Timers};
use addon::server::{Encoded, Server, Timing, token_matches};
use futures_util::{FutureExt, SinkExt, StreamExt};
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
    launch_with(file, at, base(2)).await
}

/// [`launch`], with the shaping's first state `first`.
async fn launch_with(file: &Path, at: i64, first: Encoded) -> Rig {
    let clock = Arc::new(AtomicI64::new(T0 + at));
    let now = clock.clone();
    let timers = Timers::open(Some(file.to_path_buf()), move || {
        UtcSeconds(now.load(SeqCst))
    });
    let (shaping, shaped) = watch::channel(first);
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
    .actions(timers.handle(Actions::canned(false)));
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
    // The file is written by a task of its own, so wait for it.
    let mut text = String::new();
    for _ in 0..400 {
        text = std::fs::read_to_string(&path).unwrap();
        if text.contains("\"timers\":[]") {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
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

const DAY: i64 = 24 * 60 * 60;

/// How many lines logged so far hold `text`.
fn logged(text: &str) -> usize {
    LINES
        .lock()
        .unwrap()
        .iter()
        .filter(|l| l.contains(text))
        .count()
}

#[tokio::test(start_paused = true)]
async fn a_clock_a_day_back_still_shows_the_timer_and_one_two_days_back_leaves_it_out_once() {
    capture();
    let mut rig = launch(&file("stepped"), 0).await;
    assert_eq!(rig.start(4242, 60).await.result, ActResult::Done);
    rig.clock.fetch_sub(DAY, SeqCst);
    assert_eq!(rig.rebuilt(3).await.timers.len(), 1, "a day of slack");
    assert_eq!(logged("key 4242) ends over"), 0);
    // Two days and a minute back: its end is past what the wire holds.
    rig.clock.fetch_sub(DAY + 60, SeqCst);
    assert!(rig.rebuilt(4).await.timers.is_empty());
    assert!(rig.rebuilt(5).await.timers.is_empty());
    assert_eq!(
        logged("key 4242) ends over"),
        1,
        "logged once, not at each build"
    );
    rig.clock.fetch_add(DAY + 60, SeqCst);
    assert_eq!(rig.rebuilt(6).await.timers.len(), 1, "it is back");
    rig.rebuilt(7).await;
    assert_eq!(logged("key 4242) is back"), 1, "logged once");
}

/// A file with one running timer that ends at `ends`.
fn file_with(name: &str, ends: &str) -> PathBuf {
    let path = file(name);
    let timer = format!(r#"{{"id":0,"place":0,"key":1,"step":0,"ends":{ends},"left_s":null}}"#);
    std::fs::write(&path, format!(r#"{{"next_id":1,"timers":[{timer}]}}"#)).unwrap();
    path
}

/// The timers in `show`'s output at `clock`, a handle to move the clock, and the output.
fn shown(path: PathBuf, at: i64) -> (Arc<AtomicI64>, watch::Receiver<Encoded>) {
    let clock = Arc::new(AtomicI64::new(at));
    let now = clock.clone();
    let timers = Timers::open(Some(path), move || UtcSeconds(now.load(SeqCst)));
    let (base, shaped) = watch::channel(base(2));
    let (out, states) = watch::channel(None);
    tokio::spawn(async move {
        let _base = base;
        timers.show(shaped, out).await
    });
    (clock, states)
}

fn count(state: &Encoded) -> usize {
    seen(state.as_deref().unwrap()).unwrap().timers.len()
}

#[tokio::test(start_paused = true)]
async fn a_finished_timer_goes_at_its_time_without_any_other_change() {
    let (clock, mut states) = shown(file_with("wake", &(T0 + 60).to_string()), T0);
    states.changed().await.unwrap();
    assert_eq!(count(&states.borrow()), 1);
    clock.store(T0 + 60 + KEPT_S, SeqCst);
    states.changed().await.unwrap();
    assert_eq!(count(&states.borrow()), 0, "gone, with no other change");
}

#[tokio::test(start_paused = true)]
async fn the_wall_clock_is_read_again_within_five_minutes_so_a_jump_delays_nothing() {
    let (clock, mut states) = shown(file_with("jump", &(T0 + 60).to_string()), T0);
    states.changed().await.unwrap();
    // The clock jumps past the drop, as after a suspend; the planned wake is 12 hours off.
    clock.store(T0 + 60 + KEPT_S, SeqCst);
    let began = tokio::time::Instant::now();
    states.changed().await.unwrap();
    assert!(began.elapsed() <= Duration::from_secs(5 * 60));
    assert_eq!(count(&states.borrow()), 0);
}

#[tokio::test(start_paused = true)]
async fn a_timer_left_out_returns_when_the_clock_allows_without_any_other_change() {
    // Ends two days less a minute after the clock now, then the clock steps two minutes back.
    let ends = T0 + 2 * DAY + 60;
    let (clock, mut states) = shown(file_with("returns", &ends.to_string()), T0 + 120);
    states.changed().await.unwrap();
    assert_eq!(count(&states.borrow()), 1);
    clock.store(T0, SeqCst);
    states.changed().await.unwrap();
    assert_eq!(count(&states.borrow()), 0, "left out");
    clock.store(T0 + 61, SeqCst);
    states.changed().await.unwrap();
    assert_eq!(count(&states.borrow()), 1, "back, with no other change");
}

#[tokio::test(start_paused = true)]
async fn a_file_drops_only_the_timer_whose_end_no_clock_could_explain() {
    for (name, bad) in [("max", i64::MAX), ("year", T0 + 367 * DAY)] {
        let path = file(name);
        let timer = |id: u16, place: u8, ends: i64| {
            format!(
                r#"{{"id":{id},"place":{place},"key":{id},"step":0,"ends":{ends},"left_s":null}}"#
            )
        };
        let text = format!(
            r#"{{"next_id":3,"timers":[{},{},{}]}}"#,
            timer(0, 0, T0 + 60),
            timer(1, 1, bad),
            timer(2, 2, T0 + 2 * DAY)
        );
        std::fs::write(&path, text).unwrap();
        let mut rig = launch(&path, 0).await;
        let ids: Vec<_> = rig.state().await.timers.iter().map(|t| t.id).collect();
        assert_eq!(ids, [0, 2], "{name}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_pause_is_exact_past_a_day_and_changed_past_the_wire() {
    let mut rig = launch(&file("long"), 0).await;
    let id = rig.start(1, DAY as u32).await.timers()[0].id;
    // A day and an hour left: over what a start allows, and held exactly.
    rig.clock.fetch_sub(3600, SeqCst);
    let paused = rig.act(Action::Pause { id }).await;
    assert_eq!(paused.result, ActResult::Done);
    assert_eq!(
        paused.timers()[0].state,
        TimerState::Paused { left_s: 25 * 3600 }
    );
    let other = rig.start(2, DAY as u32).await.timers()[1].id;
    rig.clock.fetch_sub(DAY + 1, SeqCst);
    // Two days and an hour and a second left: beyond the wire.
    let beyond = rig.act(Action::Pause { id: other }).await;
    assert_eq!(beyond.result, ActResult::Changed);
}

#[tokio::test(start_paused = true)]
async fn with_no_state_to_show_yet_a_timer_is_saved_and_answered_unconfirmed_at_once() {
    let path = file("nostate");
    let mut rig = launch_with(&path, 0, None).await;
    let began = tokio::time::Instant::now();
    let heard = rig.start(1, 60).await;
    assert_eq!(heard.result, ActResult::Unconfirmed);
    assert!(
        began.elapsed() < Duration::from_secs(1),
        "not after the 10 s"
    );
    assert!(
        std::fs::read_to_string(&path)
            .unwrap()
            .contains("\"key\":1")
    );
}

#[tokio::test(start_paused = true)]
async fn a_failed_stamp_holds_the_state_and_the_done_until_it_can_be_sent() {
    capture();
    // The server stamps T0, and this timer's end is over two days past it.
    let mut rig = launch(&file("stamp"), 2 * DAY).await;
    let held = tokio::time::timeout(Duration::from_secs(120), rig.start(9, 60)).await;
    assert!(
        held.is_err(),
        "no answer, and no state, for a state not sent"
    );
    assert_eq!(logged("not valid at the time of sending"), 1);
}

#[tokio::test(start_paused = true)]
async fn a_boot_two_days_behind_keeps_the_timer_and_shows_it_once_the_clock_is_right() {
    // The file's timer ends a minute after T0; the boot clock is two days and a minute behind.
    let path = file_with("slow", &(T0 + 60).to_string());
    let (clock, mut states) = shown(path.clone(), T0 - 2 * DAY - 60);
    states.changed().await.unwrap();
    assert_eq!(
        count(&states.borrow()),
        0,
        "left out while the clock is behind"
    );
    clock.store(T0, SeqCst);
    states.changed().await.unwrap();
    assert_eq!(count(&states.borrow()), 1, "back once the clock is right");
    // A change made while the clock was still behind keeps it in the file.
    let mut rig = launch(&path, -2 * DAY - 60).await;
    assert_eq!(rig.start(2, 60).await.result, ActResult::Done);
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(
        text.contains(r#""key":1"#) && text.contains(r#""key":2"#),
        "{text}"
    );
}

#[tokio::test(start_paused = true)]
async fn an_action_dropped_midway_leaves_the_file_with_the_next_change() {
    let path = file("dropped");
    let clock = Arc::new(AtomicI64::new(T0));
    let now = clock.clone();
    let timers = Timers::open(Some(path.clone()), move || UtcSeconds(now.load(SeqCst)));
    let start = |key| Action::StartTimer {
        key,
        step: 0,
        seconds: 60,
    };
    // Dropped as soon as it first waits, before the write is done.
    assert!(timers.act(start(1)).now_or_never().is_none());
    timers.act(start(2)).await;
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(
        text.contains(r#""key":2"#),
        "the second change is the file's end: {text}"
    );
    assert!(!path.with_extension("json.tmp").exists());
}

#[tokio::test(start_paused = true)]
async fn an_action_that_changed_nothing_is_done_even_with_no_state() {
    let mut rig = launch_with(&file("nochange"), 0, None).await;
    assert_eq!(rig.start(1, 60).await.result, ActResult::Unconfirmed);
    let id = 0;
    assert_eq!(
        rig.act(Action::Dismiss { id: id + 100 }).await.result,
        ActResult::Done,
        "nothing to dismiss, nothing changed"
    );
}

#[tokio::test(start_paused = true)]
async fn a_base_that_is_not_a_state_answers_unconfirmed_at_once() {
    let mut rig = launch_with(&file("junk"), 0, Some(vec![0xff, 0x00].into())).await;
    let began = tokio::time::Instant::now();
    assert_eq!(rig.start(1, 60).await.result, ActResult::Unconfirmed);
    assert!(began.elapsed() < Duration::from_secs(1));
}

#[tokio::test(start_paused = true)]
async fn a_new_base_is_forwarded_even_when_only_its_time_differs() {
    let timers = Timers::open(None, || UtcSeconds(T0));
    let at = |ms| {
        let state = DashState {
            context: Context {
                now: UtcMillis(ms),
                ..context()
            },
            layout: LayoutId(2),
            slots: Slots::from(Vec::new()),
            locale: None,
            kitchen: None,
        };
        Some(Arc::<[u8]>::from(encode(&ToDevice::State(state))))
    };
    let (base_tx, shaped) = watch::channel(at(1));
    let (out, mut states) = watch::channel(None);
    tokio::spawn(async move { timers.show(shaped, out).await });
    states.changed().await.unwrap();
    base_tx.send_replace(at(2));
    states.changed().await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn while_a_state_is_held_only_the_done_of_a_write_waits() {
    capture();
    let mut rig = launch(&file("holds"), 2 * DAY).await;
    let write = encode(&FromDevice::Act(Act {
        seq: 1,
        action: Action::StartTimer {
            key: 77,
            step: 0,
            seconds: 60,
        },
    }));
    rig.ws.send(Message::Binary(write.into())).await.unwrap();
    // A read is answered meanwhile, though the write's `Done` is held with its state.
    let read = encode(&FromDevice::Act(Act {
        seq: 2,
        action: Action::Cookbook { held: None },
    }));
    tokio::time::sleep(Duration::from_secs(1)).await;
    rig.ws.send(Message::Binary(read.into())).await.unwrap();
    let answered = tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let Message::Binary(bytes) = rig.ws.next().await.unwrap().unwrap() else {
                continue;
            };
            if let Ok(Read::Message(ToDevice::Acted(acted))) = decode::<ToDevice>(&bytes) {
                return acted;
            }
        }
    })
    .await
    .expect("the read is answered");
    assert_eq!((answered.seq, answered.result), (2, ActResult::Done));
}
