use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::{Duration, Instant};

use link::{
    Begin, Change, End, Facts, Fault, Link, Outbox, Settings, Status, Stored, Timing, Updates,
    Wifi, offers, plain, run, session,
};
use protocol::{
    Act, ActResult, Acted, Action, AppSlot, CHUNK, Chunk, Clock, Context, DashState, Day,
    FromDevice, Held, Id, LayoutId, Offer, Outcome, Read as Decoded, Reason, Report, Secret, Slot,
    SlotState, Slots, TimeZone, ToDevice, Using, UtcMillis, UtcSeconds, Verdict, Why, Widget,
    decode, encode, overview,
};
use tungstenite::handshake::server::{Request, Response};
use tungstenite::{Message, WebSocket, accept_hdr};

const TOKEN: &str = "invented-token-0000";
const ADDON_BUILD: &str = "3.2.1+fedcba9";

fn settings(port: u16) -> Settings {
    Settings {
        host: "127.0.0.1".into(),
        port,
        token: Secret::new(TOKEN),
        pin: None,
        device: "a1b2c3".into(),
        firmware: "0.1.0".into(),
    }
}

fn quick() -> Timing {
    Timing {
        connect: Duration::from_secs(5),
        read: Duration::from_millis(20),
        ping_every: Duration::from_secs(60),
        pong_within: Duration::from_secs(60),
    }
}

fn listener() -> (TcpListener, u16) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    (listener, port)
}

fn context() -> Context {
    Context {
        now: UtcMillis(1_000),
        tz: TimeZone {
            offset_s: 0,
            next: None,
        },
    }
}

fn state() -> Vec<u8> {
    let day = |starts| Day {
        starts: UtcSeconds(starts),
        weekday: "Tuesday",
        date: "9 December",
    };
    encode(&ToDevice::State(DashState {
        context: context(),
        layout: LayoutId::OVERVIEW,
        slots: Slots::from(vec![Slot {
            id: overview::TOP_1,
            widget: Widget::Clock(Clock {
                today: day(0),
                tomorrow: day(86_400),
            }),
        }]),
        locale: None,
        kitchen: None,
    }))
}

fn accept(listener: &TcpListener) -> (WebSocket<TcpStream>, Vec<(String, String)>) {
    let (stream, _) = listener.accept().unwrap();
    let mut seen = Vec::new();
    let ws = accept_hdr(stream, |req: &Request, mut res: Response| {
        seen.push((":path".into(), req.uri().path().to_owned()));
        for (name, value) in req.headers() {
            seen.push((name.as_str().to_owned(), value.to_str().unwrap().to_owned()));
        }
        res.headers_mut()
            .insert(protocol::ADDON_HEADER, ADDON_BUILD.parse().unwrap());
        Ok(res)
    })
    .unwrap();
    (ws, seen)
}

fn client(port: u16, timing: Timing) -> thread::JoinHandle<(End, Link, Vec<Change>)> {
    client_with(port, timing, None)
}

fn report() -> Report {
    Report {
        slot: AppSlot::Ota1,
        state: SlotState::Pending,
        app: Id::new([1; 16]),
        locale: Held::Empty,
        using: Using::BuiltIn(Why::NoPack),
    }
}

fn client_with(
    port: u16,
    timing: Timing,
    report: Option<Report>,
) -> thread::JoinHandle<(End, Link, Vec<Change>)> {
    client_changing(port, timing, report, || None)
}

fn client_changing(
    port: u16,
    timing: Timing,
    report: Option<Report>,
    mut changed: impl FnMut() -> Option<Report> + Send + 'static,
) -> thread::JoinHandle<(End, Link, Vec<Change>)> {
    thread::spawn(move || {
        let settings = settings(port);
        let stream = plain(&settings, &timing).unwrap();
        let mut link = Link::new(4096);
        let mut changes = Vec::new();
        let end = session(
            stream,
            &settings,
            &timing,
            report,
            &mut changed,
            &mut link::Idle,
            &mut link::Feed::off(),
            &mut link,
            &mut |c, _| changes.push(c),
        );
        (end, link, changes)
    })
}

#[test]
fn the_addon_names_its_build_when_the_handshake_ends() {
    let (listener, port) = listener();
    let handle = client(port, quick());
    let (mut ws, _) = accept(&listener);
    ws.close(None).ok();
    let (_, link, changes) = handle.join().unwrap();
    assert_eq!(changes.first(), Some(&Change::Connected));
    assert_eq!(link.addon().as_str(), ADDON_BUILD);
}

#[test]
fn the_token_and_the_hello_are_in_the_upgrade() {
    let (listener, port) = listener();
    let handle = client(port, quick());
    let (mut ws, seen) = accept(&listener);
    ws.close(None).ok();
    let get = |name: &str| {
        seen.iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    };
    assert_eq!(get(":path"), Some("/live"));
    assert_eq!(get("authorization"), Some(&*format!("Bearer {TOKEN}")));
    assert_eq!(get("protocol"), Some("1.0"));
    assert_eq!(get("device"), Some("a1b2c3"));
    assert_eq!(get("firmware"), Some("0.1.0"));
    handle.join().unwrap();
}

#[test]
fn without_a_report_nothing_is_sent_after_the_upgrade() {
    let (listener, port) = listener();
    let handle = client(port, quick());
    let (ws, _) = accept(&listener);
    let mut tcp = ws.get_ref();
    tcp.set_read_timeout(Some(Duration::from_millis(300)))
        .unwrap();
    let mut byte = [0u8; 1];
    let err = tcp.read(&mut byte).unwrap_err();
    assert!(
        matches!(
            err.kind(),
            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
        ),
        "the client sent or closed: {err:?}"
    );
    drop(ws);
    handle.join().unwrap();
}

