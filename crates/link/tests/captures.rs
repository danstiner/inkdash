//! The session answers a capture request to a fake add-on from a fake source.

use std::collections::VecDeque;
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use link::{
    Begin, CaptureFeed, Captures, Facts, Fault, Feed, Link, NoLogs, Settings, Timing, Updates,
    plain, session,
};
use protocol::{
    CHUNK, Capture, Captured, Chunk, FromDevice, Id, Kind, Offer, Part, Read as Decoded, Secret,
    ToDevice, Verdict, decode, encode,
};
use tungstenite::handshake::server::{Request, Response};
use tungstenite::{Message, WebSocket, accept_hdr};

fn settings(port: u16) -> Settings {
    Settings {
        host: "127.0.0.1".into(),
        port,
        token: Secret::new("invented-token-0000"),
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

const SHORT: Duration = Duration::from_millis(300);
const LONG: Duration = Duration::from_secs(5);

fn listener() -> (TcpListener, u16) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    (listener, port)
}

fn accept(listener: &TcpListener) -> WebSocket<TcpStream> {
    let (stream, _) = listener.accept().unwrap();
    accept_hdr(stream, |_: &Request, res: Response| Ok(res)).unwrap()
}

/// A part, owned.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Step {
    Begin(u16, u16, u32),
    Piece(Vec<u8>),
    End(u32, u32, u32),
    Failed(String),
}

/// What the fake source was told, and what it holds back.
#[derive(Default)]
struct Told {
    requests: Vec<u32>,
    abandoned: u32,
    /// The parts it gives for each request.
    script: Vec<Step>,
    /// It gives no part while this is set.
    hold: bool,
    /// How many parts it has given.
    served: usize,
}

type Shared = Arc<Mutex<Told>>;

struct Fake {
    told: Shared,
    queue: VecDeque<Step>,
    given: Option<Step>,
}

impl Fake {
    fn new(told: &Shared) -> Self {
        Fake {
            told: told.clone(),
            queue: VecDeque::new(),
            given: None,
        }
    }
}

impl Captures for Fake {
    fn request(&mut self, id: u32) {
        let mut told = self.told.lock().unwrap();
        told.requests.push(id);
        self.queue = told.script.clone().into();
    }

    fn next(&mut self) -> Option<Part<'_>> {
        if self.told.lock().unwrap().hold {
            return None;
        }
        self.given = Some(self.queue.pop_front()?);
        self.told.lock().unwrap().served += 1;
        Some(match self.given.as_ref()? {
            Step::Begin(width, height, bytes) => Part::Begin {
                width: *width,
                height: *height,
                bytes: *bytes,
            },
            Step::Piece(piece) => Part::Piece(piece),
            Step::End(pieces, bytes, hash) => Part::End {
                pieces: *pieces,
                bytes: *bytes,
                hash: *hash,
            },
            Step::Failed(reason) => Part::Failed(reason),
        })
    }

    fn abandon(&mut self) {
        self.told.lock().unwrap().abandoned += 1;
        self.queue.clear();
    }
}

/// The device, for one connection. It takes offered images into memory.
fn device(port: u16, told: &Shared) -> thread::JoinHandle<Vec<u8>> {
    device_timed(port, told, quick())
}

fn device_timed(port: u16, told: &Shared, timing: Timing) -> thread::JoinHandle<Vec<u8>> {
    let told = told.clone();
    thread::spawn(move || {
        let settings = settings(port);
        let mut captures = CaptureFeed::new(Fake::new(&told));
        let mut link = Link::new(4096);
        let mut taking = Taking::default();
        let stream = plain(&settings, &timing).unwrap();
        session(
            stream,
            &settings,
            &timing,
            None,
            &mut || None,
            &mut taking,
            &mut Feed::<NoLogs>::off(),
            &mut captures,
            &mut link,
            &mut |_, _| {},
        );
        taking.got
    })
}

/// What the add-on heard next, within `wait`.
#[derive(Debug, PartialEq, Eq)]
enum Heard {
    Captured(u32, Step),
    Want(u32),
    Written,
    Nothing,
}

