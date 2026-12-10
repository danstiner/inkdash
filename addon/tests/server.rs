use std::sync::Arc;
use std::time::Duration;

use addon::server::{Server, Timing, token_matches};
use protocol::{CURRENT, Hello, Secret, Version};
use tokio::io::{DuplexStream, duplex};
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::Error;
use tokio_tungstenite::tungstenite::http::{Request, StatusCode};
use tokio_tungstenite::{WebSocketStream, client_async};

const TOKEN: &str = "invented-token-0123456789abcdef0123456789";
const TIMING: Timing = Timing {
    heartbeat_every: Duration::from_secs(60),
    quiet_limit: Duration::from_secs(180),
    upgrade_within: Duration::from_secs(10),
};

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
            raw_auth: None,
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
    async fn connect(&self, device: &str, up: Upgrade) -> (Result<Client, Error>, JoinHandle<()>) {
        let (near, far) = duplex(64 * 1024);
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
        refusal(r.connect("a1b2c3", up).await.0),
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
        refusal(r.connect("a1b2c3", none).await.0),
        StatusCode::UNAUTHORIZED
    );
    let wrong = Upgrade {
        token: Some("another-invented-token"),
        ..Upgrade::default()
    };
    assert_eq!(
        refusal(r.connect("a1b2c3", wrong).await.0),
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test(start_paused = true)]
async fn wrong_tokens_never_keep_the_right_one_out() {
    let r = rig();
    for _ in 0..20 {
        let (result, task) = r.connect("a1b2c3", wrong()).await;
        assert_eq!(refusal(result), StatusCode::UNAUTHORIZED);
        task.await.unwrap();
    }
    assert!(r.connect("a1b2c3", Upgrade::default()).await.0.is_ok());
}

#[tokio::test(start_paused = true)]
async fn a_slow_upgrade_is_dropped() {
    let r = rig();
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
    let r = rig();
    let up = Upgrade {
        hello: false,
        ..Upgrade::default()
    };
    assert_eq!(
        refusal(r.connect("a1b2c3", up).await.0),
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

fn with_auth(raw: &[u8]) -> Upgrade {
    Upgrade {
        raw_auth: Some(raw.to_vec()),
        ..Upgrade::default()
    }
}

#[tokio::test(start_paused = true)]
async fn the_scheme_is_case_insensitive() {
    let r = rig();
    let up = with_auth(format!("bearer {TOKEN}").as_bytes());
    assert!(r.connect("a1b2c3", up).await.0.is_ok());
}

#[tokio::test(start_paused = true)]
async fn malformed_authorization_is_401() {
    let r = rig();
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
