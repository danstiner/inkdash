//! Which cooking page is open.

use std::time::Instant;

use protocol::cooking::RecipeId;
use protocol::{RequestKind, RequestResult};
use ui::cooking::{Page, View};
use ui::requests::{Ended, Requests};

const ID: RecipeId = RecipeId([1; 16]);
const RECIPE: Page = Page::Recipe(ID);

fn ended(kind: RequestKind, result: Option<RequestResult>) -> Ended {
    Ended { kind, result }
}

#[test]
fn a_cached_page_opens_at_once_and_requests_a_fresh_copy_quietly() {
    let (mut view, mut requests) = (View::default(), Requests::default());
    view.tap(RECIPE, Some(7), &mut requests, Instant::now());
    assert_eq!((view.shown, view.waiting), (Some(RECIPE), None));
    let etag = Some(7);
    let sent = requests.take_unsent(Instant::now()).unwrap().kind;
    assert_eq!(sent, RequestKind::Recipe { id: ID, etag });
    // The fresh copy is for the next open, and its request failing changes nothing.
    assert!(!view.arrived(RECIPE));
    assert!(!view.ended(ended(sent, None)));
    assert_eq!((view.shown, view.failed), (Some(RECIPE), None));
}

#[test]
fn a_page_without_a_copy_waits_and_opens_when_it_arrives() {
    let (mut view, mut requests) = (View::default(), Requests::default());
    let now = Instant::now();
    view.tap(RECIPE, None, &mut requests, now);
    assert_eq!((view.shown, view.waiting), (None, Some(RECIPE)));
    // One page waits at a time, even when the second is cached.
    view.tap(Page::Cookbook, Some(1), &mut requests, now);
    assert_eq!((view.shown, view.waiting), (None, Some(RECIPE)));
    // Another page's copy and response change nothing.
    assert!(!view.arrived(Page::Cookbook));
    assert!(!view.ended(ended(RequestKind::Cookbook { etag: None }, None)));
    assert_eq!(view.waiting, Some(RECIPE));

    assert!(view.arrived(RECIPE));
    assert_eq!((view.shown, view.waiting), (Some(RECIPE), None));
    // The response after the copy changes nothing.
    let read = RequestKind::Recipe { id: ID, etag: None };
    assert!(!view.ended(ended(read, Some(RequestResult::Done))));
}

#[test]
fn a_page_that_failed_or_was_closed_does_not_open_when_its_copy_comes_late() {
    let (mut view, mut requests) = (View::default(), Requests::default());
    let now = Instant::now();
    let read = RequestKind::Recipe { id: ID, etag: None };
    view.tap(RECIPE, None, &mut requests, now);
    assert!(view.ended(ended(read, Some(RequestResult::Home))));
    assert!(!view.arrived(RECIPE));
    // The failure row names the page until the next tap.
    assert_eq!(view.failed, Some(RECIPE));

    view.tap(RECIPE, None, &mut requests, now);
    assert_eq!(view.failed, None);
    view.close();
    assert!(!view.arrived(RECIPE));
    assert_eq!((view.shown, view.waiting), (None, None));
}
