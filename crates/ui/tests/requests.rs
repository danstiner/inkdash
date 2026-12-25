//! The requests that wait for the add-on's answer.

use std::time::{Duration, Instant};

use protocol::cooking::RecipeId;
use protocol::{RequestKind, RequestResult, Response};
use ui::requests::{Ended, Requests};

const PAUSE: RequestKind = RequestKind::Pause { id: 1 };

#[test]
fn a_request_is_sent_once_and_ends_at_its_answer() {
    let now = Instant::now();
    let mut requests = Requests::default();
    assert!(requests.ask(PAUSE, now));
    // A second tap before the answer sends nothing more.
    assert!(requests.ask(PAUSE, now));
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
    assert_eq!(requests.answered(response), Some(ended));
    assert_eq!(requests.answered(response), None);
    assert_eq!(requests.expires_at(), None);
    // The next one has a number of its own.
    assert!(requests.ask(PAUSE, now));
    assert_ne!(requests.take_unsent().unwrap().seq, sent.seq);
}

#[test]
fn a_request_with_no_answer_ends_when_its_time_is_up() {
    let now = Instant::now();
    let after = |s| now + Duration::from_secs(s);
    let recipe = RequestKind::Recipe {
        id: RecipeId([7; 16]),
        held: None,
    };
    let mut requests = Requests::default();
    assert!(requests.ask(PAUSE, now));
    assert!(requests.ask(recipe, now));
    requests.take_unsent().unwrap();
    let read = requests.take_unsent().unwrap();

    // The tap's time is up first, and the loop wakes for each.
    assert_eq!(requests.expires_at(), Some(after(30)));
    assert_eq!(requests.tick(after(29)), None);
    let ended = requests.tick(after(30)).unwrap();
    assert_eq!((ended.kind, ended.result), (PAUSE, None));
    assert_eq!(requests.tick(after(39)), None);
    let ended = requests.tick(after(40)).unwrap();
    assert_eq!((ended.kind, ended.result), (recipe, None));
    // An answer after that is for nothing.
    let late = Response {
        seq: read.seq,
        result: RequestResult::Done,
    };
    assert_eq!(requests.answered(late), None);
}
