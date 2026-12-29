use std::sync::Arc;
use std::time::Duration;

use addon::requests::{self, Handler};
use addon::server::{Encoded, Server, Timing, token_matches};
use futures_util::{SinkExt, StreamExt};
use protocol::{
    CURRENT, Context, DashState, FromDevice, Hello, LayoutId, Read, RequestKind, RequestResult,
    Response, Secret, ShortName, Slots, TimeZone, Timer, TimerState, ToDevice, UtcMillis,
    UtcSeconds, Version, decode, encode,
};
use tokio::io::{DuplexStream, duplex};
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep};
use tokio_tungstenite::tungstenite::http::{Request, StatusCode};
use tokio_tungstenite::tungstenite::{Error, Message};
use tokio_tungstenite::{WebSocketStream, client_async};

const TOKEN: &str = "invented-token-0123456789abcdef0123456789";
const TIMING: Timing = Timing {
    heartbeat_every: Duration::from_secs(60),
    quiet_limit: Duration::from_secs(180),
    upgrade_within: Duration::from_secs(10),
};

fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

fn context(ms: i64) -> Context {
    Context {
        now: UtcMillis(ms),
        tz: TimeZone {
            offset_s: 0,
            next: None,
        },
    }
}

/// The server's clock in most tests.
const NOW: i64 = 7;

/// An encoded state that differs from the others by `n`, built at a time long before `NOW`.
fn state(n: i64) -> Encoded {
    Some(encoded(n, context(n - 3_600_000)).into())
}

/// What a device is sent for `state(n)`: the same state, with the context at send time.
fn sent(n: i64) -> Vec<u8> {
    encoded(n, context(NOW))
}

fn encoded(n: i64, context: Context) -> Vec<u8> {
    let state = DashState {
        context,
        layout: LayoutId(n as u8),
        slots: Slots::from(Vec::new()),
        locale: None,
        timers: None,
    };
    encode(&ToDevice::State(state))
}

fn wrong() -> Upgrade {
    Upgrade {
        token: Some("another-invented-token"),
        ..Upgrade::default()
    }
}

type Client = WebSocketStream<DuplexStream>;

/// What a client sends in the upgrade; the default is a good one.
struct Upgrade {
    path: &'static str,
    token: Option<&'static str>,
    hello: bool,
    major: u16,
    /// The in-memory pipe's size each way.
    buffer: usize,
    /// The whole `Authorization` value, sent instead of the token's.
    raw_auth: Option<Vec<u8>>,
}

impl Default for Upgrade {
    fn default() -> Self {
        Upgrade {
            path: "/live",
            token: Some(TOKEN),
            hello: true,
            major: CURRENT.major,
            buffer: 64 * 1024,
            raw_auth: None,
        }
    }
}

type Allow = fn(&Hello, &Secret) -> bool;

struct Rig {
    server: Arc<Server<Allow, fn() -> Context>>,
    states: watch::Sender<Encoded>,
}

fn rig(first: Encoded) -> Rig {
    fn now() -> Context {
        context(NOW)
    }
    rig_at(first, now)
}

fn rig_at(first: Encoded, now: fn() -> Context) -> Rig {
    fn allow(_: &Hello, token: &Secret) -> bool {
        token_matches(&Secret::new(TOKEN), token)
    }
    let (states, rx) = watch::channel(first);
    let server = Server::new(allow as fn(&Hello, &Secret) -> bool, rx, now, TIMING);
    Rig {
        server: Arc::new(server),
        states,
    }
}

/// A rig whose server handles requests with `handler`.
fn rig_handling(handler: Handler) -> Rig {
    let Rig { server, states } = rig(None);
    let server = Arc::into_inner(server).expect("not yet shared");
    Rig {
        server: Arc::new(server.requests(handler)),
        states,
    }
}

impl Rig {
    async fn connect(&self, device: &str, up: Upgrade) -> (Result<Client, Error>, JoinHandle<()>) {
        let (near, far) = duplex(up.buffer);
        let server = self.server.clone();
        let task = tokio::spawn(async move { server.handle(far).await });
        let mut request = Request::builder()
            .uri(format!("ws://house{}", up.path))
            .header("Host", "house")
            .header("Connection", "Upgrade")
            .header("Upgrade", "websocket")
            .header("Sec-WebSocket-Version", "13")
            .header(
                "Sec-WebSocket-Key",
                tokio_tungstenite::tungstenite::handshake::client::generate_key(),
            );
        if let Some(raw) = &up.raw_auth {
            request = request.header("Authorization", raw.as_slice());
        } else if let Some(token) = up.token {
            request = request.header("Authorization", format!("Bearer {token}"));
        }
        if up.hello {
            let hello = Hello {
                protocol: Version {
                    major: up.major,
                    minor: 0,
                },
                device: device.into(),
                firmware: "0.0.0".into(),
            };
            for (name, value) in hello.headers() {
                request = request.header(name, value);
            }
        }
        let upgraded = client_async(request.body(()).unwrap(), near).await;
        (upgraded.map(|(ws, _)| ws), task)
    }

