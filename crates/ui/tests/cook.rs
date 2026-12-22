//! The Cook button's flow: a held cookbook opens at once, none waits and opens on the bulk,
//! a late answer changes nothing, and the loop's wait picks the earliest reason.

use std::sync::OnceLock;
use std::time::{Duration, Instant};

use protocol::cooking::{Category, Cookbook, Day, Entry, Planned, RecipeId};
use protocol::{ActResult, Acted, Action, Date, TimeZone, UtcSeconds};
use ui::cook::{Cook, Due, Fate, Reaction, Waits, fate, held, list_of};
use ui::cooking::{Held, Time};
use ui::cooking_frame::Failure;
use ui::picker::Row;

fn at(s: u64) -> Time {
    static BASE: OnceLock<Instant> = OnceLock::new();
    Time {
        steady: *BASE.get_or_init(Instant::now) + Duration::from_secs(s),
        up: Duration::from_secs(s),
    }
}

const DATE: Date = Date(20_454);
const ZONE: TimeZone = TimeZone {
    offset_s: 0,
    next: None,
};

fn noon(days_after: i64) -> UtcSeconds {
    UtcSeconds((i64::from(DATE.0) + days_after) * 86_400 + 12 * 3600)
}

/// A cookbook with a meal planned today, two categories and three recipes.
fn book<'a>(rev: u32, days: &'a [Day<'a>]) -> Cookbook<'a> {
    Cookbook {
        date: DATE,
        rev,
        partial: false,
        planned: days.into(),
        categories: [Category("Soups"), Category("Bakes")].as_slice().into(),
        more_categories: 0,
        recipes: RECIPES.as_slice().into(),
        more: 0,
    }
}

const RECIPES: [Entry<'static>; 3] = [
    Entry {
        id: RecipeId([1; 16]),
        name: "Leek soup",
        categories: 0b01,
    },
    Entry {
        id: RecipeId([2; 16]),
        name: "Oat loaf",
        categories: 0b10,
    },
    Entry {
        id: RecipeId([3; 16]),
        name: "Plum jam",
        categories: 0b10,
    },
];

fn with_book<R>(rev: u32, f: impl FnOnce(&Cookbook<'_>) -> R) -> R {
    let meals = [Planned {
        id: RecipeId([1; 16]),
        name: "Leek soup",
    }];
    let days = [Day {
        meals: meals.as_slice().into(),
        more: 0,
    }];
    f(&book(rev, &days))
}

#[test]
fn a_held_cookbook_opens_at_once_and_asks_quietly_for_a_fresh_one() {
    let mut cook = Cook::new(0);
    assert_eq!(cook.tap(Held::Fresh(7), at(0)), Reaction::Open);
    assert!(cook.open() && !cook.waiting());
    let (act, ends) = cook.outgoing().unwrap();
    assert_eq!(act.action, Action::Cookbook { held: Some(7) });
    assert_eq!(ends, at(40).steady);
    assert!(cook.outgoing().is_none());
    // The same copy answered: nothing on the panel changes. A newer copy of the untouched page
    // is drawn again; one after a touch waits for the next open.
    let same = Acted {
        seq: act.seq,
        result: ActResult::Done,
    };
    assert_eq!(cook.acted(same, at(1)), Reaction::Nothing);
    assert_eq!(cook.cookbook(8, at(1).up), Reaction::Update);
    cook.touched(at(2).up);
    assert_eq!(cook.cookbook(9, at(3).up), Reaction::Nothing);
}

#[test]
fn a_tap_with_no_cache_waits_and_opens_on_the_bulk_message() {
    let mut cook = Cook::new(0);
    assert_eq!(cook.tap(Held::Nothing, at(0)), Reaction::Update);
    assert!(cook.waiting() && !cook.open());
    let (act, _) = cook.outgoing().unwrap();
    assert_eq!(act.action, Action::Cookbook { held: None });
    // A second tap while it waits does nothing and asks nothing.
    assert_eq!(cook.tap(Held::Nothing, at(1)), Reaction::Nothing);
    assert!(cook.outgoing().is_none());
    assert_eq!(cook.cookbook(5, at(2).up), Reaction::Open);
    assert!(cook.open() && !cook.waiting());
    // `Done` after the bulk only ends the ask.
    let acted = Acted {
        seq: act.seq,
        result: ActResult::Done,
    };
    assert_eq!(cook.acted(acted, at(2)), Reaction::Nothing);
    assert!(cook.waits(None, at(2), false).expiry.is_none());
}

#[test]
fn a_late_answer_changes_nothing() {
    for ending in ["a reason", "silence", "close"] {
        let mut cook = Cook::new(0);
        cook.tap(Held::Nothing, at(0));
        let (act, _) = cook.outgoing().unwrap();
        let reaction = match ending {
            "a reason" => cook.acted(
                Acted {
                    seq: act.seq,
                    result: ActResult::Home,
                },
                at(1),
            ),
            "silence" => cook.expire(at(41)),
            _ => cook.close(),
        };
        assert_eq!(reaction, Reaction::Update, "{ending}");
        assert!(!cook.waiting() && !cook.open(), "{ending}");
        assert_eq!(cook.cookbook(5, at(50).up), Reaction::Nothing, "{ending}");
        assert!(!cook.open(), "{ending}");
        // The answer that comes after is for no ask.
        let late = Acted {
            seq: act.seq,
            result: ActResult::Done,
        };
        assert_eq!(cook.acted(late, at(51)), Reaction::Nothing, "{ending}");
    }
}

#[test]
fn a_failure_shows_the_row_until_the_next_tap() {
    let mut cook = Cook::new(0);
    cook.tap(Held::Nothing, at(0));
    let (act, _) = cook.outgoing().unwrap();
    cook.acted(
        Acted {
            seq: act.seq,
            result: ActResult::Unknown,
        },
        at(1),
    );
    assert_eq!(cook.frame().failure(), Some(Failure::Cookbook));
    // The tap clears the row, and the next failure raises it again.
    assert_eq!(cook.tap(Held::Nothing, at(2)), Reaction::Update);
    assert_eq!(cook.frame().failure(), None);
    assert_eq!(cook.expire(at(43)), Reaction::Update);
    assert_eq!(cook.frame().failure(), Some(Failure::Cookbook));
}

#[test]
fn an_old_cookbook_waits_for_a_fresh_one_and_opens_with_no_plan_when_the_ask_fails() {
    for (result, plan) in [
        (Some(ActResult::Done), true),
        (Some(ActResult::Home), false),
        (None, false),
    ] {
        let mut cook = Cook::new(0);
        assert_eq!(cook.tap(Held::Stale(3), at(0)), Reaction::Update);
        let reaction = match result {
            Some(result) => {
                let (act, _) = cook.outgoing().unwrap();
                assert_eq!(act.action, Action::Cookbook { held: Some(3) });
                cook.acted(
                    Acted {
                        seq: act.seq,
                        result,
                    },
                    at(1),
                )
            }
            None => cook.expire(at(41)),
        };
        assert_eq!(reaction, Reaction::Open);
        let has_plan = with_book(3, |b| {
            cook.look(Some(b), &ZONE, noon(0), None)
                .unwrap()
                .plan
                .is_some()
        });
        assert_eq!(has_plan, plan, "{result:?}");
    }
}

#[test]
fn what_the_cache_holds_says_how_the_tap_opens() {
    with_book(4, |b| {
        assert_eq!(held(None, Some(&ZONE), Some(noon(0))), Held::Nothing);
        assert_eq!(held(Some(b), Some(&ZONE), Some(noon(0))), Held::Fresh(4));
        assert_eq!(held(Some(b), Some(&ZONE), Some(noon(1))), Held::Fresh(4));
        assert_eq!(held(Some(b), Some(&ZONE), Some(noon(2))), Held::Stale(4));
        // With no state or no clock, today is not known: the copy is not good to open on.
        assert_eq!(held(Some(b), None, Some(noon(0))), Held::Stale(4));
        assert_eq!(held(Some(b), Some(&ZONE), None), Held::Stale(4));
    });
}

#[test]
fn the_lists_turn_and_fall_back_to_the_first_when_their_category_goes() {
    let mut cook = Cook::new(0);
    cook.tap(Held::Fresh(1), at(0));
    with_book(1, |b| {
        let look = cook.look(Some(b), &ZONE, noon(0), None).unwrap();
        assert!(!look.back());
        let rows: Vec<_> = look.rows().collect();
        // The categories, then all recipes.
        assert!(matches!(rows[1], Row::Category { index: 1, .. }));
        assert_eq!(cook.open_list(list_of(&rows[1]).unwrap()), Reaction::Update);
        let look = cook.look(Some(b), &ZONE, noon(0), None).unwrap();
        assert!(look.back());
        assert_eq!(look.title, "Bakes");
        assert_eq!(look.rows().count(), 2);
        // One page: the pager has nowhere to go.
        assert_eq!(cook.turn(&look, true), Reaction::Nothing);
        assert_eq!(cook.turn(&look, false), Reaction::Nothing);
        assert_eq!(cook.go_back(), Reaction::Update);
        assert_eq!(cook.go_back(), Reaction::Nothing);
        cook.open_list(list_of(&rows[1]).unwrap());
        // A newer cookbook with no such category shows the first list.
        let mut fewer = *b;
        fewer.categories = [Category("Soups")].as_slice().into();
        let look = cook.look(Some(&fewer), &ZONE, noon(0), None).unwrap();
        assert!(!look.back());
        assert_eq!(list_of(&Row::Recipe(RECIPES[0])), None);
        assert_eq!(cook.no_list(), Reaction::Nothing);
    });
}

/// The failure row's reasons end where the tap or the page change that follows them does.
#[test]
fn a_tap_on_the_page_takes_the_failure_row_away_and_says_so() {
    let mut cook = Cook::new(0);
    cook.tap(Held::Stale(1), at(0));
    assert_eq!(cook.expire(at(41)), Reaction::Open);
    with_book(1, |b| {
        let rows: Vec<_> = cook
            .look(Some(b), &ZONE, noon(0), None)
            .unwrap()
            .rows()
            .collect();
        // The ask went unanswered but the copy shows, so no row is raised; a refusal raises one.
        assert_eq!(cook.frame().failure(), None);
        cook.tap(Held::Nothing, at(50));
        let (act, _) = cook.outgoing().unwrap();
        cook.acted(
            Acted {
                seq: act.seq,
                result: ActResult::Home,
            },
            at(51),
        );
        assert_eq!(cook.frame().failure(), Some(Failure::Cookbook));
        assert_eq!(cook.open_list(list_of(&rows[1]).unwrap()), Reaction::Update);
        assert_eq!(cook.frame().failure(), None);
    });
}

#[test]
fn a_fresh_cookbook_after_a_failed_ask_shows_its_plan() {
    let mut cook = Cook::new(0);
    cook.tap(Held::Stale(1), at(0));
    assert_eq!(cook.expire(at(41)), Reaction::Open);
    with_book(1, |b| {
        let planned = |cook: &mut Cook| {
            cook.look(Some(b), &ZONE, noon(0), None)
                .unwrap()
                .plan
                .is_some()
        };
        assert!(!planned(&mut cook));
        assert_eq!(cook.cookbook(2, at(42).up), Reaction::Update);
        assert!(planned(&mut cook));
    });
}

#[test]
fn a_refusal_raises_a_failure_only_for_what_is_still_asked() {
    // A cookbook asked for quietly under an open page: its refusal shows.
    let mut cook = Cook::new(0);
    cook.tap(Held::Fresh(1), at(0));
    let (act, _) = cook.outgoing().unwrap();
    let refused = Acted {
        seq: act.seq,
        result: ActResult::Home,
    };
    assert_eq!(cook.acted(refused, at(1)), Reaction::Update);
    assert_eq!(cook.frame().failure(), Some(Failure::Cookbook));

    // After Close the same refusal raises nothing.
    let mut cook = Cook::new(0);
    cook.tap(Held::Fresh(1), at(0));
    let (act, _) = cook.outgoing().unwrap();
    cook.close();
    let refused = Acted {
        seq: act.seq,
        result: ActResult::Home,
    };
    assert_eq!(cook.acted(refused, at(1)), Reaction::Nothing);
    assert_eq!(cook.frame().failure(), None);

    // The first ask's refusal while a new tap waits behind it only asks again.
    let mut cook = Cook::new(0);
    cook.tap(Held::Fresh(1), at(0));
    let (first, _) = cook.outgoing().unwrap();
    cook.close();
    assert_eq!(cook.tap(Held::Nothing, at(1)), Reaction::Update);
    assert!(cook.outgoing().is_none());
    let refused = Acted {
        seq: first.seq,
        result: ActResult::Home,
    };
    assert_eq!(cook.acted(refused, at(2)), Reaction::Nothing);
    assert_eq!(cook.frame().failure(), None);
    assert!(cook.waiting());

    // After the button went away a refusal raises nothing either.
    let mut cook = Cook::new(0);
    cook.tap(Held::Nothing, at(0));
    let (act, _) = cook.outgoing().unwrap();
    cook.button_lost();
    let refused = Acted {
        seq: act.seq,
        result: ActResult::Home,
    };
    assert_eq!(cook.acted(refused, at(1)), Reaction::Nothing);
    assert_eq!(cook.frame().failure(), None);
}

#[test]
fn done_with_no_cookbook_to_show_is_a_failure() {
    let mut cook = Cook::new(0);
    cook.tap(Held::Nothing, at(0));
    let (act, _) = cook.outgoing().unwrap();
    let done = Acted {
        seq: act.seq,
        result: ActResult::Done,
    };
    assert_eq!(cook.acted(done, at(1)), Reaction::Update);
    assert!(!cook.waiting() && !cook.open());
    assert_eq!(cook.frame().failure(), Some(Failure::Cookbook));
}

#[test]
fn opening_from_a_stale_copy_clears_an_old_failure_row_unless_it_just_failed() {
    let mut cook = Cook::new(0);
    cook.tap(Held::Nothing, at(0));
    cook.expire(at(41));
    assert_eq!(cook.frame().failure(), Some(Failure::Cookbook));
    cook.tap(Held::Stale(1), at(50));
    assert_eq!(cook.frame().failure(), None);
    assert_eq!(cook.expire(at(91)), Reaction::Open);
    assert_eq!(cook.frame().failure(), None);
    // A stale copy opened because the ask was refused shows the row it just raised.
    let mut cook = Cook::new(0);
    cook.tap(Held::Stale(1), at(0));
    let (act, _) = cook.outgoing().unwrap();
    let refused = Acted {
        seq: act.seq,
        result: ActResult::Home,
    };
    assert_eq!(cook.acted(refused, at(1)), Reaction::Open);
    assert_eq!(cook.frame().failure(), Some(Failure::Cookbook));
}

#[test]
fn a_state_with_no_cook_button_closes_the_page_and_ends_a_wait() {
    let mut cook = Cook::new(0);
    cook.tap(Held::Fresh(1), at(0));
    assert_eq!(cook.button_lost(), Reaction::Closed);
    assert!(!cook.open());
    cook.tap(Held::Nothing, at(1));
    assert_eq!(cook.button_lost(), Reaction::Update);
    assert!(!cook.waiting());
    // A failure row goes with the button, whether or not a page was open.
    let mut cook = Cook::new(0);
    cook.tap(Held::Nothing, at(2));
    cook.expire(at(43));
    assert!(cook.frame().failure().is_some());
    assert_eq!(cook.button_lost(), Reaction::Update);
    assert_eq!(cook.frame().failure(), None);
    assert_eq!(cook.button_lost(), Reaction::Nothing);
}

#[test]
fn an_idle_page_closes_after_its_hour_and_a_touch_restarts_it() {
    let mut cook = Cook::new(0);
    cook.tap(Held::Fresh(1), at(0));
    let hour = ui::pages::IDLE_CLOSE.as_secs();
    cook.touched(at(100).up);
    assert_eq!(cook.idle(at(hour).up), Reaction::Nothing);
    assert_eq!(cook.idle(at(hour + 100).up), Reaction::Closed);
    assert!(!cook.open());
}

#[test]
fn the_earliest_reason_decides_how_long_the_loop_waits() {
    let s = Duration::from_secs;
    let w = |change, close, expiry, write| Waits {
        change,
        close,
        expiry,
        write,
    };
    // (what waits, the winner)
    for (waits, wake) in [
        (
            w(Some(s(5)), Some(s(9)), Some(s(7)), false),
            Some((Due::Change, s(5))),
        ),
        (
            w(Some(s(9)), Some(s(5)), Some(s(7)), false),
            Some((Due::Close, s(5))),
        ),
        (
            w(Some(s(9)), Some(s(8)), Some(s(7)), false),
            Some((Due::Expiry, s(7))),
        ),
        // A sector to write is due now, before anything else.
        (
            w(Some(s(0)), Some(s(0)), Some(s(0)), true),
            Some((Due::Write, s(0))),
        ),
        // A tie: an ask ending (it may open the page), then the close, then the change.
        (
            w(Some(s(5)), Some(s(5)), Some(s(5)), false),
            Some((Due::Expiry, s(5))),
        ),
        (
            w(Some(s(5)), Some(s(5)), None, false),
            Some((Due::Close, s(5))),
        ),
        (w(Some(s(5)), None, None, false), Some((Due::Change, s(5)))),
        (w(None, None, None, false), None),
    ] {
        assert_eq!(waits.soonest(), wake, "{waits:?}");
    }
}

#[test]
fn the_waits_follow_the_open_page_and_the_pending_asks() {
    let mut cook = Cook::new(0);
    assert_eq!(cook.waits(None, at(0), false), Waits::default());
    cook.tap(Held::Fresh(1), at(10));
    let waits = cook.waits(Some(Duration::from_secs(30)), at(15), false);
    assert_eq!(waits.expiry, Some(Duration::from_secs(35)));
    assert_eq!(
        waits.close,
        Some(ui::pages::IDLE_CLOSE - Duration::from_secs(5))
    );
    assert_eq!(waits.change, Some(Duration::from_secs(30)));
    // An ask past its time is due now.
    assert_eq!(
        cook.waits(None, at(100), false).expiry,
        Some(Duration::ZERO)
    );
}

#[test]
fn only_a_newer_cookbook_waits_for_a_touched_page_to_close() {
    // (what the page said, open, same rev, fate)
    for (reaction, open, same, want) in [
        // A resend of the copy held holds nothing up.
        (Reaction::Nothing, true, true, Fate::Drop),
        (Reaction::Nothing, false, true, Fate::Drop),
        // A newer one waits for a touched page, and replaces the copy of a closed one.
        (Reaction::Nothing, true, false, Fate::Wait),
        (Reaction::Nothing, false, false, Fate::Keep),
        // An untouched page draws it again, and a waiting switch opens on it.
        (Reaction::Update, true, false, Fate::Keep),
        (Reaction::Open, false, false, Fate::Keep),
        (Reaction::Open, false, true, Fate::Keep),
    ] {
        assert_eq!(
            fate(reaction, open, same),
            want,
            "{reaction:?} {open} {same}"
        );
    }
}

const SOUP: RecipeId = RecipeId([1; 16]);

/// A cook with the picker open on a held cookbook.
fn in_picker() -> Cook {
    let mut cook = Cook::new(0);
    cook.tap(Held::Fresh(1), at(0));
    cook.outgoing().unwrap();
    cook
}

#[test]
fn a_recipe_in_memory_opens_at_once_and_asks_quietly_for_a_fresh_one() {
    let mut cook = in_picker();
    assert_eq!(cook.tap_recipe(SOUP, Held::Fresh(4), at(1)), Reaction::Open);
    assert!(cook.recipe_open() && !cook.picker_open() && cook.open() && !cook.waiting());
    let (act, ends) = cook.outgoing().unwrap();
    assert_eq!(
        act.action,
        Action::Recipe {
            id: SOUP,
            held: Some(4)
        }
    );
    assert_eq!(ends, at(41).steady);
    // The same copy changes nothing; a newer one draws again.
    assert_eq!(cook.recipe(SOUP, 4, at(2).up), Reaction::Nothing);
    assert_eq!(cook.recipe(SOUP, 5, at(2).up), Reaction::Update);
}

#[test]
fn no_recipe_waits_for_the_bulk_and_opens_on_it() {
    let mut cook = in_picker();
    assert_eq!(
        cook.tap_recipe(SOUP, Held::Nothing, at(1)),
        Reaction::Update
    );
    assert!(cook.waiting() && cook.picker_open());
    let (act, _) = cook.outgoing().unwrap();
    assert_eq!(
        act.action,
        Action::Recipe {
            id: SOUP,
            held: None
        }
    );
    // A recipe of another id is not the one waited on.
    assert_eq!(
        cook.recipe(RecipeId([2; 16]), 1, at(2).up),
        Reaction::Nothing
    );
    assert_eq!(cook.recipe(SOUP, 1, at(2).up), Reaction::Open);
    assert!(cook.recipe_open() && !cook.waiting());
    let done = Acted {
        seq: act.seq,
        result: ActResult::Done,
    };
    assert_eq!(cook.acted(done, at(3)), Reaction::Nothing);
}

#[test]
fn a_late_recipe_answer_changes_nothing() {
    for ending in ["a reason", "silence", "back"] {
        let mut cook = in_picker();
        cook.tap_recipe(SOUP, Held::Nothing, at(1));
        let (act, _) = cook.outgoing().unwrap();
        match ending {
            "a reason" => {
                let no = Acted {
                    seq: act.seq,
                    result: ActResult::Home,
                };
                assert_eq!(cook.acted(no, at(2)), Reaction::Update, "{ending}");
                assert_eq!(cook.frame().failure(), Some(Failure::Recipe), "{ending}");
            }
            "silence" => assert_eq!(cook.expire(at(42)), Reaction::Update, "{ending}"),
            // The page moved on by itself: the switch no longer opens.
            _ => assert_eq!(cook.close(), Reaction::Closed, "{ending}"),
        }
        assert!(!cook.waiting() && !cook.recipe_open(), "{ending}");
        assert_eq!(
            cook.recipe(SOUP, 1, at(50).up),
            Reaction::Nothing,
            "{ending}"
        );
        assert!(!cook.recipe_open(), "{ending}");
    }
}

#[test]
fn a_touched_recipe_page_keeps_its_copy_until_it_closes() {
    let mut cook = in_picker();
    cook.tap_recipe(SOUP, Held::Fresh(4), at(1));
    // The page is the recipe's: a newer copy of it draws, one of another recipe is stored.
    assert_eq!(
        cook.recipe(RecipeId([2; 16]), 1, at(2).up),
        Reaction::Nothing
    );
    cook.touched(at(3).up);
    let reaction = cook.recipe(SOUP, 5, at(4).up);
    assert_eq!(reaction, Reaction::Nothing);
    assert_eq!(fate(reaction, cook.recipe_open(), false), Fate::Wait);
    // Back to the picker: the page is not the recipe's, so the copy replaces memory.
    assert_eq!(cook.back_to_picker(Some(1), at(5).up), Reaction::Open);
    assert_eq!(fate(reaction, cook.recipe_open(), false), Fate::Keep);
}

#[test]
fn a_cached_recipe_opens_with_the_link_down_and_its_silence_changes_nothing() {
    let mut cook = in_picker();
    assert_eq!(cook.tap_recipe(SOUP, Held::Fresh(4), at(1)), Reaction::Open);
    cook.outgoing().unwrap();
    // The ask goes unanswered: the copy held is all there is, so the page stays as it is.
    assert_eq!(cook.expire(at(42)), Reaction::Nothing);
    assert!(cook.recipe_open());
    assert_eq!(cook.frame().failure(), None);
}

#[test]
fn back_goes_to_the_picker_and_close_to_the_dashboard_and_a_page_that_idled_out_is_kept() {
    let mut cook = in_picker();
    cook.tap_recipe(SOUP, Held::Fresh(4), at(1));
    assert_eq!(cook.back_to_picker(Some(1), at(2).up), Reaction::Open);
    assert!(cook.picker_open());
    assert_eq!(cook.back_to_picker(Some(1), at(2).up), Reaction::Nothing);
    cook.tap_recipe(SOUP, Held::Fresh(4), at(3));
    assert_eq!(cook.close(), Reaction::Closed);
    assert!(!cook.open() && cook.kept().is_none());
    // Idle: the recipe is kept, and Cook goes back to it.
    cook.tap_recipe(SOUP, Held::Fresh(4), at(4));
    let hour = ui::pages::IDLE_CLOSE.as_secs();
    assert_eq!(cook.idle(at(4 + hour).up), Reaction::Closed);
    assert_eq!(cook.kept(), Some(SOUP));
    assert_eq!(
        cook.tap_recipe(SOUP, Held::Fresh(4), at(hour + 5)),
        Reaction::Open
    );
    assert!(cook.recipe_open() && cook.kept().is_none());
}

#[test]
fn a_row_opens_a_list_a_recipe_or_nothing() {
    use ui::cook::{Opens, opens};
    use ui::picker::Scope;
    with_book(1, |b| {
        let rows: Vec<_> = ui::picker::view(
            Some(b),
            &ZONE,
            noon(0),
            None,
            Scope::Home,
            0,
            ui::picker::Room::E1003,
        )
        .unwrap()
        .rows()
        .collect();
        assert_eq!(opens(&rows[1]), Some(Opens::List(Scope::Category(1))));
        assert_eq!(
            opens(&Row::Recipe(RECIPES[1])),
            Some(Opens::Recipe(RecipeId([2; 16])))
        );
    });
}

#[test]
fn a_waiting_recipe_tap_leaves_the_pickers_cookbook_alone() {
    let mut cook = in_picker();
    cook.touched(at(1).up);
    cook.tap_recipe(SOUP, Held::Nothing, at(2));
    assert!(cook.waiting() && cook.picker_open());
    // A newer cookbook for the touched picker waits (the caller sends it to the cache).
    let reaction = cook.cookbook(2, at(3).up);
    assert_eq!(reaction, Reaction::Nothing);
    assert_eq!(fate(reaction, cook.picker_open(), false), Fate::Wait);
    // The recipe's arrival still opens the page.
    assert_eq!(cook.recipe(SOUP, 1, at(4).up), Reaction::Open);
}

#[test]
fn a_recipe_of_another_id_is_for_the_cache_and_never_blocks_intake() {
    let mut cook = in_picker();
    cook.tap_recipe(SOUP, Held::Fresh(4), at(1));
    let other = cook.recipe(RecipeId([9; 16]), 1, at(2).up);
    assert_eq!(other, Reaction::Nothing);
    assert_eq!(fate(other, cook.recipe_open(), false), Fate::Wait);
    // The next message is taken at once: a cookbook is not held up by it.
    let book = cook.cookbook(2, at(3).up);
    assert_eq!(fate(book, cook.picker_open(), false), Fate::Keep);
}

#[test]
fn a_cookbook_that_came_while_a_recipe_was_open_shows_its_plan_on_going_back() {
    let mut cook = Cook::new(0);
    // Opened from a stale copy with no plan.
    cook.tap(Held::Stale(1), at(0));
    let (act, _) = cook.outgoing().unwrap();
    cook.acted(
        Acted {
            seq: act.seq,
            result: ActResult::Home,
        },
        at(1),
    );
    assert!(cook.picker_open());
    cook.tap_recipe(SOUP, Held::Fresh(4), at(2));
    cook.cookbook(2, at(3).up);
    cook.back_to_picker(Some(2), at(4).up);
    with_book(2, |b| {
        let look = cook
            .look(Some(b), &ZONE, noon(0), None)
            .expect("a cookbook shows");
        assert!(look.plan.is_some());
    });
}

#[test]
fn the_cache_is_read_back_only_when_nothing_is_open_for_it_or_waiting_to_be_written() {
    use ui::cook::{Newer, Reload};
    let other = RecipeId([9; 16]);
    let mut newer = Newer {
        book: true,
        recipe: Some(other),
        want: Some(SOUP),
    };
    assert!(newer.due(false, true));
    // A write open, a message waiting, or memory newer than the cache's: nothing is read.
    assert_eq!(newer.next(false, false, None, true), None);
    // The picker shows the cookbook, the recipe page shows a recipe: neither is replaced.
    assert_eq!(newer.next(true, true, Some(SOUP), false), None);
    // The wanted one was consumed above (the page open): a fresh set shows the order.
    let mut newer = Newer {
        book: true,
        recipe: Some(other),
        want: Some(SOUP),
    };
    assert_eq!(
        newer.next(false, false, None, false),
        Some(Reload::Cookbook)
    );
    assert_eq!(
        newer.next(false, false, None, false),
        Some(Reload::Recipe(other))
    );
    assert_eq!(
        newer.next(false, false, None, false),
        Some(Reload::Recipe(SOUP))
    );
    assert_eq!(newer.next(false, false, None, false), None);
    assert!(!newer.due(false, false));
    // A wanted recipe memory already holds is not read.
    let mut newer = Newer {
        want: Some(SOUP),
        ..Newer::default()
    };
    assert_eq!(newer.next(false, false, Some(SOUP), false), None);
}
