//! The client against a `tungstenite` server on a thread, on localhost only.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::Duration;

use link::{Change, End, Link, Settings, Status, Timing, plain, session};
use protocol::{
    Clock, Context, DashState, Day, LayoutId, Secret, Slot, Slots, TimeZone, ToDevice, UtcMillis,
    Widget, encode, home,
};
use tungstenite::handshake::server::{Request, Response};
use tungstenite::{Message, WebSocket, accept_hdr};

const TOKEN: &str = "invented-token-0000";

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
        starts: UtcMillis(starts),
        weekday: "Tuesday",
        date: "9 December",
    };
    encode(&ToDevice::State(DashState {
        context: context(),
        layout: LayoutId::HOME,
        slots: Slots::from(vec![Slot {
            id: home::TOP_1,
            widget: Widget::Clock(Clock {
                today: day(0),
                tomorrow: day(86_400_000),
            }),
        }]),
    }))
}

/// Accepts one upgrade and hands back the headers it carried.
fn accept(listener: &TcpListener) -> (WebSocket<TcpStream>, Vec<(String, String)>) {
    let (stream, _) = listener.accept().unwrap();
    let mut seen = Vec::new();
    let ws = accept_hdr(stream, |req: &Request, res: Response| {
        seen.push((":path".into(), req.uri().path().to_owned()));
        for (name, value) in req.headers() {
            seen.push((name.as_str().to_owned(), value.to_str().unwrap().to_owned()));
        }
        Ok(res)
    })
    .unwrap();
    (ws, seen)
}

/// Runs one session on a thread; the result comes back with the link.
fn client(port: u16, timing: Timing) -> thread::JoinHandle<(End, Link, Vec<Change>)> {
    thread::spawn(move || {
        let settings = settings(port);
        let stream = plain(&settings, &timing).unwrap();
        let mut link = Link::new(4096);
        let mut changes = Vec::new();
        let end = session(stream, &settings, &timing, &mut link, &mut |c, _| {
            changes.push(c)
        });
        (end, link, changes)
    })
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
fn nothing_is_sent_after_the_upgrade() {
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
fn a_state_reaches_the_sink() {
    let (listener, port) = listener();
    let handle = client(port, quick());
    let (mut ws, _) = accept(&listener);
    ws.send(Message::Text("not cbor".into())).unwrap();
    ws.send(Message::Binary(state().into())).unwrap();
    // The close comes after the state, so the client has read the state by then.
    ws.close(None).ok();
    let (end, link, changes) = handle.join().unwrap();
    assert_eq!(end, End::Closed);
    assert!(changes.contains(&Change::State), "{changes:?}");
    assert_eq!(link.state().unwrap().context, context());
    assert_eq!(link.status(), Status::Online);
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
    assert!(changes.is_empty() && link.state().is_none());
}
