use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::Arc;
use std::time::Duration;

use addon::server::{Encoded, Server, Timing, token_matches};
use futures_util::{SinkExt, StreamExt};
use protocol::{
    CURRENT, Context, DashState, Hello, LayoutId, Read, Secret, Slots, TimeZone, ToDevice,
    UtcMillis, Version, decode, encode,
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

fn peer(n: u8) -> IpAddr {
    IpAddr::V4(Ipv4Addr::new(192, 0, 2, n))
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

/// An encoded state that differs from the others by `n`.
fn state(n: i64) -> Encoded {
    let state = DashState {
        context: context(n),
        layout: LayoutId::HOME,
        slots: Slots::from(Vec::new()),
    };
    Some(encode(&ToDevice::State(state)).into())
}

/// Addresses of one /64 for the same `net`, and of another for another.
fn peer6(net: u16, host: u16) -> IpAddr {
    IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 0, net, 0, 0, 0, host))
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
}

impl Default for Upgrade {
    fn default() -> Self {
        Upgrade {
            path: "/live",
            token: Some(TOKEN),
            hello: true,
            major: CURRENT.major,
            buffer: 64 * 1024,
        }
    }
}

type Allow = fn(&Hello, &Secret) -> bool;

struct Rig {
    server: Arc<Server<Allow, fn() -> Context>>,
    states: watch::Sender<Encoded>,
}

fn rig(first: Encoded) -> Rig {
    fn allow(_: &Hello, token: &Secret) -> bool {
        token_matches(&Secret::new(TOKEN), token)
    }
    fn now() -> Context {
        context(7)
    }
    let (states, rx) = watch::channel(first);
    let server = Server::new(
        allow as fn(&Hello, &Secret) -> bool,
        rx,
        now as fn() -> Context,
        TIMING,
    );
    Rig {
        server: Arc::new(server),
        states,
    }
}

