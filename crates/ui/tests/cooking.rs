//! Which cooking page shows and when it closes: late answers, one switch at a time, touched
//! pages, the hold's hour, and Cook's return.

use std::sync::OnceLock;
use std::time::{Duration, Instant};

use protocol::cooking::RecipeId;
use protocol::{ActResult, Acted, Action};
use ui::actions::{Actions, Ended};
use ui::cooking::{Arrival, Held, Settled, Tap, Target, Time, View};
use ui::pages::{IDLE_CLOSE, PageKind, Pages};

fn at(s: u64) -> Time {
    static BASE: OnceLock<Instant> = OnceLock::new();
    Time {
        steady: *BASE.get_or_init(Instant::now) + Duration::from_secs(s),
        up: Duration::from_secs(s),
    }
}

const R1: Target = Target::Recipe(RecipeId([1; 16]));
const R2: Target = Target::Recipe(RecipeId([2; 16]));

struct Rig {
    view: View,
    actions: Actions,
    pages: Pages,
}

impl Rig {
    fn new() -> Self {
        Rig {
            view: View::new(),
            actions: Actions::new(0),
            pages: Pages::new(IDLE_CLOSE),
        }
    }

    fn tap(&mut self, target: Target, held: Held, s: u64) -> Tap {
        self.view
            .tap(target, held, &mut self.actions, &mut self.pages, at(s))
    }

    /// The action ends silently at `s`, or with `result`.
    fn answer(&mut self, result: Option<ActResult>, s: u64) -> Option<Ended> {
        match result {
            Some(result) => {
                let act = self.actions.take_unsent().unwrap().0;
                self.actions.acted(Acted {
                    seq: act.seq,
                    result,
                })
            }
            None => self.actions.tick(at(s).steady),
        }
    }

    fn ended(&mut self, result: Option<ActResult>, s: u64) -> Settled {
        let ended = self.answer(result, s).unwrap();
        self.view
            .ended(ended, &mut self.actions, &mut self.pages, at(s))
    }

    fn arrived(&mut self, target: Target, rev: u32, s: u64) -> Arrival {
        self.view.arrived(target, rev, &mut self.pages, at(s).up)
    }
}

#[test]
fn a_held_page_opens_at_once_and_asks_quietly_for_a_fresh_copy() {
    // (target, held rev, page, ask)
    for (target, rev, page, ask) in [
        (
            Target::Picker,
            7,
            PageKind::Picker,
            Action::Cookbook { held: Some(7) },
        ),
        (
            R1,
            3,
            PageKind::Recipe,
            Action::Recipe {
                id: RecipeId([1; 16]),
                held: Some(3),
            },
        ),
    ] {
        let mut r = Rig::new();
        assert_eq!(r.tap(target, Held::Fresh(rev), 0), Tap::Opened(page));
        assert_eq!(r.pages.page(), Some(page));
        assert_eq!(r.actions.take_unsent().unwrap().0.action, ask);
        assert_eq!(r.view.waiting(), None);
    }
}

#[test]
fn a_page_without_data_waits_then_opens_on_arrival() {
    let mut r = Rig::new();
    assert_eq!(r.tap(R1, Held::Nothing, 0), Tap::Waiting);
    assert_eq!(r.pages.page(), None);
    assert_eq!(r.view.waiting(), Some(R1));
    assert_eq!(r.arrived(R1, 5, 1), Arrival::Opened(PageKind::Recipe));
    assert_eq!(r.view.waiting(), None);
    // The answer after the bulk only ends the ask.
    assert_eq!(r.ended(Some(ActResult::Done), 1), Settled::Nothing);
}

#[test]
fn a_late_answer_changes_nothing() {
    // Whether Close or a failure ended the switch before the copy came.
    for close in [false, true] {
        let mut r = Rig::new();
        r.tap(R1, Held::Nothing, 0);
        if close {
            r.view.close(&mut r.pages);
        } else {
            // The ask fails, and the control lets go.
            assert_eq!(r.ended(Some(ActResult::Home), 1), Settled::LetGo);
        }
        assert_eq!(r.arrived(R1, 5, 30), Arrival::Stored);
        assert_eq!(r.pages.page(), None);
        assert_eq!(r.view.waiting(), None);
    }
}

#[test]
fn an_answer_for_another_target_does_not_settle_the_switch() {
    let mut r = Rig::new();
    r.tap(R1, Held::Nothing, 0);
    r.view.close(&mut r.pages);
    r.tap(R2, Held::Nothing, 1);
    // The first ask's late failure and its late copy leave the second switch waiting.
    assert_eq!(r.ended(Some(ActResult::Home), 2), Settled::Nothing);
    assert_eq!(r.arrived(R1, 5, 3), Arrival::Stored);
    assert_eq!(r.view.waiting(), Some(R2));
    assert_eq!(r.pages.page(), None);
}

