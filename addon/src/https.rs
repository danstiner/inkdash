//! Requests to public HTTPS services. Nothing else in the add-on knows about TLS.
//!
//! A call blocks: run it on a blocking thread. Headers and bodies are never logged, and a
//! failure names no more than the address.

use std::fmt;
use std::ops::Range;
use std::time::Duration;

use protocol::Secret;
use ureq::Agent;

/// Public services ask a script to name itself.
const USER_AGENT: &str = concat!("inkdash-addon/", env!("CARGO_PKG_VERSION"));
const REDIRECTS_MAX: u32 = 3;

pub struct Request<'a> {
    pub url: &'a str,
    /// Sent as `Authorization: Bearer <token>`.
    pub bearer: Option<&'a Secret>,
    /// A JSON body makes the request a POST; without one it is a GET.
    pub json: Option<&'a str>,
    /// The bytes of the file a GET asks for; without it, the whole.
    pub range: Option<Range<u64>>,
    /// The most bytes of the answer's body that are taken.
    pub limit: u64,
    /// For the whole exchange.
    pub timeout: Duration,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Failure {
    /// The service answered with this status.
    Refused(u16),
    TooLarge,
    TimedOut,
    /// No answer: the name, the connection or TLS.
    Unreachable(String),
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Failure::Refused(status) => write!(f, "refused with status {status}"),
            Failure::TooLarge => f.write_str("the answer is too large"),
            Failure::TimedOut => f.write_str("timed out"),
            Failure::Unreachable(why) => write!(f, "unreachable: {why}"),
        }
    }
}

/// The body of the answer to `request`, which must be to an `https://` address.
pub fn fetch(request: &Request<'_>) -> Result<Vec<u8>, Failure> {
    send(request, true)
}

fn send(request: &Request<'_>, https_only: bool) -> Result<Vec<u8>, Failure> {
    let agent: Agent = Agent::config_builder()
        .https_only(https_only)
        .timeout_global(Some(request.timeout))
        .max_redirects(REDIRECTS_MAX)
        .user_agent(USER_AGENT)
        .http_status_as_error(false)
        .build()
        .into();
    let bearer = request
        .bearer
        .map(|token| format!("Bearer {}", token.expose()));
    let answer = match request.json {
        None => {
            let mut get = agent.get(request.url);
            if let Some(bearer) = &bearer {
                get = get.header("authorization", bearer);
            }
            if let Some(range) = &request.range {
                get = get.header("range", format!("bytes={}-{}", range.start, range.end - 1));
            }
            get.call()
        }
        Some(json) => {
            let mut post = agent
                .post(request.url)
                .header("content-type", "application/json");
            if let Some(bearer) = &bearer {
                post = post.header("authorization", bearer);
            }
            post.send(json)
        }
    };
    let mut answer = answer.map_err(failure)?;
    let status = answer.status();
    if !status.is_success() {
        return Err(Failure::Refused(status.as_u16()));
    }
    answer
        .body_mut()
        .with_config()
        .limit(request.limit)
        .read_to_vec()
        .map_err(failure)
}

fn failure(error: ureq::Error) -> Failure {
    match error {
        ureq::Error::Timeout(_) => Failure::TimedOut,
        ureq::Error::BodyExceedsLimit(_) => Failure::TooLarge,
        // A read that times out mid-body arrives as an I/O error.
        ureq::Error::Io(e) if e.kind() == std::io::ErrorKind::TimedOut => Failure::TimedOut,
        other => Failure::Unreachable(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc;

    use super::*;

    // An invented value, not a real token.
    const TOKEN: &str = "an-invented-token-0123456789";

    /// Answers one request with `answer` and gives what was asked.
    fn serve(answer: &'static [u8]) -> (String, mpsc::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let (asked, was_asked) = mpsc::channel();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut head = Vec::new();
            let mut byte = [0];
            while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap() == 1 {
                head.push(byte[0]);
            }
            asked.send(String::from_utf8(head).unwrap()).unwrap();
            stream.write_all(answer).unwrap();
            // Held open, so a short answer is a wait and not an end.
            let _ = stream.read(&mut byte);
        });
        (url, was_asked)
    }

    fn get(url: &str, limit: u64) -> Result<Vec<u8>, Failure> {
        let token = Secret::new(TOKEN);
        let request = Request {
            url,
            bearer: Some(&token),
            json: None,
            range: Some(10..15),
            limit,
            timeout: Duration::from_millis(500),
        };
        send(&request, false)
    }

    #[test]
    fn a_body_is_taken_up_to_its_limit_with_the_token_sent() {
        const ANSWER: &[u8] = b"HTTP/1.1 200 OK\r\ncontent-length: 5\r\n\r\nhello";
        let (url, asked) = serve(ANSWER);
        assert_eq!(get(&url, 5).as_deref(), Ok(b"hello".as_slice()));
        let head = asked.recv().unwrap().to_lowercase();
        assert!(head.contains(&format!("authorization: bearer {TOKEN}")));
        assert!(head.contains("user-agent: inkdash-addon/"), "{head}");
        assert!(head.contains("range: bytes=10-14\r\n"), "{head}");

        let (url, _asked) = serve(ANSWER);
        assert_eq!(get(&url, 4), Err(Failure::TooLarge));
    }

    #[test]
    fn a_status_a_silence_and_a_plain_address_are_failures_without_the_token() {
        let (url, _asked) = serve(b"HTTP/1.1 401 Unauthorized\r\ncontent-length: 0\r\n\r\n");
        assert_eq!(get(&url, 5), Err(Failure::Refused(401)));

        let (url, _asked) = serve(b"");
        assert_eq!(get(&url, 5), Err(Failure::TimedOut));

        // `fetch` takes `https://` alone, and its failure does not repeat the token.
        let token = Secret::new(TOKEN);
        let refused = fetch(&Request {
            url: "http://127.0.0.1:9/",
            bearer: Some(&token),
            json: None,
            range: None,
            limit: 5,
            timeout: Duration::from_millis(500),
        })
        .unwrap_err();
        assert!(matches!(refused, Failure::Unreachable(_)), "{refused}");
        assert!(!refused.to_string().contains(TOKEN));
    }
}
