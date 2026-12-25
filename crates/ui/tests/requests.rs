//! The requests that are pending the add-on's response.

use std::time::{Duration, Instant};

use protocol::cooking::RecipeId;
use protocol::{RequestKind, RequestResult, Response};
use ui::requests::{Ended, Requests};

const PAUSE: RequestKind = RequestKind::Pause { id: 1 };

#[test]
fn a_request_is_sent_once_and_ends_at_its_response() {
    let now = Instant::now();
    let mut requests = Requests::default();
    assert!(requests.request(PAUSE, now));
    // A second tap before the response sends nothing more.
    assert!(requests.request(PAUSE, now));
    let sent = requests.take_unsent().unwrap();
    assert_eq!(sent.kind, PAUSE);
    assert_eq!(requests.take_unsent(), None);

    let response = Response {
        seq: sent.seq,
        result: RequestResult::Home,
    };
    let ended = Ended {
        kind: PAUSE,
        result: Some(RequestResult::Home),
    };
    assert_eq!(requests.response(response), Some(ended));
    assert_eq!(requests.response(response), None);
    assert_eq!(requests.expires_at(), None);
    // The next one has a number of its own.
    assert!(requests.request(PAUSE, now));
    assert_ne!(requests.take_unsent().unwrap().seq, sent.seq);
}

#[test]
fn a_request_with_no_response_times_out() {
    let now = Instant::now();
    let after = |s| now + Duration::from_secs(s);
    let recipe = RequestKind::Recipe {
        id: RecipeId([7; 16]),
        cached_etag: None,
    };
    let mut requests = Requests::default();
    assert!(requests.request(PAUSE, now));
    assert!(requests.request(recipe, now));
    requests.take_unsent().unwrap();
    let read = requests.take_unsent().unwrap();

    // The tap times out first, and the loop wakes for each.
    assert_eq!(requests.expires_at(), Some(after(30)));
    assert_eq!(requests.tick(after(29)), None);
    let ended = requests.tick(after(30)).unwrap();
    assert_eq!((ended.kind, ended.result), (PAUSE, None));
    assert_eq!(requests.tick(after(39)), None);
    let ended = requests.tick(after(40)).unwrap();
    assert_eq!((ended.kind, ended.result), (recipe, None));
    // A response after that is for nothing.
    let late = Response {
        seq: read.seq,
        result: RequestResult::Done,
    };
    assert_eq!(requests.response(late), None);
}