#[test]
fn one_switch_waits_at_a_time_and_close_ends_it() {
    let mut r = Rig::new();
    assert_eq!(r.tap(R1, Held::Nothing, 0), Tap::Waiting);
    assert_eq!(r.tap(R2, Held::Fresh(1), 1), Tap::Ignored);
    assert_eq!(r.tap(Target::Picker, Held::Nothing, 1), Tap::Ignored);
    assert_eq!(r.view.waiting(), Some(R1));
    r.view.close(&mut r.pages);
    assert_eq!(r.tap(R2, Held::Fresh(1), 2), Tap::Opened(PageKind::Recipe));
}

#[test]
fn a_full_set_of_pendings_ignores_the_tap() {
    let mut r = Rig::new();
    for i in 0..8u16 {
        r.actions
            .tap(Action::Pause { id: i }, None, at(0).steady)
            .unwrap();
    }
    assert_eq!(r.tap(R1, Held::Nothing, 0), Tap::Ignored);
    assert_eq!(r.view.waiting(), None);
}

#[test]
fn a_stale_cookbook_waits_and_on_failure_opens_from_the_cache_with_no_plan() {
    // (how the ask ended, whether the page then shows its plan)
    for (end, current) in [
        (Some(ActResult::Home), false),
        (None, false),
        (Some(ActResult::Done), true),
    ] {
        let mut r = Rig::new();
        assert_eq!(r.tap(Target::Picker, Held::Stale(4), 0), Tap::Waiting);
        assert_eq!(r.pages.page(), None);
        let s = if end.is_none() { 41 } else { 1 };
        assert_eq!(
            r.ended(end, s),
            Settled::Opened {
                kind: PageKind::Picker,
                plan: current
            }
        );
        // A copy of rev 4 is a redraw only if the page opened with no plan.
        let again = r.arrived(Target::Picker, 4, s + 1);
        assert_eq!(
            again,
            if current {
                Arrival::Stored
            } else {
                Arrival::Redraw
            }
        );
    }
}

#[test]
fn a_failed_ask_without_a_cache_lets_go() {
    for end in [Some(ActResult::NotAllowed), Some(ActResult::TimedOut), None] {
        let mut r = Rig::new();
        r.tap(Target::Picker, Held::Nothing, 0);
        assert_eq!(r.ended(end, 41), Settled::LetGo);
        assert_eq!(r.pages.page(), None);
    }
}

#[test]
fn a_touched_page_keeps_its_copy() {
    // (touched since opening, rev arriving, what it does)
    for (touched, rev, result) in [
        (false, 2, Arrival::Redraw),
        (false, 1, Arrival::Stored),
        (true, 2, Arrival::Stored),
    ] {
        let mut r = Rig::new();
        r.tap(R1, Held::Fresh(1), 0);
        if touched {
            r.pages.touched(at(5).up);
        }
        assert_eq!(r.arrived(R1, rev, 6), result);
        // A copy of another recipe never redraws this page.
        assert_eq!(r.arrived(R2, 9, 7), Arrival::Stored);
    }
}

#[test]
fn a_redrawn_copy_is_not_redrawn_again_and_the_next_open_starts_untouched() {
    let mut r = Rig::new();
    r.tap(R1, Held::Fresh(1), 0);
    assert_eq!(r.arrived(R1, 2, 1), Arrival::Redraw);
    assert_eq!(r.arrived(R1, 2, 2), Arrival::Stored);
    r.pages.touched(at(3).up);
    r.view.close(&mut r.pages);
    r.tap(R1, Held::Fresh(2), 4);
    assert_eq!(r.arrived(R1, 3, 5), Arrival::Redraw);
}

#[test]
fn the_hold_keeps_a_cooking_page_open_and_counts_the_hour_from_the_last_dismissal() {
    let hour = IDLE_CLOSE.as_secs();
    let mut r = Rig::new();
    r.tap(Target::Picker, Held::Fresh(1), 0);
    r.pages.hold(true, at(0).up);
    assert_eq!(r.pages.closes_at(), None);
    assert!(!r.view.tick(&mut r.pages, at(10 * hour).up));
    // The last timer is dismissed at 5 hours; the hour counts from there.
    r.pages.hold(false, at(5 * hour).up);
    assert_eq!(r.pages.closes_at(), Some(at(6 * hour).up));
    assert!(!r.view.tick(&mut r.pages, at(6 * hour - 1).up));
    assert!(r.view.tick(&mut r.pages, at(6 * hour).up));
}

#[test]
fn a_touch_after_the_dismissal_is_later_and_a_dismissal_after_a_touch_is_later() {
    let hour = IDLE_CLOSE.as_secs();
    for (touch, release, closes) in [(2 * hour, hour, 3 * hour), (hour, 2 * hour, 3 * hour)] {
        let mut r = Rig::new();
        r.tap(R1, Held::Fresh(1), 0);
        r.pages.hold(true, at(0).up);
        r.pages.touched(at(touch).up);
        r.pages.hold(false, at(release).up);
        assert_eq!(r.pages.closes_at(), Some(at(closes).up));
    }
}

