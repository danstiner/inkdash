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
    let sent = requests.take_unsent(now).unwrap();
    assert_eq!(sent.kind, PAUSE);
    assert_eq!(requests.take_unsent(now), None);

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
    assert_ne!(requests.take_unsent(now).unwrap().seq, sent.seq);
}

#[test]
fn one_request_is_in_flight_and_the_rest_go_oldest_first() {
    const RESUME: RequestKind = RequestKind::Resume { id: 1 };
    let cookbook = RequestKind::Cookbook { etag: None };
    let now = Instant::now();
    let done = |seq| Response {
        seq,
        result: RequestResult::Done,
    };
    let mut requests = Requests::default();
    assert!(requests.request(cookbook, now));
    let sent = requests.take_unsent(now).unwrap();
    // The pause waits for the cookbook's response, which frees the first slot for the resume.
    assert!(requests.request(PAUSE, now));
    assert_eq!(requests.take_unsent(now), None);
    requests.response(done(sent.seq)).unwrap();
    assert!(requests.request(RESUME, now));
    let pause = requests.take_unsent(now).unwrap();
    assert_eq!(pause.kind, PAUSE);
    // The link was down until the resume's time had passed: it is never sent.
    requests.response(done(pause.seq)).unwrap();
    assert_eq!(requests.take_unsent(now + Duration::from_secs(30)), None);
}

#[test]
fn a_request_with_no_response_times_out() {
    let now = Instant::now();
    let after = |s| now + Duration::from_secs(s);
    let recipe = RequestKind::Recipe {
        id: RecipeId([7; 16]),
        etag: None,
    };
    let mut requests = Requests::default();
    assert!(requests.request(PAUSE, now));
    assert!(requests.request(recipe, now));
    requests.take_unsent(now).unwrap();
    // The recipe waits behind the tap.
    assert_eq!(requests.take_unsent(now), None);

    // The tap times out first, and the loop wakes for each.
    assert_eq!(requests.expires_at(), Some(after(30)));
    assert_eq!(requests.tick(after(29)), None);
    let ended = requests.tick(after(30)).unwrap();
    assert_eq!((ended.kind, ended.result), (PAUSE, None));
    // The recipe goes out then, and its time still counts from when it was made.
    let read = requests.take_unsent(after(30)).unwrap();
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