#[test]
fn a_pin_without_tls_never_connects() {
    let (listener, port) = listener();
    listener.set_nonblocking(true).unwrap();
    let mut pinned = settings(port);
    pinned.pin = Some(vec![1, 2, 3]);
    let err = plain(&pinned, &quick()).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::Unsupported);
    assert!(listener.accept().is_err(), "a socket was opened");
}

#[test]
fn wifi_alone_is_half_set_up() {
    let wifi = || Wifi {
        name: Secret::new("invented-network"),
        password: Secret::new("invented-password"),
    };
    let mut stored = Stored {
        wifi: Some(wifi()),
        addon: None,
    };
    assert!(!stored.is_set_up());
    stored.addon = Some(settings(1));
    assert!(stored.is_set_up());
    stored.wifi = None;
    assert!(!stored.is_set_up());
}

#[test]
fn a_state_reaches_the_sink() {
    let (listener, port) = listener();
    let handle = client(port, quick());
    let (mut ws, _) = accept(&listener);
    ws.send(Message::Text("not cbor".into())).unwrap();
    ws.send(Message::Binary(state().into())).unwrap();
    ws.close(None).ok();
    let (end, link, changes) = handle.join().unwrap();
    assert_eq!(end, End::Closed);
    assert!(changes.contains(&Change::State), "{changes:?}");
    assert_eq!(link.state().unwrap().context, context());
    assert_eq!(link.status(), Status::Online);
}

#[test]
fn a_text_frame_is_dropped() {
    // A message starts with a CBOR array header, 0x80 or above, which cannot start UTF-8, so
    // no text frame can hold one. This checks that text neither ends the session nor gives a
    // state, and that the same bytes as binary do.
    let bytes = state();
    assert!(std::str::from_utf8(&bytes).is_err());
    let (listener, port) = listener();
    let handle = client(port, quick());
    let (mut ws, _) = accept(&listener);
    ws.send(Message::Text(
        String::from_utf8_lossy(&bytes).into_owned().into(),
    ))
    .unwrap();
    ws.send(Message::Binary(bytes.into())).unwrap();
    ws.close(None).ok();
    let (end, link, changes) = handle.join().unwrap();
    assert_eq!(end, End::Closed);
    // `Heard` follows the binary frame only: the dropped text one carries no time.
    assert_eq!(
        changes,
        [
            Change::Connected,
            Change::Time,
            Change::Status(Status::Online),
            Change::State,
            Change::Heard
        ]
    );
    assert!(link.state().is_some());
}

#[test]
fn frames_without_a_context_say_heard_and_nothing_about_time() {
    let (listener, port) = listener();
    let handle = client(port, quick());
    let (mut ws, _) = accept(&listener);
    say(
        &mut ws,
        &ToDevice::Chunk(Chunk {
            kind: protocol::Kind::App,
            index: 0,
            data: &[1, 2, 3],
        }),
    );
    ws.send(Message::Binary(vec![0x84, 1, 0, 0x18, 99, 0].into()))
        .unwrap();
    ws.send(Message::Binary(vec![0xff, 0x00, 0x13].into()))
        .unwrap();
    ws.close(None).ok();
    let (end, link, changes) = handle.join().unwrap();
    assert_eq!(end, End::Closed);
    assert_eq!(
        changes,
        [
            Change::Connected,
            Change::Heard,
            Change::Heard,
            Change::Heard
        ]
    );
    assert!(link.time_beacon().is_none());
}

#[test]
fn a_401_is_refused() {
    let (listener, port) = listener();
    let handle = client(port, quick());
    let (mut stream, _) = listener.accept().unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let mut buf = [0u8; 2048];
    let _ = stream.read(&mut buf);
    stream
        .write_all(b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\n\r\n")
        .unwrap();
    let (end, link, _) = handle.join().unwrap();
    assert_eq!(end, End::Refused);
    assert_eq!(link.retry_in(), Duration::from_secs(60));
}

#[test]
fn a_ping_is_answered() {
    let (listener, port) = listener();
    let handle = client(port, quick());
    let (mut ws, _) = accept(&listener);
    ws.send(Message::Ping(vec![7].into())).unwrap();
    let Message::Pong(pong) = ws.read().unwrap() else {
        panic!("no pong");
    };
    assert_eq!(&pong[..], &[7]);
    ws.close(None).ok();
    handle.join().unwrap();
}

#[test]
fn a_closed_server_is_tried_again() {
    let (listener, port) = listener();
    thread::spawn(move || {
        let settings = settings(port);
        run(
            &settings,
            &quick(),
            |s| plain(s, &quick()),
            || Some(report()),
            || None,
            link::Idle,
            link::Feed::off(),
            |_, _| {},
            Link::new(4096),
        )
    });
    // A second connection only comes if the client tries again; fail rather than hang.
    listener.set_nonblocking(true).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    for _ in 0..2 {
        let stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(_) if Instant::now() < deadline => thread::sleep(Duration::from_millis(10)),
                Err(e) => panic!("no connection: {e}"),
            }
        };
        stream.set_nonblocking(false).unwrap();
        let mut ws = accept_hdr(stream, |_: &Request, res: Response| Ok(res)).unwrap();
        // Each connection opens with the report, once, and says nothing more.
        let Message::Binary(frame) = ws.read().unwrap() else {
            panic!("the first frame is not binary");
        };
        assert!(matches!(
            decode::<FromDevice>(&frame),
            Ok(Decoded::Message(FromDevice::Report(r))) if r == report()
        ));
        ws.close(None).ok();
        while let Ok(frame) = ws.read() {
            assert!(!frame.is_binary(), "a second report");
        }
    }
}

