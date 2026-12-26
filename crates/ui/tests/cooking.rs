//! Which cooking page is open.

use protocol::RequestKind;
use protocol::cooking::RecipeId;
use ui::cooking::{Page, View};

const ID: RecipeId = RecipeId([1; 16]);
const RECIPE: Page = Page::Recipe(ID);
const READ: RequestKind = RequestKind::Recipe { id: ID, etag: None };

#[test]
fn a_cached_page_opens_at_once_and_requests_a_fresh_copy_quietly() {
    let mut view = View::default();
    let mut requested = None;
    view.tap(RECIPE, Some(7), |kind| requested.replace(kind).is_none());
    assert_eq!((view.shown, view.waiting), (Some(RECIPE), None));
    let etag = Some(7);
    assert_eq!(requested, Some(RequestKind::Recipe { id: ID, etag }));
    // The fresh copy is for the next open, and its request failing changes nothing.
    assert!(!view.arrived(RECIPE));
    assert_eq!(view.waits_for(), None);
    assert!(!view.ended());
    assert_eq!((view.shown, view.failed), (Some(RECIPE), None));
}

#[test]
fn a_page_without_a_copy_waits_and_opens_when_it_arrives() {
    let mut view = View::default();
    view.tap(RECIPE, None, |_| true);
    assert_eq!((view.shown, view.waiting), (None, Some(RECIPE)));
    assert_eq!(view.waits_for(), Some(READ));
    // One page waits at a time, even when the second is cached: it requests nothing.
    view.tap(Page::Cookbook, Some(1), |_| panic!("requested"));
    assert_eq!((view.shown, view.waiting), (None, Some(RECIPE)));
    // Another page's copy changes nothing.
    assert!(!view.arrived(Page::Cookbook));
    assert_eq!(view.waiting, Some(RECIPE));

    assert!(view.arrived(RECIPE));
    assert_eq!((view.shown, view.waiting), (Some(RECIPE), None));
    // The response after the copy changes nothing.
    assert!(!view.ended());
    assert_eq!(view.failed, None);
}

#[test]
fn a_page_that_failed_or_was_closed_does_not_open_when_its_copy_comes_late() {
    let mut view = View::default();
    // With no room for its request the page does not wait.
    view.tap(RECIPE, None, |_| false);
    assert_eq!(view.waiting, None);

    view.tap(RECIPE, None, |_| true);
    assert!(view.ended());
    assert!(!view.arrived(RECIPE));
    // The failure row names the page until the next tap.
    assert_eq!(view.failed, Some(RECIPE));

    view.tap(RECIPE, None, |_| true);
    assert_eq!(view.failed, None);
    view.close();
    assert!(!view.arrived(RECIPE));
    assert_eq!((view.shown, view.waiting), (None, None));
}