    async fn join(&self, device: &str) -> Client {
        self.connect(device, Upgrade::default())
            .await
            .0
            .expect("upgrade")
    }
}

fn refusal(result: Result<Client, Error>) -> StatusCode {
    match result {
        Err(Error::Http(response)) => response.status(),
        Err(e) => panic!("not an HTTP answer: {e}"),
        Ok(_) => panic!("upgraded"),
    }
}

async fn binary<S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin>(
    ws: &mut WebSocketStream<S>,
) -> Vec<u8> {
    loop {
        match ws.next().await.expect("open").expect("frame") {
            Message::Binary(bytes) => return bytes.to_vec(),
            _ => continue,
        }
    }
}

fn is_heartbeat(bytes: &[u8]) -> bool {
    matches!(
        decode::<ToDevice>(bytes),
        Ok(Read::Message(ToDevice::Heartbeat(_)))
    )
}

#[tokio::test(start_paused = true)]
async fn unknown_path_is_404() {
    let r = rig(None);
    let up = Upgrade {
        path: "/other",
        ..Upgrade::default()
    };
    assert_eq!(
        refusal(r.connect("a1b2c3", up).await.0),
        StatusCode::NOT_FOUND
    );
}

#[tokio::test(start_paused = true)]
async fn no_token_or_wrong_tokens_never_keep_the_right_one_out() {
    let r = rig(None);
    let none = Upgrade {
        token: None,
        ..Upgrade::default()
    };
    assert_eq!(
        refusal(r.connect("a1b2c3", none).await.0),
        StatusCode::UNAUTHORIZED
    );
    for _ in 0..20 {
        let (result, task) = r.connect("a1b2c3", wrong()).await;
        assert_eq!(refusal(result), StatusCode::UNAUTHORIZED);
        task.await.unwrap();
    }
    assert!(r.connect("a1b2c3", Upgrade::default()).await.0.is_ok());
}

#[tokio::test(start_paused = true)]
async fn a_slow_upgrade_is_dropped() {
    let r = rig(None);
    let (near, far) = duplex(1024);
    let server = r.server.clone();
    let task = tokio::spawn(async move { server.handle(far).await });
    let start = tokio::time::Instant::now();
    task.await.unwrap();
    assert_eq!(start.elapsed(), TIMING.upgrade_within);
    drop(near);
}

#[tokio::test(start_paused = true)]
async fn no_hello_headers_no_socket() {
    let r = rig(state(1));
    let up = Upgrade {
        hello: false,
        ..Upgrade::default()
    };
    assert_eq!(
        refusal(r.connect("a1b2c3", up).await.0),
        StatusCode::BAD_REQUEST
    );
}

/// A state built an hour ago carries the time of the connection, not of its building.
#[tokio::test(start_paused = true)]
async fn the_first_state_is_stamped_when_sent() {
    const HOUR: i64 = 3_600_000;
    fn an_hour_on() -> Context {
        context(HOUR)
    }
    let r = rig_at(Some(encoded(1, context(0)).into()), an_hour_on);
    let mut ws = r.join("a1b2c3").await;
    assert_eq!(binary(&mut ws).await, encoded(1, context(HOUR)));
}

#[tokio::test(start_paused = true)]
async fn the_same_state_is_not_sent_twice() {
    let r = rig(state(1));
    let mut ws = r.join("a1b2c3").await;
    assert_eq!(binary(&mut ws).await, sent(1));
    r.states.send(state(1)).unwrap();
    r.states.send(state(2)).unwrap();
    r.states.send(state(2)).unwrap();
    assert_eq!(binary(&mut ws).await, sent(2));
    r.states.send(state(2)).unwrap();
    // Only heartbeats follow.
    assert!(is_heartbeat(&binary(&mut ws).await));
}

