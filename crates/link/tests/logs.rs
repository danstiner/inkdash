//! The session sends the device's log to a fake add-on, a batch at a time.

mod kept;

use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::Duration;

use kept::{Kept, Shared, store, text};
use link::{Begin, Facts, Fault, Feed, Link, Mode, Settings, Timing, Updates, plain, session};
use protocol::{
    CHUNK, Chunk, Context, FromDevice, Id, Kind, Logged, Offer, Read as Decoded, Secret, TimeZone,
    ToDevice, UtcMillis, Verdict, decode, encode,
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

/// The device, for `connections` connections in a row with the same feed and link. It takes
/// offered images into memory.
fn device(
    port: u16,
    store: &Shared,
    mode: Mode,
    connections: usize,
) -> thread::JoinHandle<Vec<u8>> {
    let store = store.clone();
    thread::spawn(move || {
        let (settings, timing) = (settings(port), quick());
        let mut feed = Feed::new(Kept(store), mode);
        let mut link = Link::new(4096);
        let mut taking = Taking::default();
        for _ in 0..connections {
            let stream = plain(&settings, &timing).unwrap();
            session(
                stream,
                &settings,
                &timing,
                None,
                &mut || None,
                &mut taking,
                &mut feed,
                &mut link,
                &mut |_, _| {},
            );
        }
        taking.got
    })
}

/// A batch as the add-on reads it.
#[derive(Debug, PartialEq, Eq)]
struct Batch {
    store: u32,
    boot: u32,
    first: u32,
    lost: u32,
    lines: Vec<String>,
}

impl Batch {
    fn next(&self) -> u32 {
        self.first + self.lines.len() as u32
    }
}

/// What the device sent next, within `wait`.
enum Heard {
    Batch(Batch),
    Other(FromDevice<'static>),
    Nothing,
}

fn hear(ws: &mut WebSocket<TcpStream>, wait: Duration) -> Heard {
    ws.get_ref().set_read_timeout(Some(wait)).unwrap();
    let Ok(Message::Binary(frame)) = ws.read() else {
        return Heard::Nothing;
    };
    match decode::<FromDevice>(&frame) {
        Ok(Decoded::Message(FromDevice::Log(log))) => Heard::Batch(Batch {
            store: log.store,
            boot: log.boot,
            first: log.first,
            lost: log.lost,
            lines: log
                .records()
                .map(|r| String::from_utf8(r.text.to_vec()).unwrap())
                .collect(),
        }),
        Ok(Decoded::Message(FromDevice::Want(want))) => Heard::Other(FromDevice::Want(want)),
        Ok(Decoded::Message(FromDevice::Outcome(outcome))) => {
            Heard::Other(FromDevice::Outcome(outcome))
        }
        Ok(Decoded::Message(FromDevice::Report(report))) => {
            Heard::Other(FromDevice::Report(report))
        }
        _ => panic!("not a device message"),
    }
}

fn batch(ws: &mut WebSocket<TcpStream>) -> Batch {
    match hear(ws, LONG) {
        Heard::Batch(batch) => batch,
        Heard::Other(other) => panic!("expected a batch, heard {other:?}"),
        Heard::Nothing => panic!("expected a batch, heard nothing"),
    }
}

fn logged(ws: &mut WebSocket<TcpStream>, store: u32, next: u32) {
    let frame = encode(&ToDevice::Logged(Logged { store, next }));
    ws.send(Message::Binary(frame.into())).unwrap();
}

fn heartbeat(ws: &mut WebSocket<TcpStream>) {
    let frame = encode(&ToDevice::Heartbeat(Context {
        now: UtcMillis(1_000),
        tz: TimeZone {
            offset_s: 0,
            next: None,
        },
    }));
    ws.send(Message::Binary(frame.into())).unwrap();
}

fn acknowledged(store: &Shared) -> u32 {
    store.lock().unwrap().acknowledged()
}

#[test]
fn lines_arrive_in_order_and_each_batch_waits_for_its_acknowledgement() {
    let kept = store(40_000, 400);
    let (listener, port) = listener();
    let handle = device(port, &kept, Mode::Eager, 1);
    let mut ws = accept(&listener);
    let mut expected = 0;
    while expected < 400 {
        let batch = batch(&mut ws);
        assert_eq!((batch.first, batch.lost), (expected, 0));
        for (i, line) in batch.lines.iter().enumerate() {
            assert_eq!(*line, text(expected + i as u32));
        }
        // Nothing follows until this batch is acknowledged.
        assert!(matches!(hear(&mut ws, SHORT), Heard::Nothing));
        assert_eq!(acknowledged(&kept), expected);
        expected = batch.next();
        logged(&mut ws, batch.store, expected);
    }
    assert!(matches!(hear(&mut ws, SHORT), Heard::Nothing));
    assert_eq!(acknowledged(&kept), 400);
    ws.close(None).ok();
    handle.join().unwrap();
}

#[test]
fn a_cut_connection_sends_again_from_the_first_line_not_acknowledged() {
    let kept = store(40_000, 400);
    let (listener, port) = listener();
    let handle = device(port, &kept, Mode::Eager, 2);
    let mut ws = accept(&listener);
    let first = batch(&mut ws);
    logged(&mut ws, first.store, first.next());
    let second = batch(&mut ws);
    assert_eq!(second.first, first.next());
    // The second is cut before its acknowledgement.
    drop(ws);
    let mut ws = accept(&listener);
    let again = batch(&mut ws);
    assert_eq!(again, second);
    assert_eq!(acknowledged(&kept), first.next());
    ws.close(None).ok();
    handle.join().unwrap();
}

#[test]
fn an_acknowledgement_past_the_resend_clears_it_and_sending_goes_on() {
    let kept = store(40_000, 400);
    let (listener, port) = listener();
    let handle = device(port, &kept, Mode::Eager, 2);
    let mut ws = accept(&listener);
    let first = batch(&mut ws);
    logged(&mut ws, first.store, first.next());
    let second = batch(&mut ws);
    // The add-on took the second batch, but the cut came before it said so.
    drop(ws);
    let mut ws = accept(&listener);
    assert_eq!(batch(&mut ws), second);
    // The add-on holds more than the resend carries and answers with that.
    let held = second.next() + 10;
    logged(&mut ws, second.store, held);
    assert_eq!(batch(&mut ws).first, held);
    assert_eq!(acknowledged(&kept), held);
    ws.close(None).ok();
    handle.join().unwrap();
}

#[test]
fn an_acknowledgement_for_another_store_is_ignored() {
    let kept = store(40_000, 400);
    let (listener, port) = listener();
    let handle = device(port, &kept, Mode::Eager, 1);
    let mut ws = accept(&listener);
    let first = batch(&mut ws);
    logged(&mut ws, first.store.wrapping_add(1), first.next());
    assert!(matches!(hear(&mut ws, SHORT), Heard::Nothing));
    assert_eq!(acknowledged(&kept), 0);
    logged(&mut ws, first.store, first.next());
    assert_eq!(batch(&mut ws).first, first.next());
    assert_eq!(acknowledged(&kept), first.next());
    ws.close(None).ok();
    handle.join().unwrap();
}

/// Takes offered images into memory.
#[derive(Default)]
struct Taking {
    got: Vec<u8>,
}

impl Updates for Taking {
    type Target = Self;

    fn facts(&mut self) -> Facts {
        Facts {
            pending: false,
            plugged_in: true,
            page_open: false,
        }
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
fn nothing_is_sent_during_a_transfer_and_the_next_batch_follows_it() {
    let kept = store(40_000, 400);
    let (listener, port) = listener();
    let handle = device(port, &kept, Mode::Eager, 1);
    let mut ws = accept(&listener);
    // The first batch goes before anything is heard. Its acknowledgement arrives with the
    // offer, so it is heard inside the transfer, and the device must wait it out.
    let first = batch(&mut ws);
    let size = 2 * CHUNK + 5;
    let offer = Offer {
        kind: Kind::App,
        id: Id::new([4; 16]),
        size,
    };
    ws.send(Message::Binary(encode(&ToDevice::Offer(offer)).into()))
        .unwrap();
    logged(&mut ws, first.store, first.next());
    let image: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
    for index in 0..3 {
        match hear(&mut ws, LONG) {
            Heard::Other(FromDevice::Want(want)) => assert_eq!(want.index, index),
            Heard::Batch(_) => panic!("a batch during the transfer"),
            _ => panic!("expected a want"),
        }
        let at = (index * CHUNK) as usize;
        let data = &image[at..(at + CHUNK as usize).min(image.len())];
        let chunk = ToDevice::Chunk(Chunk {
            kind: Kind::App,
            index,
            data,
        });
        ws.send(Message::Binary(encode(&chunk).into())).unwrap();
    }
    assert!(matches!(
        hear(&mut ws, LONG),
        Heard::Other(FromDevice::Outcome(link_outcome)) if link_outcome.verdict == Verdict::Written
    ));
    // The acknowledgement heard during the transfer is taken once it ends.
    assert_eq!(batch(&mut ws).first, first.next());
    ws.close(None).ok();
    assert_eq!(handle.join().unwrap(), image);
}

#[test]
fn riding_sends_a_batch_only_after_the_add_on_speaks() {
    let kept = store(40_000, 400);
    let (listener, port) = listener();
    let handle = device(port, &kept, Mode::Riding, 1);
    let mut ws = accept(&listener);
    assert!(matches!(hear(&mut ws, SHORT), Heard::Nothing));
    heartbeat(&mut ws);
    let first = batch(&mut ws);
    assert_eq!(first.first, 0);
    // The acknowledgement is itself a frame heard: the next batch rides on it.
    logged(&mut ws, first.store, first.next());
    assert_eq!(batch(&mut ws).first, first.next());
    ws.close(None).ok();
    handle.join().unwrap();
}
