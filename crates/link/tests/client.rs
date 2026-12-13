use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::{Duration, Instant};

use link::{Change, End, Link, Settings, Status, Stored, Timing, Wifi, plain, run, session};
use protocol::{
    AppSlot, Clock, Context, DashState, Day, FromDevice, Held, Id, LayoutId, Read as Decoded,
    Report, Secret, Slot, SlotState, Slots, TimeZone, ToDevice, Using, UtcMillis, Why, Widget,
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
        starts: UtcMillis(starts),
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
                tomorrow: day(86_400_000),
            }),
        }]),
        locale: None,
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
        battery: None,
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
            Change::Status(Status::Online),
            Change::State,
            Change::Heard
        ]
    );
    assert!(link.state().is_some());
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