#[test]
fn the_report_is_sent_once_and_first() {
    let (listener, port) = listener();
    let handle = client_with(port, quick(), Some(report()));
    let (mut ws, _) = accept(&listener);
    let Message::Binary(frame) = ws.read().unwrap() else {
        panic!("the first frame is not binary");
    };
    assert!(matches!(
        decode::<FromDevice>(&frame),
        Ok(Decoded::Message(FromDevice::Report(r))) if r == report()
    ));
    // Frames from the add-on, and the time to act on them, bring no second report.
    ws.send(Message::Binary(state().into())).unwrap();
    let tcp = ws.get_ref();
    tcp.set_read_timeout(Some(Duration::from_millis(300)))
        .unwrap();
    assert!(ws.read().is_err(), "the client said more");
    ws.close(None).ok();
    let (_, _, changes) = handle.join().unwrap();
    assert!(changes.contains(&Change::State));
}

fn read_report(ws: &mut WebSocket<TcpStream>) -> Report {
    let Message::Binary(frame) = ws.read().unwrap() else {
        panic!("not a binary frame");
    };
    match decode::<FromDevice>(&frame) {
        Ok(Decoded::Message(FromDevice::Report(r))) => r,
        _ => panic!("not a report"),
    }
}

#[test]
fn a_changed_fact_is_reported_again_and_only_then() {
    let confirmed = Report {
        state: SlotState::Confirmed,
        ..report()
    };
    let (listener, port) = listener();
    let asks = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let n = asks.clone();
    // Asked on every pass: nothing, the same report, then the confirmed one, then it again.
    let handle = client_changing(port, quick(), Some(report()), move || {
        match n.fetch_add(1, std::sync::atomic::Ordering::Relaxed) {
            1 => Some(report()),
            3.. => Some(confirmed),
            _ => None,
        }
    });
    let (mut ws, _) = accept(&listener);
    assert_eq!(read_report(&mut ws), report());
    // Passes come with each read timeout; the add-on's frames drive them.
    for _ in 0..6 {
        ws.send(Message::Binary(state().into())).unwrap();
        thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(read_report(&mut ws), confirmed);
    ws.get_ref()
        .set_read_timeout(Some(Duration::from_millis(300)))
        .unwrap();
    assert!(ws.read().is_err(), "a third report, though nothing changed");
    ws.close(None).ok();
    handle.join().unwrap();
}

#[test]
fn an_idle_link_pings_and_ends_without_a_pong() {
    let (listener, port) = listener();
    let timing = Timing {
        ping_every: Duration::from_millis(100),
        pong_within: Duration::from_millis(200),
        ..quick()
    };
    let started = Instant::now();
    let handle = client(port, timing);
    // Held open and never read, so no pong goes back.
    let (ws, _) = accept(&listener);
    let (end, link, _) = handle.join().unwrap();
    assert_eq!(end, End::Closed);
    assert!(started.elapsed() < Duration::from_secs(3));
    assert_eq!(link.retry_in(), Duration::from_secs(1));
    drop(ws);
}

#[test]
fn a_quiet_link_with_pongs_stays_up() {
    let (listener, port) = listener();
    let timing = Timing {
        ping_every: Duration::from_millis(100),
        pong_within: Duration::from_millis(500),
        ..quick()
    };
    let handle = client(port, timing);
    let (mut ws, _) = accept(&listener);
    ws.get_ref()
        .set_read_timeout(Some(Duration::from_millis(50)))
        .unwrap();
    let started = Instant::now();
    let mut pings = 0;
    while started.elapsed() < Duration::from_millis(1500) {
        // Reading answers each ping with a pong.
        if let Ok(Message::Ping(_)) = ws.read() {
            pings += 1;
        }
    }
    assert!(pings >= 3, "{pings} pings");
    assert!(
        !handle.is_finished(),
        "the session ended while it was answered"
    );
    ws.close(None).ok();
    while ws.read().is_ok() {}
    assert_eq!(handle.join().unwrap().0, End::Closed);
}

#[test]
fn settings_print_no_token() {
    let printed = format!("{:?}", settings(1));
    assert!(
        !printed.contains(TOKEN) && !printed.contains("127.0.0.1"),
        "{printed}"
    );
}

#[test]
fn a_message_over_256_kb_ends_the_session() {
    let (listener, port) = listener();
    let handle = client(port, quick());
    let (mut ws, _) = accept(&listener);
    ws.send(Message::Binary(vec![0; 300 * 1024].into())).ok();
    let (end, link, changes) = handle.join().unwrap();
    assert_eq!(end, End::Closed);
    assert_eq!(changes, [Change::Connected]);
    assert!(link.state().is_none());
}

/// A device's updates: the facts are the test's to change, and the target is memory.
#[derive(Default)]
struct Rig {
    pending: bool,
    store: Store,
    tray: Icon,
    /// How many times `written` was called.
    written: u32,
    restarted: u32,
}

#[derive(Default)]
struct Store {
    got: Vec<u8>,
    began: Vec<Offer>,
    /// The target asks for a restart instead of beginning.
    restarts: bool,
    refuse: Option<protocol::Reason>,
}

/// Every call of the tray, in order.
#[derive(Default)]
struct Icon(Vec<&'static str>);

impl link::Tray for Icon {
    fn updating(&mut self, on: bool) {
        self.0.push(if on { "on" } else { "off" });
    }
}

impl Updates for Rig {
    type Target = Store;

    fn facts(&mut self) -> Facts {
        Facts {
            pending: self.pending,
        }
    }

    fn parts(&mut self) -> link::Parts<'_, Store> {
        link::Parts {
            target: &mut self.store,
            tray: Some(&mut self.tray),
        }
    }

    fn written(&mut self) {
        self.written += 1;
    }

    fn restart(&mut self) {
        self.restarted += 1;
    }
}

impl link::Target for Store {
    fn begin(&mut self, offer: &Offer) -> Result<(), Begin> {
        self.began.push(*offer);
        self.got.clear();
        if self.restarts {
            return Err(Begin::Restart);
        }
        match self.refuse {
            Some(reason) => Err(Begin::Refused(reason)),
            None => Ok(()),
        }
    }

    fn write(&mut self, _: u32, data: &[u8]) -> Result<(), Fault> {
        self.got.extend_from_slice(data);
        Ok(())
    }

    fn finish(&mut self) -> Result<(), Fault> {
        Ok(())
    }

    fn abort(&mut self) {}
}

fn pulling(port: u16, rig: Rig) -> thread::JoinHandle<(End, Link, Vec<Change>)> {
    thread::spawn(move || {
        let (settings, timing) = (settings(port), quick());
        let stream = plain(&settings, &timing).unwrap();
        let mut link = Link::new(4096);
        let mut changes = Vec::new();
        let mut rig = rig;
        let end = session(
            stream,
            &settings,
            &timing,
            None,
            &mut || None,
            &mut rig,
            &mut link::Feed::off(),
            &mut link,
            &mut |c, _| changes.push(c),
        );
        (end, link, changes)
    })
}

fn offer(n: u8, size: u32) -> Offer {
    Offer {
        kind: protocol::Kind::App,
        id: protocol::Id::new([n; 16]),
        size,
    }
}

fn say(ws: &mut WebSocket<TcpStream>, message: &ToDevice) {
    ws.send(Message::Binary(encode(message).into())).unwrap();
}

/// A message with nothing borrowed, to keep after its frame is gone. These tests send no logs.
fn owned(message: FromDevice<'_>) -> FromDevice<'static> {
    match message {
        FromDevice::Report(report) => FromDevice::Report(report),
        FromDevice::Want(want) => FromDevice::Want(want),
        FromDevice::Outcome(outcome) => FromDevice::Outcome(outcome),
        FromDevice::Act(act) => FromDevice::Act(act),
        FromDevice::Log(_) => panic!("the device sent a log"),
    }
}

/// The next frame from the device, or `None` after `wait` of silence.
fn next(ws: &mut WebSocket<TcpStream>, wait: Duration) -> Option<FromDevice<'static>> {
    ws.get_ref().set_read_timeout(Some(wait)).unwrap();
    match ws.read() {
        Ok(Message::Binary(frame)) => match decode::<FromDevice>(&frame) {
            Ok(Decoded::Message(m)) => Some(owned(m)),
            _ => panic!("not a device message"),
        },
        _ => None,
    }
}

const SHORT: Duration = Duration::from_millis(300);
const LONG: Duration = Duration::from_secs(5);

/// The add-on's end of a pull, as data: each `Want` is answered from `image`, and what is in
/// `extra` for that chunk comes first. With nothing queued the read times out.
struct Scripted {
    image: Vec<u8>,
    extra: Vec<(u32, Vec<u8>)>,
    lose_at: Option<u32>,
    queue: VecDeque<Vec<u8>>,
    current: Vec<u8>,
    sent: Vec<FromDevice<'static>>,
    /// How many messages had been sent at each flush.
    flushed_at: Vec<usize>,
    fail_flush: bool,
    start: Instant,
    elapsed: Duration,
}

impl Scripted {
    fn new(image: Vec<u8>) -> Scripted {
        Scripted {
            image,
            extra: Vec::new(),
            lose_at: None,
            queue: VecDeque::new(),
            current: Vec::new(),
            sent: Vec::new(),
            flushed_at: Vec::new(),
            fail_flush: false,
            start: Instant::now(),
            elapsed: Duration::ZERO,
        }
    }

    fn outcomes(&self) -> Vec<Verdict> {
        self.sent
            .iter()
            .filter_map(|m| match m {
                FromDevice::Outcome(o) => Some(o.verdict),
                _ => None,
            })
            .collect()
    }
}

impl link::Peer for Scripted {
    fn now(&self) -> Instant {
        self.start + self.elapsed
    }

    fn send(&mut self, frame: &[u8]) -> Result<(), link::Lost> {
        let Ok(Decoded::Message(message)) = decode::<FromDevice>(frame) else {
            panic!("not a device message");
        };
        if let FromDevice::Want(want) = message {
            if self.lose_at == Some(want.index) {
                return Err(link::Lost);
            }
            self.queue.extend(
                self.extra
                    .iter()
                    .filter(|(index, _)| *index == want.index)
                    .map(|(_, frame)| frame.clone()),
            );
            let from = (want.index * CHUNK) as usize;
            let data = &self.image[from..self.image.len().min(from + CHUNK as usize)];
            self.queue.push_back(encode(&ToDevice::Chunk(Chunk {
                kind: want.kind,
                index: want.index,
                data,
            })));
        }
        self.sent.push(owned(message));
        Ok(())
    }

    fn flush(&mut self, _: Duration) -> Result<(), link::Lost> {
        self.flushed_at.push(self.sent.len());
        if self.fail_flush {
            Err(link::Lost)
        } else {
            Ok(())
        }
    }

    fn recv(&mut self, wait: Duration) -> Result<link::Heard<'_>, link::Lost> {
        match self.queue.pop_front() {
            Some(frame) => {
                self.current = frame;
                Ok(link::Heard::Frame(&self.current))
            }
            None => {
                self.elapsed += wait;
                Ok(link::Heard::Silence)
            }
        }
    }
}

