//! Which cooking page shows: late answers, one switch at a time, touched pages, and Cook's
//! return.

use std::sync::OnceLock;
use std::time::{Duration, Instant};

use protocol::cooking::RecipeId;
use protocol::{ActResult, Acted, Action};
use ui::actions::Actions;
use ui::cooking::{Arrival, Held, Settled, Tap, Target, View};

fn at(s: u64) -> Instant {
    static BASE: OnceLock<Instant> = OnceLock::new();
    *BASE.get_or_init(Instant::now) + Duration::from_secs(s)
}

const R1: Target = Target::Recipe(RecipeId([1; 16]));
const R2: Target = Target::Recipe(RecipeId([2; 16]));

#[derive(Default)]
struct Rig {
    view: View,
    actions: Actions,
}

impl Rig {
    fn tap(&mut self, target: Target, held: Held, s: u64) -> Tap {
        self.view.tap(target, held, &mut self.actions, at(s))
    }

    /// The oldest ask ends at `s`: with `result`, or silently.
    fn ended(&mut self, result: Option<ActResult>, s: u64) -> Settled {
        let ended = match result {
            Some(result) => {
                let seq = self.actions.take_unsent().unwrap().seq;
                self.actions.acted(Acted { seq, result })
            }
            None => self.actions.tick(at(s)),
        };
        self.view.ended(ended.unwrap(), &mut self.actions, at(s))
    }
}

#[test]
fn a_held_page_opens_at_once_and_asks_quietly_for_a_fresh_copy() {
    let id = RecipeId([1; 16]);
    for (target, ask) in [
        (Target::Picker, Action::Cookbook { held: Some(7) }),
        (R1, Action::Recipe { id, held: Some(7) }),
    ] {
        let mut r = Rig::default();
        assert_eq!(r.tap(target, Held::Fresh(7), 0), Tap::Opened);
        assert_eq!(r.view.shown(), Some(target));
        assert_eq!(r.actions.take_unsent().unwrap().action, ask);
        assert_eq!(r.view.waiting(), None);
    }
}

#[test]
fn a_page_without_data_waits_then_opens_on_arrival() {
    let mut r = Rig::default();
    assert_eq!(r.tap(R1, Held::Nothing, 0), Tap::Waiting);
    assert_eq!((r.view.shown(), r.view.waiting()), (None, Some(R1)));
    assert_eq!(r.view.arrived(R1, 5, true), Arrival::Opened);
    assert_eq!((r.view.shown(), r.view.waiting()), (Some(R1), None));
    // The answer after the bulk only ends the ask.
    assert_eq!(r.ended(Some(ActResult::Done), 1), Settled::Nothing);
}

#[test]
fn a_late_answer_changes_nothing() {
    // Whether Close or a failure ended the switch before the copy came.
    for close in [false, true] {
        let mut r = Rig::default();
        r.tap(R1, Held::Nothing, 0);
        if close {
            r.view.close();
        } else {
            assert_eq!(r.ended(Some(ActResult::Home), 1), Settled::LetGo);
        }
        assert_eq!(r.view.arrived(R1, 5, true), Arrival::Stored);
        assert_eq!((r.view.shown(), r.view.waiting()), (None, None));
    }
}

#[test]
fn an_answer_for_another_target_does_not_settle_the_switch() {
    let mut r = Rig::default();
    r.tap(R1, Held::Nothing, 0);
    r.view.close();
    r.tap(R2, Held::Nothing, 1);
    // The first ask's late failure and its late copy leave the second switch waiting.
    assert_eq!(r.ended(Some(ActResult::Home), 2), Settled::Nothing);
    assert_eq!(r.view.arrived(R1, 5, true), Arrival::Stored);
    assert_eq!((r.view.shown(), r.view.waiting()), (None, Some(R2)));
}

#[test]
fn one_switch_waits_at_a_time_and_close_ends_it() {
    let mut r = Rig::default();
    assert_eq!(r.tap(R1, Held::Nothing, 0), Tap::Waiting);
    assert_eq!(r.tap(R2, Held::Fresh(1), 1), Tap::Ignored);
    assert_eq!(r.tap(Target::Picker, Held::Nothing, 1), Tap::Ignored);
    assert_eq!(r.view.waiting(), Some(R1));
    r.view.close();
    assert_eq!(r.tap(R2, Held::Fresh(1), 2), Tap::Opened);
}