fn hear(ws: &mut WebSocket<TcpStream>, wait: Duration) -> Heard {
    ws.get_ref().set_read_timeout(Some(wait)).unwrap();
    let Ok(Message::Binary(frame)) = ws.read() else {
        return Heard::Nothing;
    };
    match decode::<FromDevice>(&frame) {
        Ok(Decoded::Message(FromDevice::Captured(Captured { id, part }))) => {
            Heard::Captured(id, step(part))
        }
        Ok(Decoded::Message(FromDevice::Want(want))) => Heard::Want(want.index),
        Ok(Decoded::Message(FromDevice::Outcome(outcome)))
            if outcome.verdict == Verdict::Written =>
        {
            Heard::Written
        }
        // The report the session sends on connecting is not asked for here.
        Ok(Decoded::Message(FromDevice::Report(_))) => hear(ws, wait),
        other => panic!("unexpected {other:?}"),
    }
}

fn step(part: Part) -> Step {
    match part {
        Part::Begin {
            width,
            height,
            bytes,
        } => Step::Begin(width, height, bytes),
        Part::Piece(piece) => Step::Piece(piece.to_vec()),
        Part::End {
            pieces,
            bytes,
            hash,
        } => Step::End(pieces, bytes, hash),
        Part::Failed(reason) => Step::Failed(reason.into()),
    }
}

fn request(ws: &mut WebSocket<TcpStream>, id: u32) {
    let frame = encode(&ToDevice::Capture(Capture { id }));
    ws.send(Message::Binary(frame.into())).unwrap();
}

fn told(script: Vec<Step>, hold: bool) -> Shared {
    Arc::new(Mutex::new(Told {
        script,
        hold,
        ..Told::default()
    }))
}

/// A capture of two pieces.
fn whole() -> Vec<Step> {
    vec![
        Step::Begin(800, 600, 240_000),
        Step::Piece(vec![1, 2, 3, 4]),
        Step::Piece(vec![5, 6, 7]),
        Step::End(2, 7, 0xdead_beef),
    ]
}

#[test]
fn a_request_reaches_the_source_and_its_parts_arrive_in_order() {
    let told = told(whole(), false);
    let (listener, port) = listener();
    let handle = device(port, &told);
    let mut ws = accept(&listener);
    request(&mut ws, 41);
    for step in whole() {
        assert_eq!(hear(&mut ws, LONG), Heard::Captured(41, step));
    }
    assert_eq!(hear(&mut ws, SHORT), Heard::Nothing);
    assert_eq!(told.lock().unwrap().requests, [41]);
    ws.close(None).ok();
    handle.join().unwrap();
    // A finished capture is not abandoned by the close.
    assert_eq!(told.lock().unwrap().abandoned, 0);
}

#[test]
fn a_failure_is_sent_as_one_and_ends_the_capture() {
    let script = vec![
        Step::Begin(800, 600, 240_000),
        Step::Failed("out of memory".into()),
    ];
    let told = told(script.clone(), false);
    let (listener, port) = listener();
    let handle = device(port, &told);
    let mut ws = accept(&listener);
    request(&mut ws, 1);
    for step in script {
        assert_eq!(hear(&mut ws, LONG), Heard::Captured(1, step));
    }
    // The source is free for the next request.
    request(&mut ws, 2);
    assert_eq!(
        hear(&mut ws, LONG),
        Heard::Captured(2, Step::Begin(800, 600, 240_000))
    );
    assert_eq!(told.lock().unwrap().requests, [1, 2]);
    ws.close(None).ok();
    handle.join().unwrap();
}

#[test]
fn a_request_during_a_capture_is_ignored() {
    let told = told(whole(), true);
    let (listener, port) = listener();
    let handle = device(port, &told);
    let mut ws = accept(&listener);
    request(&mut ws, 1);
    request(&mut ws, 2);
    assert_eq!(hear(&mut ws, SHORT), Heard::Nothing);
    told.lock().unwrap().hold = false;
    for step in whole() {
        assert_eq!(hear(&mut ws, LONG), Heard::Captured(1, step));
    }
    assert_eq!(hear(&mut ws, SHORT), Heard::Nothing);
    assert_eq!(told.lock().unwrap().requests, [1]);
    ws.close(None).ok();
    handle.join().unwrap();
}

#[test]
fn a_dropped_connection_abandons_the_capture() {
    let told = told(whole(), true);
    let (listener, port) = listener();
    let handle = device(port, &told);
    let mut ws = accept(&listener);
    request(&mut ws, 1);
    assert_eq!(hear(&mut ws, SHORT), Heard::Nothing);
    drop(ws);
    handle.join().unwrap();
    let told = told.lock().unwrap();
    assert_eq!((told.requests.as_slice(), told.abandoned), (&[1][..], 1));
}

/// Takes offered images into memory.
#[derive(Default)]
struct Taking {
    got: Vec<u8>,
}

impl Updates for Taking {
    type Target = Self;