fn hear(link: &mut Link, offer: Offer) {
    link.heard(&encode(&ToDevice::Offer(offer)), Instant::now());
}

#[test]
fn a_held_offer_waits_for_the_pending_state_to_clear() {
    let data = vec![9_u8; 10];
    let mut peer = Scripted::new(data.clone());
    let mut rig = Rig {
        pending: true,
        ..Rig::default()
    };
    let mut link = Link::new(4096);
    let mut sink = |_: Change, _: &Link| {};
    hear(&mut link, offer(1, 10));
    assert_eq!(offers(&mut peer, &mut rig, &mut link, &mut sink), Ok(false));
    assert!(peer.sent.is_empty(), "asked while pending");
    assert!(rig.store.began.is_empty());
    assert!(link.held().is_some());

    rig.pending = false;
    assert_eq!(offers(&mut peer, &mut rig, &mut link, &mut sink), Ok(true));
    assert_eq!(rig.store.began, [offer(1, 10)]);
    assert_eq!(rig.store.got, data);
    assert_eq!(peer.outcomes(), [Verdict::Written]);
    assert!(link.held().is_none());
    // Nothing stands now.
    assert_eq!(offers(&mut peer, &mut rig, &mut link, &mut sink), Ok(false));
}

#[test]
fn a_target_that_asks_for_a_restart_gets_it_with_no_want_and_no_outcome() {
    let mut peer = Scripted::new(vec![9; 10]);
    let mut rig = Rig::default();
    rig.store.restarts = true;
    let mut link = Link::new(4096);
    let mut sink = |_: Change, _: &Link| {};
    hear(&mut link, offer(1, 10));
    assert_eq!(offers(&mut peer, &mut rig, &mut link, &mut sink), Ok(true));
    assert_eq!(rig.restarted, 1);
    assert!(peer.sent.is_empty(), "sent {:?}", peer.sent);
    assert!(link.held().is_none());
    // The icon is raised only once the target has taken the offer.
    assert!(rig.tray.0.is_empty());
}