#[test]
fn a_full_set_of_pendings_ignores_the_tap() {
    let mut r = Rig::default();
    for id in 0..8 {
        r.actions.tap(Action::Pause { id }, at(0)).unwrap();
    }
    assert_eq!(r.tap(R1, Held::Nothing, 0), Tap::Ignored);
    assert_eq!(r.view.waiting(), None);
}

#[test]
fn a_stale_cookbook_waits_and_on_failure_opens_from_the_cache_with_no_plan() {
    // (how the ask ended, whether the page then shows its plan)
    for (end, plan) in [
        (Some(ActResult::Home), false),
        (None, false),
        (Some(ActResult::Done), true),
    ] {
        let mut r = Rig::default();
        assert_eq!(r.tap(Target::Picker, Held::Stale(4), 0), Tap::Waiting);
        assert_eq!(r.view.shown(), None);
        assert_eq!(r.ended(end, 41), Settled::Opened { plan });
        assert_eq!(r.view.shown(), Some(Target::Picker));
        // A copy of rev 4 is a redraw only if the page opened with no plan.
        let again = r.view.arrived(Target::Picker, 4, true);
        assert_eq!(again == Arrival::Redraw, !plan);
    }
}

#[test]
fn a_failed_ask_without_a_cache_lets_go() {
    for end in [Some(ActResult::NotAllowed), Some(ActResult::TimedOut), None] {
        let mut r = Rig::default();
        r.tap(Target::Picker, Held::Nothing, 0);
        assert_eq!(r.ended(end, 41), Settled::LetGo);
        assert_eq!(r.view.shown(), None);
    }
}

#[test]
fn a_fresh_copy_redraws_an_untouched_page_once() {
    // (untouched, rev arriving, what it does)
    for (untouched, rev, result) in [
        (true, 2, Arrival::Redraw),
        (true, 1, Arrival::Stored),
        (false, 2, Arrival::Stored),
    ] {
        let mut r = Rig::default();
        r.tap(R1, Held::Fresh(1), 0);
        assert_eq!(r.view.arrived(R1, rev, untouched), result);
        assert_eq!(r.view.arrived(R1, rev, untouched), Arrival::Stored, "again");
        // A copy of another recipe never redraws this page.
        assert_eq!(r.view.arrived(R2, 9, true), Arrival::Stored);
    }
}

#[test]
fn cook_reopens_the_recipe_a_page_closed_by_itself_on() {
    // (how the recipe page closed, Cook's target afterwards)
    for (idled, cook) in [(true, R1), (false, Target::Picker)] {
        let mut r = Rig::default();
        r.tap(R1, Held::Fresh(1), 0);
        if idled {
            r.view.idled();
        } else {
            r.view.close();
        }
        assert_eq!(r.view.shown(), None);
        assert_eq!(r.view.cook(), cook);
    }
    // A picker that closed by itself keeps none, and neither does going back to the picker.
    let mut r = Rig::default();
    r.tap(R1, Held::Fresh(1), 0);
    r.view.idled();
    r.tap(Target::Picker, Held::Fresh(1), 1);
    assert_eq!(r.view.cook(), Target::Picker);
    r.view.idled();
    assert_eq!(r.view.cook(), Target::Picker);
}

#[test]
fn a_tap_on_an_ask_made_with_a_dropped_copy_asks_again_when_it_ends() {
    let mut r = Rig::default();
    // The quiet ask went out with rev 3 held; the cache then dropped the recipe.
    r.tap(R1, Held::Fresh(3), 0);
    r.view.close();
    assert_eq!(r.tap(R1, Held::Nothing, 1), Tap::Waiting);
    // That ask's `Done` brings no data: the switch keeps waiting and asks again.
    assert_eq!(r.ended(Some(ActResult::Done), 2), Settled::Nothing);
    assert_eq!(r.view.waiting(), Some(R1));
    let id = RecipeId([1; 16]);
    let again = Action::Recipe { id, held: None };
    assert_eq!(r.actions.take_unsent().unwrap().action, again);
    assert_eq!(r.view.arrived(R1, 4, true), Arrival::Opened);
}
