//! Which cooking page shows.

use std::time::Instant;

use protocol::cooking::RecipeId;
use protocol::{RequestKind, RequestResult};
use ui::cooking::{Page, Tap, View};
use ui::requests::{Ended, Requests};

const ID: RecipeId = RecipeId([1; 16]);
const RECIPE: Page = Page::Recipe(ID);

fn ended(kind: RequestKind, result: Option<RequestResult>) -> Ended {
    Ended { kind, result }
}

#[test]
fn a_held_page_opens_at_once_and_asks_quietly_for_a_fresh_copy() {
    let (mut view, mut requests) = (View::default(), Requests::default());
    let tap = view.tap(RECIPE, Some(7), &mut requests, Instant::now());
    assert_eq!(
        (tap, view.shown, view.waiting),
        (Tap::Opened, Some(RECIPE), None)
    );
    let held = Some(7);
    let sent = requests.take_unsent().unwrap().kind;
    assert_eq!(sent, RequestKind::Recipe { id: ID, held });
    // The fresh copy is for the next open, and a failed quiet request shows nothing.
    assert!(!view.arrived(RECIPE));
    assert!(!view.ended(ended(sent, None)));
    assert_eq!((view.shown, view.failed), (Some(RECIPE), None));
}

#[test]
fn a_page_without_a_copy_waits_and_opens_when_it_arrives() {
    let (mut view, mut requests) = (View::default(), Requests::default());
    let now = Instant::now();
    assert_eq!(view.tap(RECIPE, None, &mut requests, now), Tap::Waiting);
    assert_eq!((view.shown, view.waiting), (None, Some(RECIPE)));
    // One switch waits at a time, even for a page that is held.
    assert_eq!(
        view.tap(Page::Picker, Some(1), &mut requests, now),
        Tap::Ignored
    );
    // Another page's copy and another page's answer are not this switch's.
    assert!(!view.arrived(Page::Picker));
    assert!(!view.ended(ended(RequestKind::Cookbook { held: None }, None)));
    assert_eq!(view.waiting, Some(RECIPE));

    assert!(view.arrived(RECIPE));
    assert_eq!((view.shown, view.waiting), (Some(RECIPE), None));
    // The answer comes after the copy and lets go of nothing.
    let read = RequestKind::Recipe { id: ID, held: None };
    assert!(!view.ended(ended(read, Some(RequestResult::Done))));
}

#[test]
fn a_switch_that_failed_or_was_closed_opens_nothing_when_its_copy_comes_late() {
    let (mut view, mut requests) = (View::default(), Requests::default());
    let now = Instant::now();
    let read = RequestKind::Recipe { id: ID, held: None };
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