#[test]
fn a_pending_app_holds_back_the_restart_too() {
    let mut peer = Scripted::new(vec![9; 10]);
    let mut rig = Rig {
        pending: true,
        ..Rig::default()
    };
    rig.store.restarts = true;
    let mut link = Link::new(4096);
    let mut sink = |_: Change, _: &Link| {};
    hear(&mut link, offer(1, 10));
    assert_eq!(offers(&mut peer, &mut rig, &mut link, &mut sink), Ok(false));
    assert_eq!((rig.restarted, rig.store.began.len()), (0, 0));
    assert!(link.held().is_some());
}

#[test]
fn a_second_offer_while_held_is_a_conflict_and_drops_both() {
    let mut peer = Scripted::new(vec![9; 10]);
    let mut rig = Rig::default();
    let mut link = Link::new(4096);
    let mut sink = |_: Change, _: &Link| {};
    hear(&mut link, offer(1, 10));
    hear(&mut link, offer(2, 10));
    // The session answers the first `Failed(Protocol)`; neither is pulled.
    assert_eq!(link.take_conflict(), Some(offer(1, 10)));
    assert_eq!(offers(&mut peer, &mut rig, &mut link, &mut sink), Ok(false));
    assert!(rig.store.began.is_empty(), "pulled a dropped offer");
    // The add-on offers again, and that one is taken.
    hear(&mut link, offer(3, 10));
    assert_eq!(offers(&mut peer, &mut rig, &mut link, &mut sink), Ok(true));
    assert_eq!(rig.store.began, [offer(3, 10)]);
}

#[test]
fn a_second_offer_while_held_is_answered_failed_on_the_wire() {
    let (listener, port) = listener();
    let handle = pulling(
        port,
        Rig {
            pending: true,
            ..Rig::default()
        },
    );
    let (mut ws, _) = accept(&listener);
    say(&mut ws, &ToDevice::Offer(offer(1, 10)));
    say(&mut ws, &ToDevice::Offer(offer(2, 10)));
    let Some(FromDevice::Outcome(Outcome { id, verdict, .. })) = next(&mut ws, LONG) else {
        panic!("no outcome for the held offer");
    };
    assert_eq!(
        (id, verdict),
        (offer(1, 10).id, Verdict::Failed(Reason::Protocol))
    );
    ws.close(None).ok();
    handle.join().unwrap();
}

#[test]
fn closing_drops_the_held_offer() {
    let (listener, port) = listener();
    let handle = pulling(
        port,
        Rig {
            pending: true,
            ..Rig::default()
        },
    );
    let (mut ws, _) = accept(&listener);
    say(&mut ws, &ToDevice::Offer(offer(1, 10)));
    assert!(next(&mut ws, SHORT).is_none());
    ws.close(None).ok();
    let (end, link, _) = handle.join().unwrap();
    assert_eq!(end, End::Closed);
    assert!(link.held().is_none());
}

