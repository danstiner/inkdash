use std::net::{IpAddr, Ipv4Addr};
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
};

fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

fn peer(n: u8) -> IpAddr {
    IpAddr::V4(Ipv4Addr::new(192, 0, 2, n))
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
    /// The upgrade's result, and the task serving the connection.
    async fn connect(
        &self,
        from: u8,
        device: &str,
        up: Upgrade,
    ) -> (Result<Client, Error>, JoinHandle<()>) {
        let (near, far) = duplex(64 * 1024);
        let server = self.server.clone();
        let task = tokio::spawn(async move { server.handle(far, peer(from)).await });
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
        refusal(r.connect(1, "a1b2c3", up).await.0),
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
        refusal(r.connect(1, "a1b2c3", none).await.0),
        StatusCode::UNAUTHORIZED
    );
    let wrong = Upgrade {
        token: Some("another-invented-token"),
        ..Upgrade::default()
    };
    assert_eq!(
        refusal(r.connect(1, "a1b2c3", wrong).await.0),
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test(start_paused = true)]
async fn a_wrong_token_five_times_is_locked_out() {
    let r = rig();
    let wrong = || Upgrade {
        token: Some("another-invented-token"),
        ..Upgrade::default()
    };
    for _ in 0..5 {
        assert_eq!(
            refusal(r.connect(1, "a1b2c3", wrong()).await.0),
            StatusCode::UNAUTHORIZED
        );
    }
    // Locked: even the right token gets no socket, and no answer.
    let (locked, task) = r.connect(1, "a1b2c3", Upgrade::default()).await;
    assert!(locked.is_err());
    task.await.unwrap();
    // Another address is not locked.
    assert!(r.connect(2, "a1b2c3", Upgrade::default()).await.0.is_ok());
    sleep(secs(61)).await;
    assert!(r.connect(1, "a1b2c3", Upgrade::default()).await.0.is_ok());
}

#[tokio::test(start_paused = true)]
async fn no_hello_headers_no_socket() {
    let r = rig();
    let up = Upgrade {
        hello: false,
        ..Upgrade::default()
    };
    assert_eq!(
        refusal(r.connect(1, "a1b2c3", up).await.0),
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
}
