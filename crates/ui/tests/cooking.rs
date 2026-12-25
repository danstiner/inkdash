//! Which cooking page shows: late answers, one switch at a time, touched pages, and Cook's
//! return.

use std::sync::OnceLock;
use std::time::{Duration, Instant};

use protocol::cooking::RecipeId;
use protocol::{ActResult, Acted, Action};
use ui::actions::Actions;
use ui::cooking::{Arrival, Page, Tap, View};

fn at(s: u64) -> Instant {
    static BASE: OnceLock<Instant> = OnceLock::new();
    *BASE.get_or_init(Instant::now) + Duration::from_secs(s)
}

const R1: Page = Page::Recipe(RecipeId([1; 16]));
const R2: Page = Page::Recipe(RecipeId([2; 16]));

#[derive(Default)]
struct Rig {
    view: View,
    actions: Actions,
}

impl Rig {
    fn tap(&mut self, page: Page, held: Option<u32>, s: u64) -> Tap {
        self.view.tap(page, held, &mut self.actions, at(s))
    }

    /// The oldest ask ends: with `result`, or silently.
    fn ended(&mut self, result: Option<ActResult>) -> bool {
        let ended = match result {
            Some(result) => {
                let seq = self.actions.take_unsent().unwrap().seq;
                self.actions.acted(Acted { seq, result })
            }
            None => self.actions.tick(at(3600)),
        };
        self.view.ended(ended.unwrap())
    }

    fn pages(&self) -> (Option<Page>, Option<Page>) {
        (self.view.shown(), self.view.waiting())
    }
}

#[test]
fn a_held_page_opens_at_once_and_asks_quietly_for_a_fresh_copy() {
    let id = RecipeId([1; 16]);
    for (page, ask) in [
        (Page::Picker, Action::Cookbook { held: Some(7) }),
        (R1, Action::Recipe { id, held: Some(7) }),
    ] {
        let mut r = Rig::default();
        assert_eq!(r.tap(page, Some(7), 0), Tap::Opened);
        assert_eq!(r.pages(), (Some(page), None));
        assert_eq!(r.actions.take_unsent().unwrap().action, ask);
    }
}

#[test]
fn a_page_without_data_waits_then_opens_on_arrival() {
    let mut r = Rig::default();
    assert_eq!(r.tap(R1, None, 0), Tap::Waiting);
    assert_eq!(r.pages(), (None, Some(R1)));
    assert_eq!(r.view.arrived(R1, 5), Arrival::Opened);
    assert_eq!(r.pages(), (Some(R1), None));
    // The answer after the copy only ends the ask.
    assert!(!r.ended(Some(ActResult::Done)));
}

#[test]
fn a_failed_ask_without_a_copy_lets_go_and_its_late_copy_opens_nothing() {
    // Refused, or never answered.
    for end in [Some(ActResult::Home), None] {
        let mut r = Rig::default();
        r.tap(R1, None, 0);
        assert!(r.ended(end));
        assert_eq!(r.view.arrived(R1, 5), Arrival::Stored);
        assert_eq!(r.pages(), (None, None));
    }
}

#[test]
fn an_answer_for_another_page_does_not_settle_the_switch() {
    let mut r = Rig::default();
    r.tap(R1, None, 0);
    r.view.close();
    r.tap(R2, None, 1);
    // The first ask's late failure and its late copy leave the second switch waiting.
    assert!(!r.ended(Some(ActResult::Home)));
    assert_eq!(r.view.arrived(R1, 5), Arrival::Stored);
    assert_eq!(r.pages(), (None, Some(R2)));
}

#[test]
fn one_switch_waits_at_a_time_and_close_ends_it() {
    let mut r = Rig::default();
    assert_eq!(r.tap(R1, None, 0), Tap::Waiting);
    assert_eq!(r.tap(R2, Some(1), 1), Tap::Ignored);
    assert_eq!(r.tap(Page::Picker, None, 1), Tap::Ignored);
    assert_eq!(r.pages(), (None, Some(R1)));
    r.view.close();
    assert_eq!(r.tap(R2, Some(1), 2), Tap::Opened);
}

#[test]
fn with_no_place_for_an_ask_only_a_held_page_opens() {
    let mut r = Rig::default();
    for id in 0..8 {
        r.actions.tap(Action::Pause { id }, at(0)).unwrap();
    }
    assert_eq!(r.tap(R1, None, 0), Tap::Ignored);
    assert_eq!(r.pages(), (None, None));
    assert_eq!(r.tap(R2, Some(1), 0), Tap::Opened);
}

#[test]
fn a_fresh_copy_redraws_an_untouched_page_once() {
    // (touched since it opened, hash arriving, what it does)
    for (touched, hash, result) in [
        (false, 2, Arrival::Redraw),
        (false, 1, Arrival::Stored),
        (true, 2, Arrival::Stored),
    ] {
        let mut r = Rig::default();
        // A touch before the page opened is not one on it.
        r.view.touched();
        r.tap(R1, Some(1), 0);
        if touched {
            r.view.touched();
        }
        assert_eq!(r.view.arrived(R1, hash), result);
        assert_eq!(r.view.arrived(R1, hash), Arrival::Stored, "again");
        // A copy of another recipe never redraws this page.
        assert_eq!(r.view.arrived(R2, 9), Arrival::Stored);
    }
}

#[test]
fn cook_reopens_the_recipe_a_page_closed_by_itself_on() {
    // (how the recipe page closed, Cook's page afterwards)
    for (idled, cook) in [(true, R1), (false, Page::Picker)] {
        let mut r = Rig::default();
        r.tap(R1, Some(1), 0);
        if idled {
            r.view.idled();
        } else {
            r.view.close();
        }
        assert_eq!(r.pages(), (None, None));
        assert_eq!(r.view.cook(), cook);
    }

    let mut r = Rig::default();
    r.tap(R1, Some(1), 0);
    r.view.idled();
    // Another page that closes, by itself or not, forgets nothing.
    r.view.idled();
    r.view.close();
    assert_eq!(r.view.cook(), R1);
    // A recipe that cannot be had is forgotten: Cook goes to the picker again.
    r.tap(R1, None, 1);
    assert!(r.ended(Some(ActResult::Home)));
    assert_eq!(r.view.cook(), Page::Picker);

    // A picker that closed by itself keeps no recipe.
    r.tap(R1, Some(1), 2);
    r.view.close();
    r.tap(Page::Picker, Some(1), 3);
    r.view.idled();
    assert_eq!(r.view.cook(), Page::Picker);
}

#[test]
fn the_failure_row_names_the_page_that_did_not_come_until_the_next_touch() {
    let mut r = Rig::default();
    r.tap(R1, None, 0);
    assert!(r.ended(Some(ActResult::Home)));
    assert_eq!(r.view.failed(), Some(R1));
    r.view.touched();
    assert_eq!(r.view.failed(), None);
    // A close takes it away, and so does the page's copy coming after all.
    r.tap(R1, None, 1);
    assert!(r.ended(None));
    r.view.close();
    assert_eq!(r.view.failed(), None);
    r.tap(Page::Picker, None, 2);
    assert!(r.ended(None));
    assert_eq!(r.view.arrived(R1, 5), Arrival::Stored);
    assert_eq!(r.view.failed(), Some(Page::Picker));
    assert_eq!(r.view.arrived(Page::Picker, 5), Arrival::Stored);
    assert_eq!(r.view.failed(), None);
    // A quiet ask that fails says nothing: its page is open.
    r.tap(R2, Some(1), 3);
    assert!(!r.ended(Some(ActResult::Home)));
    assert_eq!(r.view.failed(), None);
}