#[test]
fn losing_the_link_mid_pull_is_lost() {
    let size = 2 * CHUNK;
    let mut peer = Scripted::new(vec![0; size as usize]);
    peer.lose_at = Some(1);
    let mut rig = Rig::default();
    let mut link = Link::new(4096);
    hear(&mut link, offer(1, size));
    assert_eq!(
        offers(&mut peer, &mut rig, &mut link, &mut |_, _| {}),
        Err(link::Lost)
    );
}

#[test]
fn state_frames_mid_pull_reach_the_link_and_the_sink() {
    let size = 2 * CHUNK + 5;
    let mut peer = Scripted::new((0..size).map(|i| (i % 251) as u8).collect());
    peer.extra.push((1, state()));
    let mut rig = Rig::default();
    let mut link = Link::new(4096);
    let mut changes = Vec::new();
    hear(&mut link, offer(1, size));
    let mut sink = |c: Change, _: &Link| changes.push(c);
    assert_eq!(offers(&mut peer, &mut rig, &mut link, &mut sink), Ok(true));
    assert_eq!(peer.outcomes(), [Verdict::Written]);
    assert!(changes.contains(&Change::State));
    assert!(link.state().is_some());
}

#[test]
fn a_newer_protocol_mid_pull_drops_the_offer_and_sets_the_status() {
    let size = 2 * CHUNK;
    let mut peer = Scripted::new(vec![0; size as usize]);
    // Another major than this build's, with a body it never reads.
    peer.extra.push((0, vec![0x84, 2, 0, 3, 0]));
    let mut rig = Rig::default();
    let mut link = Link::new(4096);
    let mut changes = Vec::new();
    hear(&mut link, offer(1, size));
    let mut sink = |c: Change, _: &Link| changes.push(c);
    assert_eq!(offers(&mut peer, &mut rig, &mut link, &mut sink), Ok(true));
    assert_eq!(offers(&mut peer, &mut rig, &mut link, &mut sink), Ok(false));
    assert!(peer.outcomes().is_empty(), "answered");
    assert!(changes.contains(&Change::Status(Status::UpdateNeeded)));
    assert!(link.held().is_none());
}

#[test]
fn state_frames_between_chunks_reach_the_sink() {
    let (listener, port) = listener();
    let handle = pulling(port, Rig::default());
    let (mut ws, _) = accept(&listener);
    let size = 2 * CHUNK + 5;
    say(&mut ws, &ToDevice::Offer(offer(1, size)));
    let image: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
    for index in 0..3 {
        assert!(matches!(next(&mut ws, LONG), Some(FromDevice::Want(w)) if w.index == index));
        if index == 1 {
            ws.send(Message::Binary(state().into())).unwrap();
        }
        let at = (index * CHUNK) as usize;
        let data = &image[at..(at + CHUNK as usize).min(image.len())];
        say(
            &mut ws,
            &ToDevice::Chunk(Chunk {
                kind: protocol::Kind::App,
                index,
                data,
            }),
        );
    }
    assert!(matches!(
        next(&mut ws, LONG),
        Some(FromDevice::Outcome(Outcome {
            verdict: Verdict::Written,
            ..
        }))
    ));
    ws.close(None).ok();
    let (_, link, changes) = handle.join().unwrap();
    assert!(changes.contains(&Change::State));
    assert!(link.state().is_some());
    // The chunks are the pull's: only the offer and the state frame between them were heard.
    assert_eq!(
        changes.iter().filter(|c| **c == Change::Heard).count(),
        2,
        "{changes:?}"
    );
    assert_eq!(changes.iter().filter(|c| **c == Change::Time).count(), 1);
}

#[test]
fn a_newer_protocol_mid_pull_sets_the_status_and_the_session_carries_on() {
    let (listener, port) = listener();
    let handle = pulling(port, Rig::default());
    let (mut ws, _) = accept(&listener);
    say(&mut ws, &ToDevice::Offer(offer(1, 2 * CHUNK)));
    assert!(matches!(next(&mut ws, LONG), Some(FromDevice::Want(w)) if w.index == 0));
    // Another major than this build's, with a body it never reads.
    ws.send(Message::Binary(vec![0x84, 2, 0, 3, 0].into()))
        .unwrap();
    // No outcome, and no second pull of the dropped offer.
    assert!(next(&mut ws, SHORT).is_none(), "answered or pulled again");
    // The session is up: a state frame is still heard.
    ws.send(Message::Binary(state().into())).unwrap();
    assert!(next(&mut ws, SHORT).is_none());
    ws.close(None).ok();
    let (end, link, changes) = handle.join().unwrap();
    assert_eq!(end, End::Closed);
    assert!(changes.contains(&Change::Status(Status::UpdateNeeded)));
    assert!(
        changes.contains(&Change::State),
        "the session stopped hearing"
    );
    assert!(link.held().is_none());
}

#[test]
fn a_written_image_has_its_outcome_flushed_before_the_restart_hook() {
    let mut peer = Scripted::new(vec![9; 10]);
    let mut rig = Rig::default();
    let mut link = Link::new(4096);
    hear(&mut link, offer(1, 10));
    assert_eq!(
        offers(&mut peer, &mut rig, &mut link, &mut |_, _| {}),
        Ok(true)
    );
    assert_eq!(peer.outcomes(), [Verdict::Written]);
    // One flush, after the outcome (the want and the outcome are the two messages).
    assert_eq!(peer.flushed_at, [peer.sent.len()]);
    assert_eq!(rig.written, 1);
    // The icon came on at the begin and is left on for the restart.
    assert_eq!(rig.tray.0, ["on"]);
}

