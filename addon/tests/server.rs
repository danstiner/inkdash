use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::Arc;
use std::time::Duration;

use addon::server::{Server, Timing, token_matches};
use protocol::{CURRENT, Hello, Secret, Version};
use tokio::io::{DuplexStream, duplex};
use tokio::task::JoinHandle;
use tokio::time::sleep;
use tokio_tungstenite::tungstenite::Error;
use tokio_tungstenite::tungstenite::http::{Request, StatusCode};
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
}

impl Default for Upgrade {
    fn default() -> Self {
        Upgrade {
            path: "/live",
            token: Some(TOKEN),
            hello: true,
            major: CURRENT.major,
        }
    }
}

type Allow = fn(&Hello, &Secret) -> bool;

struct Rig {
    server: Arc<Server<Allow>>,
}

fn rig() -> Rig {
    fn allow(_: &Hello, token: &Secret) -> bool {
        token_matches(&Secret::new(TOKEN), token)
    }
    let server = Server::new(allow as Allow, TIMING);
    Rig {
        server: Arc::new(server),
    }
}

impl Rig {
    async fn connect(
        &self,
        from: IpAddr,
        device: &str,
        up: Upgrade,
    ) -> (Result<Client, Error>, JoinHandle<()>) {
        let (near, far) = duplex(64 * 1024);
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
}

fn refusal(result: Result<Client, Error>) -> StatusCode {
    match result {
        Err(Error::Http(response)) => response.status(),
        Err(e) => panic!("not an HTTP answer: {e}"),
        Ok(_) => panic!("upgraded"),
    }
}

#[tokio::test(start_paused = true)]
async fn unknown_path_is_404() {
    let r = rig();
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
    let r = rig();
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
    let r = rig();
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
    let r = rig();
    fail(&r, peer(1), 4).await;
    sleep(secs(61)).await;
    fail(&r, peer(1), 4).await;
    assert!(!locked(&r, peer(1)).await);
    fail(&r, peer(1), 1).await;
    assert!(locked(&r, peer(1)).await);
}

#[tokio::test(start_paused = true)]
async fn an_ipv6_net_shares_one_lockout() {
    let r = rig();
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
    let r = rig();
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
    let r = rig();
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
    let r = rig();
    let up = Upgrade {
        hello: false,
        ..Upgrade::default()
    };
    assert_eq!(
        refusal(r.connect(peer(1), "a1b2c3", up).await.0),
        StatusCode::BAD_REQUEST
    );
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