#[test]
fn the_hold_leaves_other_pages_alone() {
    let mut pages = Pages::new(IDLE_CLOSE);
    pages.hold(true, Duration::ZERO);
    pages.open(PageKind::Calendar, Duration::ZERO);
    assert_eq!(pages.closes_at(), Some(IDLE_CLOSE));
    assert!(pages.tick(IDLE_CLOSE));
}

#[test]
fn a_page_that_closed_by_itself_is_reopened_by_cook_and_close_ends_the_recipe() {
    // (idle close or Close, Cook's target afterwards)
    for (by_idle, cook) in [(true, R1), (false, Target::Picker)] {
        let mut r = Rig::new();
        r.tap(R1, Held::Fresh(1), 0);
        if by_idle {
            assert!(r.view.tick(&mut r.pages, at(IDLE_CLOSE.as_secs()).up));
        } else {
            r.view.close(&mut r.pages);
        }
        assert_eq!(r.pages.page(), None);
        assert_eq!(r.view.cook(), cook);
    }
}

#[test]
fn an_idle_picker_does_not_keep_a_recipe_and_back_to_the_picker_forgets_it() {
    let mut r = Rig::new();
    r.tap(Target::Picker, Held::Fresh(1), 0);
    assert!(r.view.tick(&mut r.pages, at(IDLE_CLOSE.as_secs()).up));
    assert_eq!(r.view.cook(), Target::Picker);
    r.tap(R1, Held::Fresh(1), 4000);
    r.tap(Target::Picker, Held::Fresh(1), 4001);
    assert!(
        r.view
            .tick(&mut r.pages, at(4001 + IDLE_CLOSE.as_secs()).up)
    );
    assert_eq!(r.view.cook(), Target::Picker);
}

#[test]
fn a_state_without_the_cook_widget_closes_a_cooking_page_and_a_waiting_switch() {
    let mut r = Rig::new();
    r.tap(R1, Held::Fresh(1), 0);
    r.view.widget_lost(&mut r.pages);
    assert_eq!(r.pages.page(), None);
    assert_eq!(r.view.cook(), Target::Picker);
    r.view.close(&mut r.pages);
    r.tap(R2, Held::Nothing, 1);
    r.view.widget_lost(&mut r.pages);
    assert_eq!(r.view.waiting(), None);
    // Another kind of page stays.
    r.pages.open(PageKind::Calendar, at(2).up);
    r.view.widget_lost(&mut r.pages);
    assert_eq!(r.pages.page(), Some(PageKind::Calendar));
}

#[test]
fn a_tap_on_an_ask_made_with_a_dropped_copy_asks_again_when_it_ends() {
    let mut r = Rig::new();
    // The quiet ask went out with rev 3 held; the cache then dropped the recipe.
    r.tap(R1, Held::Fresh(3), 0);
    r.view.close(&mut r.pages);
    assert_eq!(r.tap(R1, Held::Nothing, 1), Tap::Waiting);
    // That ask's `Done` brings no data: the switch keeps waiting and asks again.
    assert_eq!(r.ended(Some(ActResult::Done), 2), Settled::Nothing);
    assert_eq!(r.view.waiting(), Some(R1));
    let act = r.actions.take_unsent().unwrap().0;
    assert_eq!(
        act.action,
        Action::Recipe {
            id: RecipeId([1; 16]),
            held: None
        }
    );
    assert_eq!(r.arrived(R1, 4, 3), Arrival::Opened(PageKind::Recipe));
}

#[test]
fn a_switch_ends_when_another_page_opens_over_it() {
    // (the arrival, or the failure, that comes late)
    for failure in [false, true] {
        let mut r = Rig::new();
        r.tap(R1, Held::Nothing, 0);
        r.pages.open(PageKind::Calendar, at(1).up);
        if failure {
            assert_eq!(r.ended(Some(ActResult::Home), 2), Settled::Nothing);
        } else {
            assert_eq!(r.arrived(R1, 5, 2), Arrival::Stored);
        }
        assert_eq!(r.pages.page(), Some(PageKind::Calendar));
        assert_eq!(r.view.waiting(), None);
    }
}

#[test]
fn a_copy_redraws_only_the_page_showing() {
    let mut r = Rig::new();
    r.tap(R1, Held::Fresh(1), 0);
    r.pages.open(PageKind::Calendar, at(1).up);
    assert_eq!(r.arrived(R1, 2, 2), Arrival::Stored);
    // An idle close of the calendar keeps no recipe.
    assert!(r.view.tick(&mut r.pages, at(1 + IDLE_CLOSE.as_secs()).up));
    assert_eq!(r.view.cook(), Target::Picker);
}

#[test]
fn a_lost_widget_leaves_another_page_open_and_ends_the_switch() {
    let mut r = Rig::new();
    r.tap(R1, Held::Nothing, 0);
    r.pages.open(PageKind::Calendar, at(1).up);
    r.view.widget_lost(&mut r.pages);
    assert_eq!(r.pages.page(), Some(PageKind::Calendar));
    assert_eq!(r.view.waiting(), None);
}