#[test]
fn a_flush_that_fails_still_ends_in_the_restart_hook() {
    let mut peer = Scripted::new(vec![9; 10]);
    peer.fail_flush = true;
    let mut rig = Rig::default();
    let mut link = Link::new(4096);
    hear(&mut link, offer(1, 10));
    assert_eq!(
        offers(&mut peer, &mut rig, &mut link, &mut |_, _| {}),
        Ok(true)
    );
    assert_eq!(peer.flushed_at.len(), 1);
    assert_eq!(rig.written, 1);
}

#[test]
fn a_refused_offer_never_shows_the_icon_and_flushes_and_restarts_nothing() {
    for reason in [
        protocol::Reason::Unsupported,
        protocol::Reason::AlreadyHere,
        protocol::Reason::TooLarge,
    ] {
        let mut peer = Scripted::new(vec![9; 10]);
        let mut rig = Rig::default();
        rig.store.refuse = Some(reason);
        let mut link = Link::new(4096);
        hear(&mut link, offer(1, 10));
        assert_eq!(
            offers(&mut peer, &mut rig, &mut link, &mut |_, _| {}),
            Ok(true)
        );
        assert_eq!(peer.outcomes(), [Verdict::Refused(reason)]);
        assert!(rig.tray.0.is_empty(), "{reason:?}: {:?}", rig.tray.0);
        assert!(peer.flushed_at.is_empty());
        assert_eq!(rig.written, 0);
    }
}

#[test]
fn a_failed_download_clears_the_icon_and_does_not_restart() {
    let mut peer = Scripted::new(vec![9; 10]);
    peer.lose_at = Some(0);
    let mut rig = Rig::default();
    let mut link = Link::new(4096);
    hear(&mut link, offer(1, 10));
    assert_eq!(
        offers(&mut peer, &mut rig, &mut link, &mut |_, _| {}),
        Err(link::Lost)
    );
    assert_eq!(rig.tray.0, ["on", "off"]);
    assert_eq!(rig.written, 0);
}

/// A session that serves `outbox` and holds bulk messages of up to `bulk` bytes, with `rig`
/// taking updates.
fn acting(
    port: u16,
    outbox: Outbox,
    bulk: usize,
    rig: Rig,
) -> thread::JoinHandle<(End, Link, Vec<Change>)> {
    thread::spawn(move || {
        let (settings, timing) = (settings(port), quick());
        let stream = plain(&settings, &timing).unwrap();
        let mut link = Link::new(4096).with_bulk(bulk).with_outbox(outbox);
        let mut changes = Vec::new();
        let mut rig = rig;
        let end = session(
            stream,
            &settings,
            &timing,
            None,
            &mut || None,
            &mut rig,
            &mut link::Feed::off(),
            &mut link,
            &mut |c, _| changes.push(c),
        );
        (end, link, changes)
    })
}

fn act(seq: u16) -> Act {
    Act {
        seq,
        action: Action::Cookbook { held: None },
    }
}

fn is_act(frame: Option<FromDevice<'static>>, seq: u16) -> bool {
    matches!(frame, Some(FromDevice::Act(a)) if a == act(seq))
}

#[test]
fn an_act_goes_out_on_the_next_pass_and_never_twice() {
    let (listener, port) = listener();
    let outbox = Outbox::new();
    let handle = acting(port, outbox.clone(), 0, Rig::default());
    let (mut ws, _) = accept(&listener);
    outbox.put(act(1), Instant::now() + LONG).unwrap();
    assert!(is_act(next(&mut ws, LONG), 1));
    // Passes go by (reads of 20 ms), and nothing more is written.
    assert!(next(&mut ws, SHORT).is_none());
    assert!(outbox.is_empty());
    // Too late to take back: it is on the wire.
    assert!(!outbox.cancel(1));
    outbox.put(act(2), Instant::now() + LONG).unwrap();
    outbox.put(act(3), Instant::now() + LONG).unwrap();
    assert!(is_act(next(&mut ws, LONG), 2));
    assert!(is_act(next(&mut ws, LONG), 3));
    assert!(next(&mut ws, SHORT).is_none());
    ws.close(None).ok();
    handle.join().unwrap();
}

#[test]
fn an_act_whose_pending_ended_before_the_session_took_it_is_never_written() {
    let (listener, port) = listener();
    let outbox = Outbox::new();
    // The session cannot take anything before the handshake, which waits for `accept`.
    let handle = acting(port, outbox.clone(), 0, Rig::default());
    outbox.put(act(1), Instant::now() + LONG).unwrap();
    outbox.put(act(2), Instant::now() + LONG).unwrap();
    assert!(outbox.cancel(1));
    let (mut ws, _) = accept(&listener);
    assert!(is_act(next(&mut ws, LONG), 2));
    assert!(next(&mut ws, SHORT).is_none());
    ws.close(None).ok();
    handle.join().unwrap();
}

#[test]
fn an_act_waits_in_the_outbox_across_a_dropped_connection_and_goes_once() {
    let (listener, port) = listener();
    let outbox = Outbox::new();
    let first = acting(port, outbox.clone(), 0, Rig::default());
    let (mut ws, _) = accept(&listener);
    ws.close(None).ok();
    drop(ws);
    first.join().unwrap();
    outbox.put(act(1), Instant::now() + LONG).unwrap();
    // The next connection writes it, once.
    let second = acting(port, outbox.clone(), 0, Rig::default());
    let (mut ws, _) = accept(&listener);
    assert!(is_act(next(&mut ws, LONG), 1));
    assert!(next(&mut ws, SHORT).is_none());
    ws.close(None).ok();
    second.join().unwrap();
}