    fn facts(&mut self) -> Facts {
        Facts { pending: false }
    }

    fn parts(&mut self) -> link::Parts<'_, Self> {
        link::Parts {
            target: self,
            tray: None,
        }
    }

    fn restart(&mut self) {}
}

impl link::Target for Taking {
    fn begin(&mut self, _: &Offer) -> Result<(), Begin> {
        self.got.clear();
        Ok(())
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

#[test]
fn nothing_is_sent_during_a_transfer_and_the_parts_follow_it() {
    let told = told(whole(), false);
    let (listener, port) = listener();
    let handle = device(port, &told);
    let mut ws = accept(&listener);
    let size = 2 * CHUNK + 5;
    let offer = Offer {
        kind: Kind::App,
        id: Id::new([4; 16]),
        size,
    };
    ws.send(Message::Binary(encode(&ToDevice::Offer(offer)).into()))
        .unwrap();
    request(&mut ws, 8);
    let image: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
    for index in 0..3 {
        assert_eq!(hear(&mut ws, LONG), Heard::Want(index));
        let at = (index * CHUNK) as usize;
        let data = &image[at..(at + CHUNK as usize).min(image.len())];
        let chunk = ToDevice::Chunk(Chunk {
            kind: Kind::App,
            index,
            data,
        });
        ws.send(Message::Binary(encode(&chunk).into())).unwrap();
    }
    assert_eq!(hear(&mut ws, LONG), Heard::Written);
    for step in whole() {
        assert_eq!(hear(&mut ws, LONG), Heard::Captured(8, step));
    }
    ws.close(None).ok();
    assert_eq!(handle.join().unwrap(), image);
}

#[test]
fn a_device_that_cannot_capture_says_so() {
    let (listener, port) = listener();
    let handle = thread::spawn(move || {
        let (settings, timing) = (settings(port), quick());
        let stream = plain(&settings, &timing).unwrap();
        session(
            stream,
            &settings,
            &timing,
            None,
            &mut || None,
            &mut Taking::default(),
            &mut Feed::<NoLogs>::off(),
            &mut CaptureFeed::off(),
            &mut Link::new(4096),
            &mut |_, _| {},
        );
    });
    let mut ws = accept(&listener);
    request(&mut ws, 3);
    assert!(matches!(
        hear(&mut ws, LONG),
        Heard::Captured(3, Step::Failed(_))
    ));
    ws.close(None).ok();
    handle.join().unwrap();
}

/// A capture of `pieces` pieces.
fn long(pieces: u32) -> Vec<Step> {
    let mut script = vec![Step::Begin(800, 600, 240_000)];
    script.extend((0..pieces).map(|i| Step::Piece(vec![i as u8; 3000])));
    script.push(Step::End(pieces, 3000 * pieces, 0xdead_beef));
    script
}

#[test]
fn a_long_capture_does_not_wait_a_read_timeout_per_part() {
    let timing = Timing {
        read: Duration::from_secs(5),
        ..quick()
    };
    let script = long(60);
    let told = told(script.clone(), false);
    let (listener, port) = listener();
    let handle = device_timed(port, &told, timing);
    let mut ws = accept(&listener);
    let started = Instant::now();
    request(&mut ws, 5);
    for step in script {
        assert_eq!(hear(&mut ws, LONG), Heard::Captured(5, step));
    }
    // One read timeout would already be five seconds; the parts do not wait for one.
    assert!(started.elapsed() < Duration::from_secs(2));
    ws.close(None).ok();
    handle.join().unwrap();
}

#[test]
fn a_stalled_link_gets_no_more_parts_until_it_flushes() {
    // The add-on does not read, so its receive buffer and the device's send buffer fill. The
    // capture is far larger than both.
    let pieces = 3000;
    let script = long(pieces);
    let told = told(script.clone(), false);
    let timing = Timing {
        connect: Duration::from_millis(500),
        ..quick()
    };
    let (listener, port) = listener();
    let handle = device_timed(port, &told, timing);
    let mut ws = accept(&listener);
    request(&mut ws, 6);
    thread::sleep(Duration::from_secs(3));
    let stalled = told.lock().unwrap().served;
    assert!(stalled > 1 && stalled < pieces as usize / 2, "{stalled}");
    thread::sleep(Duration::from_secs(1));
    assert_eq!(told.lock().unwrap().served, stalled);
    // Reading again lets the rest through, in order.
    for step in script {
        assert_eq!(hear(&mut ws, LONG), Heard::Captured(6, step));
    }
    ws.close(None).ok();
    handle.join().unwrap();
}
