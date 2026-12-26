//! Which cooking page is open.

use protocol::RequestKind;
use protocol::cooking::RecipeId;
use ui::cooking::{Page, View};

const ID: RecipeId = RecipeId([1; 16]);
const RECIPE: Page = Page::Recipe(ID);
const READ: RequestKind = RequestKind::Recipe { id: ID, etag: None };

fn no_copy(_: Page) -> bool {
    panic!("asked for a copy")
}

#[test]
fn a_cached_page_opens_at_once_and_requests_a_fresh_copy_quietly() {
    let mut view = View::default();
    let mut requested = None;
    view.tap(RECIPE, Some(7), |kind| requested.replace(kind).is_none());
    assert_eq!((view.shown, view.waiting), (Some(RECIPE), None));
    let etag = Some(7);
    let fresh = RequestKind::Recipe { id: ID, etag };
    assert_eq!(requested, Some(fresh));
    // The fresh copy is for the next open, and its request failing changes nothing.
    assert!(!view.ended(fresh, no_copy));
    assert_eq!((view.shown, view.failed), (Some(RECIPE), None));
}

#[test]
fn a_page_without_a_copy_waits_and_opens_when_its_request_ends_with_one() {
    let mut view = View::default();
    view.tap(RECIPE, None, |_| true);
    assert_eq!((view.shown, view.waiting), (None, Some(RECIPE)));
    // One page waits at a time, even when the second is cached: it requests nothing.
    view.tap(Page::Cookbook, Some(1), |_| panic!("requested"));
    assert_eq!((view.shown, view.waiting), (None, Some(RECIPE)));
    // Another request ending changes nothing.
    assert!(!view.ended(RequestKind::Cookbook { etag: None }, no_copy));
    assert_eq!(view.waiting, Some(RECIPE));

    assert!(view.ended(READ, |page| page == RECIPE));
    assert_eq!(
        (view.shown, view.waiting, view.failed),
        (Some(RECIPE), None, None)
    );
}

#[test]
fn a_page_whose_request_ends_without_a_copy_has_failed() {
    let mut view = View::default();
    // With no request made, the page does not wait.
    view.tap(RECIPE, None, |_| false);
    assert_eq!(view.waiting, None);

    view.tap(RECIPE, None, |_| true);
    assert!(view.ended(READ, |_| false));
    // The failure row names the page until the next tap.
    assert_eq!(
        (view.shown, view.waiting, view.failed),
        (None, None, Some(RECIPE))
    );

    view.tap(RECIPE, None, |_| true);
    assert_eq!(view.failed, None);
    // Closed, its request ending opens nothing.
    view.close();
    assert!(!view.ended(READ, no_copy));
    assert_eq!((view.shown, view.waiting), (None, None));
}