#[test]
fn an_act_goes_out_between_an_updates_chunks_and_never_twice() {
    let (listener, port) = listener();
    let outbox = Outbox::new();
    let handle = acting(port, outbox.clone(), 0, Rig::default());
    let (mut ws, _) = accept(&listener);
    let size = 2 * CHUNK + 5;
    say(&mut ws, &ToDevice::Offer(offer(1, size)));
    let image: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
    for index in 0..3 {
        assert!(matches!(next(&mut ws, LONG), Some(FromDevice::Want(w)) if w.index == index));
        if index == 1 {
            // The pull is waiting for this chunk: the act leaves before it arrives.
            outbox.put(act(7), Instant::now() + LONG).unwrap();
            assert!(is_act(next(&mut ws, LONG), 7));
        }
        let at = (index * CHUNK) as usize;
        let data = &image[at..(at + CHUNK as usize).min(image.len())];
        say(
            &mut ws,
            &ToDevice::Chunk(Chunk {
                kind: protocol::Kind::App,
                index,
                data,
            }),
        );
    }
    assert!(matches!(
        next(&mut ws, LONG),
        Some(FromDevice::Outcome(Outcome {
            verdict: Verdict::Written,
            ..
        }))
    ));
    assert!(next(&mut ws, SHORT).is_none());
    ws.close(None).ok();
    let (_, link, _) = handle.join().unwrap();
    assert!(link.outbox().is_some_and(Outbox::is_empty));
}

fn cookbook() -> Vec<u8> {
    encode(&ToDevice::Cookbook(protocol::cooking::Cookbook {
        date: protocol::Date(20_000),
        rev: 9,
        partial: false,
        planned: [].as_slice().into(),
        categories: [].as_slice().into(),
        more_categories: 0,
        recipes: [].as_slice().into(),
        more: 0,
    }))
}

fn recipe() -> Vec<u8> {
    encode(&ToDevice::Recipe(protocol::cooking::Recipe {
        id: protocol::cooking::RecipeId([4; 16]),
        rev: 3,
        name: "Soup",
        meta: "4 servings",
        photo: None,
        ingredients: [].as_slice().into(),
        steps: [].as_slice().into(),
        more: 0,
    }))
}

#[test]
fn an_answer_and_bulk_messages_reach_the_sink_and_the_link_holds_the_last_bulk() {
    let (listener, port) = listener();
    let handle = acting(port, Outbox::new(), 4096, Rig::default());
    let (mut ws, _) = accept(&listener);
    let acted = Acted {
        seq: 1,
        result: ActResult::Done,
    };
    let (book, soup) = (cookbook(), recipe());
    ws.send(Message::Binary(book.clone().into())).unwrap();
    ws.send(Message::Binary(soup.clone().into())).unwrap();
    say(&mut ws, &ToDevice::Acted(acted));
    ws.close(None).ok();
    let (_, link, changes) = handle.join().unwrap();
    let wanted = [
        Change::Connected,
        Change::Status(Status::Online),
        Change::Bulk,
        Change::Heard,
        Change::Bulk,
        Change::Heard,
        Change::Acted(acted),
        Change::Heard,
    ];
    assert_eq!(changes, wanted);
    assert_eq!(link.bulk(), soup);
    assert_ne!(link.bulk(), book);
}

#[test]
fn a_bulk_message_over_the_buffer_is_said_refused_and_the_held_one_is_emptied() {
    let (listener, port) = listener();
    let (mut small, mut big) = (cookbook(), recipe());
    if small.len() > big.len() {
        std::mem::swap(&mut small, &mut big);
    }
    assert!(small.len() < big.len(), "set up");
    let handle = acting(port, Outbox::new(), small.len(), Rig::default());
    let (mut ws, _) = accept(&listener);
    ws.send(Message::Binary(small.clone().into())).unwrap();
    ws.send(Message::Binary(big.into())).unwrap();
    ws.close(None).ok();
    let (_, link, changes) = handle.join().unwrap();
    assert_eq!(
        changes.iter().filter(|c| **c == Change::Bulk).count(),
        1,
        "{changes:?}"
    );
    assert!(changes.contains(&Change::BulkRefused), "{changes:?}");
    assert!(link.bulk().is_empty());
}

#[test]
fn a_bulk_message_mid_pull_reaches_the_sink_between_chunks() {
    let (listener, port) = listener();
    let handle = acting(port, Outbox::new(), 4096, Rig::default());
    let (mut ws, _) = accept(&listener);
    say(&mut ws, &ToDevice::Offer(offer(1, CHUNK + 1)));
    let image = vec![5_u8; CHUNK as usize + 1];
    for index in 0..2 {
        assert!(matches!(next(&mut ws, LONG), Some(FromDevice::Want(w)) if w.index == index));
        if index == 1 {
            ws.send(Message::Binary(recipe().into())).unwrap();
        }
        let at = (index * CHUNK) as usize;
        let data = &image[at..(at + CHUNK as usize).min(image.len())];
        say(
            &mut ws,
            &ToDevice::Chunk(Chunk {
                kind: protocol::Kind::App,
                index,
                data,
            }),
        );
    }
    assert!(matches!(next(&mut ws, LONG), Some(FromDevice::Outcome(_))));
    ws.close(None).ok();
    let (_, link, changes) = handle.join().unwrap();
    assert!(changes.contains(&Change::Bulk), "{changes:?}");
    assert_eq!(link.bulk(), recipe());
}