impl Rig {
    async fn connect(
        &self,
        from: IpAddr,
        device: &str,
        up: Upgrade,
    ) -> (Result<Client, Error>, JoinHandle<()>) {
        let (near, far) = duplex(up.buffer);
        let server = self.server.clone();
        let task = tokio::spawn(async move { server.handle(far, from).await });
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
        if let Some(token) = up.token {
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

    async fn join(&self, from: u8, device: &str) -> Client {
        self.connect(peer(from), device, Upgrade::default())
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
        refusal(r.connect(peer(1), "a1b2c3", up).await.0),
        StatusCode::NOT_FOUND
    );
}

#[tokio::test(start_paused = true)]
async fn no_token_no_socket() {
    let r = rig(state(1));
    let none = Upgrade {
        token: None,
        ..Upgrade::default()
    };
    assert_eq!(
        refusal(r.connect(peer(1), "a1b2c3", none).await.0),
        StatusCode::UNAUTHORIZED
    );
    let wrong = Upgrade {
        token: Some("another-invented-token"),
        ..Upgrade::default()
    };
    assert_eq!(
        refusal(r.connect(peer(1), "a1b2c3", wrong).await.0),
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test(start_paused = true)]
async fn a_wrong_token_five_times_is_locked_out() {
    let r = rig(None);
    for _ in 0..5 {
        assert_eq!(
            refusal(r.connect(peer(1), "a1b2c3", wrong()).await.0),
            StatusCode::UNAUTHORIZED
        );
    }
    // Locked: even the right token gets no socket, and no answer.
    let (locked, task) = r.connect(peer(1), "a1b2c3", Upgrade::default()).await;
    assert!(locked.is_err());
    task.await.unwrap();
    assert!(
        r.connect(peer(2), "a1b2c3", Upgrade::default())
            .await
            .0
            .is_ok()
    );
    sleep(secs(61)).await;
    assert!(
        r.connect(peer(1), "a1b2c3", Upgrade::default())
            .await
            .0
            .is_ok()
    );
}

async fn fail(r: &Rig, from: IpAddr, n: usize) {
    for _ in 0..n {
        let (result, task) = r.connect(from, "a1b2c3", wrong()).await;
        assert_eq!(refusal(result), StatusCode::UNAUTHORIZED);
        task.await.unwrap();
    }
}

async fn locked(r: &Rig, from: IpAddr) -> bool {
    r.connect(from, "a1b2c3", Upgrade::default())
        .await
        .0
        .is_err()
}

#[tokio::test(start_paused = true)]
async fn failures_older_than_a_minute_are_forgotten() {
    let r = rig(None);
    fail(&r, peer(1), 4).await;
    sleep(secs(61)).await;
    fail(&r, peer(1), 4).await;
    assert!(!locked(&r, peer(1)).await);
    fail(&r, peer(1), 1).await;
    assert!(locked(&r, peer(1)).await);
}

#[tokio::test(start_paused = true)]
async fn an_ipv6_net_shares_one_lockout() {
    let r = rig(None);
    for host in 1..=5 {
        fail(&r, peer6(1, host), 1).await;
    }
    assert!(locked(&r, peer6(1, 99)).await);
    assert!(!locked(&r, peer6(2, 1)).await);
}

#[tokio::test(start_paused = true)]
async fn an_ipv4_mapped_address_shares_the_ipv4_lockout() {
    let r = rig();
    fail(&r, peer(7), 5).await;
    let mapped = match peer(7) {
        IpAddr::V4(v4) => IpAddr::V6(v4.to_ipv6_mapped()),
        IpAddr::V6(_) => unreachable!(),
    };
    assert!(locked(&r, mapped).await);
}

#[tokio::test(start_paused = true)]
async fn the_oldest_is_evicted_at_the_cap_and_new_addresses_are_still_tracked() {
    let r = rig(None);
    fail(&r, peer6(0, 1), 5).await;
    assert!(locked(&r, peer6(0, 1)).await);
    // A flood of other nets, all within the minute, fills the table and pushes the oldest out.
    for net in 1..=256 {
        sleep(Duration::from_millis(10)).await;
        fail(&r, peer6(net, 1), 1).await;
    }
    assert!(!locked(&r, peer6(0, 1)).await);
    // The newest address was tracked, not refused: four more failures lock it.
    fail(&r, peer6(256, 1), 4).await;
    assert!(locked(&r, peer6(256, 1)).await);
}

#[tokio::test(start_paused = true)]
async fn a_slow_upgrade_is_dropped() {
    let r = rig(None);
    let (near, far) = duplex(1024);
    let server = r.server.clone();
    let task = tokio::spawn(async move { server.handle(far, peer(1)).await });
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
        refusal(r.connect(peer(1), "a1b2c3", up).await.0),
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test(start_paused = true)]
async fn an_upgrade_gets_the_state() {
    let r = rig(state(1));
    let mut ws = r.join(1, "a1b2c3").await;
    assert_eq!(binary(&mut ws).await, &*state(1).unwrap());
}

#[tokio::test(start_paused = true)]
async fn the_same_state_is_not_sent_twice() {
    let r = rig(state(1));
    let mut ws = r.join(1, "a1b2c3").await;
    assert_eq!(binary(&mut ws).await, &*state(1).unwrap());
    r.states.send(state(1)).unwrap();
    r.states.send(state(2)).unwrap();
    r.states.send(state(2)).unwrap();
    assert_eq!(binary(&mut ws).await, &*state(2).unwrap());
    r.states.send(state(2)).unwrap();
    // Only heartbeats follow.
    assert!(is_heartbeat(&binary(&mut ws).await));
}

#[tokio::test(start_paused = true)]
async fn a_new_state_is_sent_once_to_each_device() {
    let r = rig(state(1));
    let mut a = r.join(1, "a1b2c3").await;
    let mut b = r.join(2, "d4e5f6").await;
    assert_eq!(binary(&mut a).await, &*state(1).unwrap());
    r.states.send(state(2)).unwrap();
    assert_eq!(binary(&mut a).await, &*state(2).unwrap());
    assert_eq!(binary(&mut b).await, &*state(1).unwrap());
    assert_eq!(binary(&mut b).await, &*state(2).unwrap());
    assert!(is_heartbeat(&binary(&mut a).await));
    assert!(is_heartbeat(&binary(&mut b).await));
}

#[tokio::test(start_paused = true)]
async fn a_heartbeat_and_a_ping_every_period() {
    let r = rig(None);
    let mut ws = r.join(1, "a1b2c3").await;
    let start = Instant::now();
    // Two periods: a third would fall on `quiet_limit` (180 s) and tie with the drop.
    for n in 1..=2 {
        let bytes = binary_then_ping(&mut ws).await;
        let Ok(Read::Message(message)) = decode::<ToDevice>(&bytes) else {
            panic!("not a message");
        };
        assert_eq!(message, ToDevice::Heartbeat(context(7)));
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
    let (ws, task) = r.connect(peer(1), "a1b2c3", Upgrade::default()).await;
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
    let (ws, task) = r.connect(peer(1), "a1b2c3", up).await;
    // Never read: the pipe fills and a send blocks.
    let _ws = ws.unwrap();
    let start = Instant::now();
    task.await.unwrap();
    assert_eq!(start.elapsed(), TIMING.quiet_limit);
}

#[tokio::test(start_paused = true)]
async fn a_device_that_only_pings_stays() {
    let r = rig(None);
    let (ws, task) = r.connect(peer(1), "a1b2c3", Upgrade::default()).await;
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
    let (ws, task) = r.connect(peer(1), "a1b2c3", up).await;
    let mut ws = ws.unwrap();
    // One heartbeat in our own version, never the state.
    assert!(is_heartbeat(&binary(&mut ws).await));
    while let Some(Ok(frame)) = ws.next().await {
        assert!(matches!(frame, Message::Close(_)), "{frame:?}");
    }
    task.await.unwrap();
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

/// The accept loop on a real socket, in real time.
#[tokio::test]
async fn serve_gets_a_device_its_state() {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}/live", listener.local_addr().unwrap());
    let (_states, rx) = watch::channel(state(1));
    let timing = Timing {
        heartbeat_every: Duration::from_millis(50),
        quiet_limit: Duration::from_secs(5),
        upgrade_within: Duration::from_secs(5),
    };
    let allow = |_: &Hello, token: &Secret| token_matches(&Secret::new(TOKEN), token);
    let serving = tokio::spawn(addon::server::serve(
        listener,
        allow,
        rx,
        || context(7),
        timing,
    ));

    let mut request = url.into_client_request().unwrap();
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
    assert_eq!(binary(&mut ws).await, &*state(1).unwrap());
    serving.abort();
}