#[tokio::test(start_paused = true)]
async fn a_new_state_is_sent_once_to_each_device() {
    let r = rig(state(1));
    let mut a = r.join("a1b2c3").await;
    let mut b = r.join("d4e5f6").await;
    assert_eq!(binary(&mut a).await, sent(1));
    r.states.send(state(2)).unwrap();
    assert_eq!(binary(&mut a).await, sent(2));
    assert_eq!(binary(&mut b).await, sent(1));
    assert_eq!(binary(&mut b).await, sent(2));
    assert!(is_heartbeat(&binary(&mut a).await));
    assert!(is_heartbeat(&binary(&mut b).await));
}

#[tokio::test(start_paused = true)]
async fn a_heartbeat_and_a_ping_every_period() {
    let r = rig(None);
    let mut ws = r.join("a1b2c3").await;
    let start = Instant::now();
    for n in 1..=3 {
        let bytes = binary_then_ping(&mut ws).await;
        let Ok(Read::Message(message)) = decode::<ToDevice>(&bytes) else {
            panic!("not a message");
        };
        assert_eq!(message, ToDevice::Heartbeat(context(NOW)));
        assert_eq!(start.elapsed(), secs(60 * n));
    }
}

async fn binary_then_ping(ws: &mut Client) -> Vec<u8> {
    let heartbeat = binary(ws).await;
    loop {
        match ws.next().await.expect("open").expect("frame") {
            Message::Ping(_) => return heartbeat,
            Message::Binary(_) => panic!("a second message"),
            _ => {}
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_silent_device_is_dropped() {
    let r = rig(None);
    let (ws, task) = r.connect("a1b2c3", Upgrade::default()).await;
    let _ws = ws.unwrap();
    let start = Instant::now();
    task.await.unwrap();
    assert_eq!(start.elapsed(), TIMING.quiet_limit);
}

#[tokio::test(start_paused = true)]
async fn a_device_that_stops_reading_is_dropped_at_the_quiet_limit() {
    let r = rig(None);
    let up = Upgrade {
        buffer: 20,
        ..Upgrade::default()
    };
    let (ws, task) = r.connect("a1b2c3", up).await;
    // Never read: the pipe fills and a send blocks.
    let _ws = ws.unwrap();
    let start = Instant::now();
    task.await.unwrap();
    assert_eq!(start.elapsed(), TIMING.quiet_limit);
}

#[tokio::test(start_paused = true)]
async fn a_device_that_only_pings_stays() {
    let r = rig(None);
    let (ws, task) = r.connect("a1b2c3", Upgrade::default()).await;
    let mut ws = ws.unwrap();
    for _ in 0..5 {
        sleep(secs(100)).await;
        ws.send(Message::Ping(Vec::new().into())).await.unwrap();
        assert!(!task.is_finished());
    }
    let mut pongs = 0;
    while let Ok(Some(Ok(frame))) = tokio::time::timeout(secs(1), ws.next()).await {
        pongs += usize::from(matches!(frame, Message::Pong(_)));
    }
    assert_eq!(pongs, 5);
    ws.close(None).await.unwrap();
    task.await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn another_major_is_told_and_closed() {
    let r = rig(state(1));
    let up = Upgrade {
        major: CURRENT.major + 1,
        ..Upgrade::default()
    };
    let (ws, task) = r.connect("a1b2c3", up).await;
    let mut ws = ws.unwrap();
    // One heartbeat in our own version, never the state.
    assert!(is_heartbeat(&binary(&mut ws).await));
    while let Some(Ok(frame)) = ws.next().await {
        assert!(matches!(frame, Message::Close(_)), "{frame:?}");
    }
    task.await.unwrap();
}

async fn request(ws: &mut Client, seq: u8, kind: RequestKind) {
    let frame = encode(&FromDevice::Request(protocol::Request { seq, kind }));
    ws.send(Message::Binary(frame.into())).await.unwrap();
}

fn response(seq: u8, result: RequestResult) -> Vec<u8> {
    encode(&ToDevice::Response(Response { seq, result }))
}

#[tokio::test(start_paused = true)]
async fn a_read_sends_its_frame_before_done_and_no_frame_for_a_current_etag() {
    let r = rig_handling(requests::sample());
    let mut ws = r.join("a1b2c3").await;
    request(&mut ws, 1, RequestKind::Cookbook { etag: None }).await;
    let frame = binary(&mut ws).await;
    let Ok(Read::Message(ToDevice::Cookbook(cookbook))) = decode::<ToDevice>(&frame) else {
        panic!("not a cookbook");
    };
    assert!(!cookbook.recipes.is_empty());
    assert_eq!(binary(&mut ws).await, response(1, RequestResult::Done));
    let etag = Some(cookbook.etag);
    request(&mut ws, 2, RequestKind::Cookbook { etag }).await;
    assert_eq!(binary(&mut ws).await, response(2, RequestResult::Done));
}

#[tokio::test(start_paused = true)]
async fn the_largest_picture_is_sent_whole_before_done_and_another_id_has_changed() {
    use addon::picture::Prepared;
    use addon::showcase::Pick;
    let pick = Pick {
        title: String::new(),
        caption: "\u{2605}".into(),
        note: String::new(),
        picture: Arc::new(Prepared {
            width: 504,
            height: 756,
            pixels: (0..protocol::PICTURE_PIXELS_MAX).map(|i| i as u8).collect(),
        }),
    };
    let (_held, picks) = tokio::sync::watch::channel(Some(pick.clone()));
    let r = rig_handling(requests::with_picture(requests::sample(), picks));
    let mut ws = r.join("a1b2c3").await;
    request(&mut ws, 1, RequestKind::Picture { id: pick.id() }).await;
    let frame = binary(&mut ws).await;
    assert!(frame.len() <= protocol::PICTURE_MESSAGE_MAX);
    let Ok(Read::Message(ToDevice::Picture(picture))) = decode::<ToDevice>(&frame) else {
        panic!("not a picture");
    };
    assert_eq!(
        (picture.id, picture.width, picture.height),
        (pick.id(), 504, 756)
    );
    assert_eq!(&picture.pixels[..], &pick.picture.pixels[..]);
    assert_eq!(binary(&mut ws).await, response(1, RequestResult::Done));
    let other = protocol::PictureId(pick.id().0 ^ 1);
    request(&mut ws, 2, RequestKind::Picture { id: other }).await;
    assert_eq!(binary(&mut ws).await, response(2, RequestResult::Changed));
}

#[tokio::test(start_paused = true)]
async fn a_request_past_its_deadline_gets_its_response_and_the_connection_goes_on() {
    let r = rig_handling(Box::new(|_| Box::pin(std::future::pending())));
    let mut ws = r.join("a1b2c3").await;
    let start = Instant::now();
    request(&mut ws, 1, RequestKind::Cookbook { etag: None }).await;
    // A state goes out while the request is in progress.
    sleep(secs(5)).await;
    r.states.send(state(1)).unwrap();
    assert_eq!(binary(&mut ws).await, sent(1));
    assert_eq!(start.elapsed(), secs(5));
    assert_eq!(binary(&mut ws).await, response(1, RequestResult::TimedOut));
    assert_eq!(start.elapsed(), secs(8));
    request(&mut ws, 2, RequestKind::Cookbook { etag: None }).await;
    assert_eq!(binary(&mut ws).await, response(2, RequestResult::TimedOut));
    assert_eq!(start.elapsed(), secs(16));
}

#[tokio::test(start_paused = true)]
async fn a_request_nothing_handles_gets_unknown() {
    let r = rig(None);
    let mut ws = r.join("a1b2c3").await;
    request(&mut ws, 7, RequestKind::Unknown).await;
    assert_eq!(binary(&mut ws).await, response(7, RequestResult::Unknown));
}

#[tokio::test(start_paused = true)]
async fn another_request_replaces_the_one_in_progress() {
    let r = rig_handling(Box::new(|kind| match kind {
        RequestKind::Cookbook { .. } => Box::pin(async { (None, RequestResult::Done) }),
        _ => Box::pin(std::future::pending()),
    }));
    let mut ws = r.join("a1b2c3").await;
    request(&mut ws, 1, RequestKind::Unknown).await;
    request(&mut ws, 2, RequestKind::Cookbook { etag: None }).await;
    assert_eq!(binary(&mut ws).await, response(2, RequestResult::Done));
    // The first gets no response, at its deadline either.
    assert!(is_heartbeat(&binary(&mut ws).await));
}

#[tokio::test(start_paused = true)]
async fn a_timer_request_s_state_goes_before_its_response() {
    let r = rig(state(1));
    let mut ws = r.join("a1b2c3").await;
    assert_eq!(binary(&mut ws).await, sent(1));
    let start = RequestKind::StartTimer {
        key: 1,
        step: 3,
        seconds: 600,
        recipe: ShortName::cut("Slow-braised short ribs with red"),
    };
    request(&mut ws, 1, start).await;
    let with_timer = binary(&mut ws).await;
    let Ok(Read::Message(ToDevice::State(state))) = decode::<ToDevice>(&with_timer) else {
        panic!("not a state");
    };
    // The step, then as much of the recipe's name as a timer's name holds.
    let timer = Timer {
        id: 1,
        name: "Step 3 \u{b7} Slow-braised short\u{2026}",
        state: TimerState::Running {
            ends: UtcSeconds(600),
        },
    };
    assert_eq!(state.timers.unwrap().iter().collect::<Vec<_>>(), [timer]);
    assert_eq!(binary(&mut ws).await, response(1, RequestResult::Done));
}

#[test]
fn the_token_is_compared_in_full() {
    let expected = Secret::new(TOKEN);
    assert!(token_matches(&expected, &Secret::new(TOKEN)));
    let mut last = TOKEN.to_owned();
    last.pop();
    last.push('!');
    assert!(!token_matches(&expected, &Secret::new(last)));
    assert!(!token_matches(
        &expected,
        &Secret::new(&TOKEN[..TOKEN.len() - 1])
    ));
    assert!(!token_matches(&expected, &Secret::new(format!("{TOKEN}0"))));
    assert!(!token_matches(&expected, &Secret::new("")));
    assert!(!token_matches(&Secret::new(""), &expected));
    // An unset option matches nothing, not even an empty token.
    assert!(!token_matches(&Secret::new(""), &Secret::new("")));
}

fn with_auth(raw: &[u8]) -> Upgrade {
    Upgrade {
        raw_auth: Some(raw.to_vec()),
        ..Upgrade::default()
    }
}

#[tokio::test(start_paused = true)]
async fn the_scheme_is_case_insensitive() {
    let r = rig(state(1));
    let up = with_auth(format!("bearer {TOKEN}").as_bytes());
    assert!(r.connect("a1b2c3", up).await.0.is_ok());
}

#[tokio::test(start_paused = true)]
async fn malformed_authorization_is_401() {
    let r = rig(state(1));
    let cases: [(&str, Vec<u8>); 5] = [
        ("two spaces", format!("Bearer  {TOKEN}").into_bytes()),
        ("no scheme", TOKEN.as_bytes().to_vec()),
        ("Basic", format!("Basic {TOKEN}").into_bytes()),
        ("empty token", b"Bearer ".to_vec()),
        ("non-UTF-8", b"Bearer \xff\xfe".to_vec()),
    ];
    for (name, raw) in cases {
        let status = refusal(r.connect("a1b2c3", with_auth(&raw)).await.0);
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{name}");
    }
}

/// Sixteen stalled upgrades fill the slots: a seventeenth is closed without an HTTP answer, and
/// a device connects once a slot frees.
#[tokio::test]
async fn serve_caps_connections_and_frees_slots() {
    use tokio::io::AsyncReadExt;
    use tokio::net::TcpStream;
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (_states, rx) = watch::channel(state(1));
    let timing = Timing {
        heartbeat_every: Duration::from_millis(50),
        quiet_limit: Duration::from_secs(5),
        upgrade_within: Duration::from_millis(600),
    };
    let allow = |_: &Hello, token: &Secret| token_matches(&Secret::new(TOKEN), token);
    let server = Server::new(allow, rx, || context(NOW), timing);
    let serving = tokio::spawn(addon::server::serve(listener, server));

    // Silent connections: the server waits on each for an upgrade that never comes.
    let mut silent = Vec::new();
    for _ in 0..16 {
        silent.push(TcpStream::connect(addr).await.unwrap());
    }
    tokio::time::sleep(Duration::from_millis(100)).await;

    // The seventeenth is closed with nothing said.
    let mut extra = TcpStream::connect(addr).await.unwrap();
    let mut buf = [0u8; 64];
    let read = tokio::time::timeout(Duration::from_millis(400), extra.read(&mut buf)).await;
    assert!(
        matches!(read, Ok(Ok(0)) | Ok(Err(_))),
        "expected a close, got {read:?}"
    );

    // One client gives up: the server sees the close and frees that slot for a device.
    silent.pop();
    tokio::time::sleep(Duration::from_millis(100)).await;
    let mut request = format!("ws://{addr}/live").into_client_request().unwrap();
    let hello = Hello {
        protocol: CURRENT,
        device: "a1b2c3".into(),
        firmware: "0.0.0".into(),
    };
    for (name, value) in hello.headers() {
        request.headers_mut().insert(name, value.parse().unwrap());
    }
    request
        .headers_mut()
        .insert("Authorization", format!("Bearer {TOKEN}").parse().unwrap());
    let (mut ws, _) = tokio_tungstenite::connect_async(request).await.unwrap();
    assert_eq!(binary(&mut ws).await, sent(1));
    serving.abort();
}
