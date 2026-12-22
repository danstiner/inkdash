//! Building the weather view, writing its numbers into a buffer with room, and keeping them
//! in the widget, building the calendar's lists and their wake-up, and keeping the lists in
//! the calendar widgets, allocate nothing.
//!
//! The count is per thread, so a neighbouring test or the harness is not counted.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::fmt::Write;

use protocol::calendar::{Calendar, DAYS_MAX, Event, Events, When};
use protocol::cooking::List;
use protocol::weather::{Condition, Day, Forecast, Reading};
use protocol::{DashState, Date, Kitchen, Locale, TimeZone, Timer, TimerState, UtcSeconds};
use ui::calendar::{Line, changes_at};
use ui::weather::view;
use ui::weather_widget::Shown;

thread_local! {
    // A `const` `Cell` needs no registration and no destructor, so reading it allocates nothing.
    static CALLS: Cell<usize> = const { Cell::new(0) };
}

fn calls() -> usize {
    CALLS.try_with(Cell::get).unwrap_or(0)
}

fn count() {
    let _ = CALLS.try_with(|c| c.set(c.get() + 1));
}

struct Counting;

// SAFETY: every method forwards to `System` with the same arguments, so `System`'s
// guarantees hold unchanged; the only addition is a counter bump.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count();
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        count();
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

#[test]
fn the_weather_view_allocates_nothing() {
    let day = |condition, high, low| Day {
        condition,
        high,
        low,
    };
    let date = Date(20_800);
    let now = UtcSeconds(i64::from(date.0) * 86_400 + 12 * 3600);
    let forecast = Forecast {
        date,
        days: [
            day(Some(Condition::Sunny), Some(-3), Some(-12)),
            day(None, Some(7), None),
            day(Some(Condition::Sunny), Some(10), Some(1)),
            Day::EMPTY,
        ],
        current: Some(Reading {
            degrees: 23,
            observed: now,
        }),
    };
    let tz = TimeZone {
        offset_s: 0,
        next: None,
    };
    let mut out = String::with_capacity(256);

    let before = calls();
    let shown = view(&forecast, Some(&Locale::FALLBACK), &tz, now).unwrap();
    let current = shown.today.current.unwrap();
    write!(out, "{current}{}{}", shown.today.high, shown.today.low).unwrap();
    for row in shown.rows.iter().flatten() {
        write!(out, "{}{}", row.high, row.low).unwrap();
    }
    assert_eq!(calls(), before);
    assert_eq!(out, "23°\u{2212}3°\u{2212}12°7°\u{2014}10°1°");
}

#[test]
fn the_weather_widget_keeps_a_view_without_allocating() {
    let day = |high, low| Day {
        condition: Some(Condition::Rainy),
        high: Some(high),
        low: Some(low),
    };
    let reading = |degrees| {
        Some(Reading {
            degrees,
            observed: UtcSeconds(i64::from(20_800) * 86_400 + 12 * 3600),
        })
    };
    let forecast = |degrees, high| Forecast {
        date: Date(20_800),
        days: [day(high, -2), day(11, -12), day(7, 1), day(104, 86)],
        current: reading(degrees),
    };
    let tz = TimeZone {
        offset_s: 0,
        next: None,
    };
    let now = UtcSeconds(i64::from(20_800) * 86_400 + 12 * 3600);
    let locale = Locale::FALLBACK;
    let (first, same, other) = (forecast(23, 9), forecast(23, 9), forecast(-4, 10));
    let mut shown = Shown::new();

    // A first look keeps its texts in the room made at start, so even it needs no more.
    let v = view(&first, Some(&locale), &tz, now).unwrap();
    let before = calls();
    assert!(shown.update(Some(&v)));
    assert_eq!(calls(), before);

    // The same texts again, and a look where only numbers changed.
    let v = view(&same, Some(&locale), &tz, now).unwrap();
    let before = calls();
    assert!(!shown.update(Some(&v)));
    assert_eq!(calls(), before);
    let v = view(&other, Some(&locale), &tz, now).unwrap();
    let before = calls();
    assert!(shown.update(Some(&v)));
    assert_eq!(calls(), before);
}

#[test]
fn the_calendar_lists_and_their_wake_up_allocate_nothing() {
    let day = Date(20_800);
    let at = |hour: i64| UtcSeconds(i64::from(day.0) * 86_400 + hour * 3600);
    let timed = |start, minutes| Event {
        when: When::Timed {
            start,
            duration_min: minutes,
        },
        tentative: false,
        title: "Event",
    };
    // Too many for the rows, so the lists drop ended events and end with a count.
    let list: Vec<Event> = (0..40).map(|n| timed(at(0) + n * 1800, 20)).collect();
    let tomorrow = Event {
        when: When::AllDay {
            date: day.saturating_add(1),
            days: 1,
        },
        tentative: true,
        title: "",
    };
    // The wire's order: the all-day event first.
    let list = [&[tomorrow][..], &list[..]].concat();
    let zone = TimeZone {
        offset_s: 5 * 3600 + 1800,
        next: None,
    };
    let mut calendar = Calendar {
        date: day,
        days: 2,
        event_counts: [0; DAYS_MAX],
        events: Events::from(&list[..]),
    };
    for i in 0..2 {
        calendar.event_counts[i] = calendar.day_events(i, zone).count() as u16;
    }
    let mut out = String::with_capacity(4096);

    let before = calls();
    for rows in [6, 13] {
        for hour in [1, 12, 22] {
            let now = at(hour);
            let v = ui::calendar::view(Some(&calendar), &zone, now, None, rows, 5).unwrap();
            for line in v
                .today
                .lines()
                .chain(v.tomorrow.iter().flat_map(|l| l.lines()))
            {
                if let Line::More(more) = line {
                    write!(out, "{more}").unwrap();
                }
            }
            changes_at(Some(&calendar), &zone, now, rows).unwrap();
        }
    }
    assert_eq!(calls(), before);
    assert!(out.contains("more"));
}

/// The sample home with `calendar` in Middle 1 and Bottom 2.
fn state_of<'a>(
    sample: &DashState<'static>,
    calendar: protocol::calendar::Calendar<'a>,
) -> DashState<'a> {
    use protocol::{Slot, Widget, overview};
    DashState {
        context: sample.context,
        layout: sample.layout,
        slots: vec![
            Slot {
                id: overview::MIDDLE_1,
                widget: Widget::Calendar(calendar),
            },
            Slot {
                id: overview::BOTTOM_2,
                widget: Widget::Calendar(calendar),
            },
        ]
        .into(),
        locale: sample.locale,
        kitchen: None,
    }
}

#[test]
fn the_calendar_widget_keeps_every_state_without_allocating() {
    use protocol::UtcMillis;
    use ui::calendar_widget::{Rows, Shown as Calendars};
    use ui::dashboard::{Seen, sample_state};
    use ui::slots::Layout;

    let sample = sample_state();
    let day = Date(20_800);
    let at = |date: Date, hour: i64| UtcSeconds(i64::from(date.0) * 86_400 + hour * 3600);
    let timed = |start, minutes, tentative| Event {
        when: When::Timed {
            start,
            duration_min: minutes,
        },
        tentative,
        title: "A title that fills most of a row",
    };
    // Enough for the middle slot to end in a count, and the bottom slot's two rows too.
    let busy: Vec<Event> = (0..20)
        .map(|n| timed(at(day, 0) + n * 3600 / 2, 20, n % 3 == 0))
        .collect();
    let mut calendar = Calendar {
        date: day,
        days: 2,
        event_counts: [0; DAYS_MAX],
        events: Events::from(&busy[..]),
    };
    calendar.event_counts[0] = busy.len() as u16;
    // Days with nothing: each shows one of the quotes.
    let quiet = |date| Calendar {
        date,
        days: 1,
        event_counts: [0; DAYS_MAX],
        events: Events::from(&[][..]),
    };
    let mut shown = Calendars::with_rows(
        Rows {
            middle: 13,
            bottom: 2,
            quote_rows: 5,
        },
        None,
    );
    // Ten pixels for each character.
    let chars = |text: &str| 10.0 * text.chars().count() as f32;
    let mut look = |state: &DashState<'_>, now: UtcSeconds| {
        let seen = Seen {
            state: Some(state),
            now: Some(UtcMillis(now.0 * 1000)),
            offline: false,
            updating: false,
            battery: None,
        };
        shown.update(&seen, &Layout::of(Some(state)), &chars)
    };

    // The first look measures the time column, as it does for a locale not seen
    // before, and keeps every text in the room made at start. A 24-hour locale measures it again.
    let busy_state = state_of(&sample, calendar);
    let mut other = state_of(&sample, calendar);
    other.locale = Some(Locale::FALLBACK);
    let before = calls();
    assert!(look(&busy_state, at(day, 1)));
    assert_eq!(calls(), before);
    let before = calls();
    assert!(look(&other, at(day, 1)));
    assert_eq!(calls(), before);
    assert!(look(&busy_state, at(day, 1)));

    // Every state is made before the count, which is of showing them.
    let quiet_states: Vec<_> = (0..8)
        .map(|n| (Date(day.0 + n), state_of(&sample, quiet(Date(day.0 + n)))))
        .collect();
    let before = calls();
    for hour in [1, 9, 12, 13, 22] {
        look(&busy_state, at(day, hour));
    }
    for (date, state) in &quiet_states {
        look(state, at(*date, 12));
    }
    assert_eq!(calls(), before);
}

#[test]
fn a_tap_an_answer_and_a_tick_allocate_nothing() {
    use protocol::{ActResult, Acted, Action};
    use ui::actions::{Actions, Mark};

    let now = std::time::Instant::now();
    let mut actions = Actions::new(0);
    let before = calls();
    for round in 0..40u16 {
        let action = Action::Pause { id: round % 3 };
        let seq = actions.tap(action, Some(Mark(1)), now).unwrap();
        actions.take_unsent().unwrap();
        actions.expires_at().unwrap();
        actions.marked(Mark(1));
        if round % 2 == 0 {
            actions
                .acted(Acted {
                    seq,
                    result: ActResult::Done,
                })
                .unwrap();
        } else {
            actions
                .tick(now + std::time::Duration::from_secs(60))
                .unwrap();
        }
    }
    assert_eq!(calls(), before);
}

#[test]
fn a_second_look_at_a_cooking_page_allocates_nothing() {
    use protocol::cooking::RecipeId;
    use std::time::{Duration, Instant};
    use ui::actions::Actions;
    use ui::cooking::{Held, Settled, Target, Time, View};
    use ui::pages::{IDLE_CLOSE, Pages};

    let mut view = View::new();
    let mut actions = Actions::new(0);
    let mut pages = Pages::new(IDLE_CLOSE);
    let at = Time {
        steady: Instant::now(),
        up: Duration::from_secs(1),
    };
    let id = Target::Recipe(RecipeId([3; 16]));

    let before = calls();
    // From the cache: the page opens, a fresh copy arrives, the page closes.
    view.tap(id, Held::Fresh(1), &mut actions, &mut pages, at);
    view.arrived(id, 2, &mut pages, at.up);
    view.close(&mut pages);
    // Waiting, then silence: every ask ends, and the cookbook's lets go.
    view.tap(Target::Picker, Held::Nothing, &mut actions, &mut pages, at);
    let mut let_go = false;
    while let Some(ended) = actions.tick(at.steady + Duration::from_secs(41)) {
        let_go |= view.ended(ended, &mut actions, &mut pages, at) == Settled::LetGo;
    }
    assert!(let_go);
    assert_eq!(calls(), before);
}

#[test]
fn the_cooking_frame_allocates_nothing_on_a_second_look() {
    use protocol::{ActResult, Action};
    use render::{E1003, Surface};
    use ui::actions::{End, Ended};
    use ui::cooking_frame::{Failure, Frame, show_clock};
    use ui::dashboard::ClockText;

    ui::fonts::install().unwrap();
    let (_surface, app) = Surface::new(E1003, ui::app);
    let ended = Ended {
        action: Action::Pause { id: 2 },
        mark: None,
        end: End::Answered(ActResult::Home),
    };
    let clock = ClockText {
        hours: "9".into(),
        separator: ":".into(),
        minutes: "41".into(),
        widest_hours: "10".into(),
        widest_minutes: "08".into(),
        weekday: "Thursday".into(),
        date: "1 January".into(),
        ..Default::default()
    };
    let mut frame = Frame::new();
    frame.raise(Failure::raised(&ended, false).unwrap());
    // The first look sets Slint's texts; the second sets nothing.
    frame.apply(&app, None, false);
    show_clock(&app, &clock);

    let before = calls();
    for _ in 0..2 {
        frame.apply(&app, None, false);
        show_clock(&app, &clock);
        assert_eq!(frame.words(None), "Timer failed");
    }
    assert_eq!(calls(), before);
    assert!(frame.clear());
    assert_eq!(frame.words(None), "");
}

#[test]
fn the_picker_page_allocates_nothing_on_a_second_look() {
    use protocol::cooking::{Category, Cookbook, Day, Entry, Planned, RecipeId};
    use render::{E1003, Surface};
    use ui::picker::{Room, Scope, view};
    use ui::picker_page::Shown;

    ui::fonts::install().unwrap();
    let (_surface, app) = Surface::new(E1003, ui::app);
    let id = |n: u8| RecipeId([n; 16]);
    let meals = [Planned {
        id: id(1),
        name: "Soup",
    }];
    let days = [
        Day {
            meals: meals.as_slice().into(),
            more: 2,
        },
        Day {
            meals: [].as_slice().into(),
            more: 0,
        },
    ];
    let categories = ["Mains", "Soups"].map(Category);
    let recipes = [Entry {
        id: id(2),
        name: "Stew",
        categories: 1,
    }];
    let book = Cookbook {
        date: Date(20_000),
        rev: 1,
        partial: true,
        planned: days.as_slice().into(),
        categories: categories.as_slice().into(),
        more_categories: 0,
        recipes: recipes.as_slice().into(),
        more: 0,
    };
    let zone = TimeZone {
        offset_s: 0,
        next: None,
    };
    let now = UtcSeconds(20_000 * 86_400 + 12 * 3600);
    let mut shown = Shown::new();
    let said = view(Some(&book), &zone, now, None, Scope::Home, 0, Room::E1003);
    // The first look sets Slint's texts; the second sets nothing.
    shown.apply(&app, said.as_ref());

    let before = calls();
    for _ in 0..2 {
        let said = view(Some(&book), &zone, now, None, Scope::Home, 0, Room::E1003);
        shown.apply(&app, said.as_ref());
    }
    assert_eq!(calls(), before);
}

#[test]
#[cfg(feature = "gallery")]
fn a_turn_onto_the_gallery_s_picker_allocates_nothing_once_it_has_been_shown() {
    use render::{E1003, Surface};
    use ui::View;

    ui::fonts::install().unwrap();
    let (_surface, app) = Surface::new(E1003, ui::app);
    // The first turn builds the sample's models; the next finds the same page.
    ui::gallery::show(&app, View::Picker);
    let before = calls();
    for _ in 0..2 {
        ui::gallery::show(&app, View::Picker);
    }
    assert_eq!(calls(), before);
    // A second app on the thread is given the kept models, and then the same.
    let (_other_surface, other) = Surface::new(E1003, ui::app);
    ui::gallery::show(&other, View::Picker);
    let before = calls();
    ui::gallery::show(&other, View::Picker);
    assert_eq!(calls(), before);
}

#[test]
fn opening_a_recipe_and_reading_its_pages_allocates_nothing() {
    use protocol::cooking::{Durations, Ingredient, List, Recipe, RecipeId, Step};
    use protocol::{Read, ToDevice, decode, encode};
    use ui::recipe::{Layout as Pages, Ticks};

    let ingredients = [Ingredient {
        heading: false,
        quantity: "2½ cups",
        text: "plain flour, sifted",
    }; 40];
    let steps = [Step {
        heading: false,
        continues: false,
        text: "Bring a large pot of salted water to the boil.",
        durations: Durations::new(&[480, 900]).unwrap(),
    }; 48];
    let sent = ToDevice::Recipe(Recipe {
        id: RecipeId([3; 16]),
        rev: 9,
        name: "Pasta",
        meta: "Serves 4",
        photo: None,
        ingredients: List::from(&ingredients[..]),
        steps: List::from(&steps[..]),
        more: 0,
    });
    // The recipe is read in place from its bytes, as the device reads it.
    let bytes = encode(&sent);
    let Ok(Read::Message(ToDevice::Recipe(recipe))) = decode::<ToDevice>(&bytes) else {
        panic!("the recipe reads back");
    };
    let mut pages = Pages::new();
    let before = calls();
    for _ in 0..2 {
        pages.open(&recipe, |_| 2, |_| 5, |_| 150);
        let mut seen = 0;
        for page in 0..pages.ingredients.pages() {
            let ticks = pages.toggle_tick(&recipe, Ticks::NONE, 1);
            seen += pages
                .ingredients_on(&recipe, page, ticks)
                .filter(|r| r.ticked || !r.text.is_empty())
                .count();
        }
        for page in 0..pages.steps.pages() {
            seen += pages
                .steps_on(&recipe, page)
                .map(|s| s.chips.as_slice().len())
                .sum::<usize>();
        }
        assert!(seen > 0);
    }
    assert_eq!(calls(), before);
}

#[test]
fn the_timers_view_and_their_wake_up_allocate_nothing() {
    let now = UtcSeconds(1_000_000);
    let timer = |id, place, state| Timer {
        id,
        place,
        key: 1,
        step: 2,
        state,
    };
    let timers = [
        timer(1, 0, TimerState::Running { ends: now + 700 }),
        timer(2, 1, TimerState::Paused { left_s: 5500 }),
        timer(3, 3, TimerState::Running { ends: now + 40_000 }),
    ];
    let kitchen = Kitchen {
        timers: List::from(&timers[..]),
    };
    let mut out = String::with_capacity(256);

    let before = calls();
    for at in [now, now + 300, now + 800] {
        for place in ui::timers::view(Some(&kitchen), at, None).iter().flatten() {
            write!(out, "{}{}", place.label, place.left).unwrap();
        }
        for open in [true, false] {
            ui::timers::changes_at(Some(&kitchen), at, open).unwrap();
        }
    }
    assert_eq!(calls(), before);
    assert!(out.contains("12 min") && out.contains("Done") && out.contains("1 hr 32 min"));
}

#[test]
fn a_cook_tap_its_answer_a_look_and_a_turn_allocate_nothing() {
    use protocol::cooking::{Category, Cookbook, RecipeId};
    use protocol::{ActResult, Acted};
    use std::time::{Duration, Instant};
    use ui::cook::Cook;
    use ui::cooking::{Held, Time};

    let book = Cookbook {
        date: Date(20_454),
        rev: 1,
        partial: false,
        planned: [].as_slice().into(),
        categories: [Category("Soups")].as_slice().into(),
        more_categories: 0,
        recipes: [].as_slice().into(),
        more: 0,
    };
    let zone = TimeZone {
        offset_s: 0,
        next: None,
    };
    let noon = UtcSeconds(20_454 * 86_400 + 43_200);
    let base = Instant::now();
    let at = |s| Time {
        steady: base + Duration::from_secs(s),
        up: Duration::from_secs(s),
    };
    let mut cook = Cook::new(0);
    let before = calls();
    for round in 0..20u64 {
        cook.tap(
            if round % 2 == 0 {
                Held::Nothing
            } else {
                Held::Fresh(1)
            },
            at(round),
        );
        let (act, _) = cook.outgoing().unwrap();
        cook.cookbook(1, at(round).up);
        cook.acted(
            Acted {
                seq: act.seq,
                result: ActResult::Done,
            },
            at(round),
        );
        let look = cook.look(Some(&book), &zone, noon, None).unwrap();
        cook.turn(&look, true);
        cook.waits(None, at(round), false).soonest();
        // A recipe from a row, its arrival and a fresh one, Back, then Close.
        let id = RecipeId([3; 16]);
        cook.tap_recipe(id, Held::Nothing, at(round));
        let (act, _) = cook.outgoing().unwrap();
        cook.recipe(id, 2, at(round).up);
        cook.recipe(id, 3, at(round).up);
        cook.acted(
            Acted {
                seq: act.seq,
                result: ActResult::Done,
            },
            at(round),
        );
        cook.back_to_picker(Some(1), at(round).up);
        cook.close();
    }
    assert_eq!(calls(), before);
}

// The production app keeps both views built; the gallery's app, which a workspace build gives
// `ui`, holds its views under `if`s. CI runs this file for `ui` alone as well.
#[cfg(not(feature = "gallery"))]
#[test]
fn switching_between_the_dashboard_the_picker_and_the_recipe_builds_no_tree() {
    use render::{E1003, Surface};
    use slint::ComponentHandle;
    use slint::platform::WindowEvent;
    use ui::View;

    ui::fonts::install().unwrap();
    let (_surface, app) = Surface::new(E1003, ui::app);
    // An event makes Slint build what a view holds under its `if`s, so it is the way to tell a
    // kept tree from a rebuilt one. Its own cost is the same with or without a switch.
    let moved = |app: &ui::App| {
        app.window().dispatch_event(WindowEvent::PointerMoved {
            position: slint::LogicalPosition::new(-1.0, -1.0),
        });
    };
    let round = |app: &ui::App| {
        for view in [View::Picker, View::Recipe, View::Picker, View::Dashboard] {
            app.set_view(view);
            moved(app);
        }
    };
    round(&app);
    let before = calls();
    for view in [
        View::Picker,
        View::Recipe,
        View::Picker,
        View::Dashboard,
        View::Recipe,
        View::Dashboard,
    ] {
        app.set_view(view);
    }
    assert_eq!(calls(), before, "a switch allocates");
    // What the events cost on their own varies from machine to machine, so it is measured: the
    // same events with no switch between them. A rebuilt tree costs hundreds more.
    let before = calls();
    moved(&app);
    moved(&app);
    let events = calls() - before;
    let before = calls();
    round(&app);
    let switched = calls() - before;
    assert!(
        switched < events + 100,
        "a switch builds a tree: {switched} allocations against {events} for the events alone"
    );
}

#[test]
fn the_recipe_page_allocates_nothing_on_a_second_look_a_tick_or_a_turn_to_the_same_words() {
    use protocol::cooking::{Durations, Ingredient, List, Recipe, RecipeId, Step};
    use render::{E1003, Surface};
    use ui::recipe_page::{Column, Page};

    ui::fonts::install().unwrap();
    let (_surface, app) = Surface::new(E1003, ui::app);
    // Every row says the same, so a turn changes only which rows they are.
    let ingredients = [Ingredient {
        heading: false,
        quantity: "1 cup",
        text: "flour",
    }; 40];
    let steps = [Step {
        heading: false,
        continues: false,
        text: "Stir the pot until it is smooth and then taste it, and stir it again.",
        durations: Durations::new(&[300]).unwrap(),
    }; 48];
    let recipe = Recipe {
        id: RecipeId([4; 16]),
        rev: 1,
        name: "Soup",
        meta: "Serves 2",
        photo: None,
        ingredients: List::from(&ingredients[..]),
        steps: List::from(&steps[..]),
        more: 0,
    };
    let mut page = Page::new();
    page.open(&app, &recipe, None);
    // The first look sets Slint's texts; the next ones set nothing.
    page.apply(&app, Some(&recipe), None);

    // Opening measures every text through Slint's own layout, which is nearly all of its
    // allocations (about 4,700 here); a ceiling catches a copy of ours growing with the recipe.
    let before = calls();
    page.open(&app, &recipe, None);
    assert!(calls() - before < 6_000, "open made {}", calls() - before);

    let before = calls();
    let mut marks = [0usize; 5];
    page.apply(&app, Some(&recipe), None);
    marks[0] = calls() - before;
    assert!(page.tick(&recipe, 3));
    page.apply(&app, Some(&recipe), None);
    marks[1] = calls() - before;
    assert!(page.tick(&recipe, 3));
    page.apply(&app, Some(&recipe), None);
    marks[2] = calls() - before;
    assert!(page.turn(Column::Ingredients, true));
    page.apply(&app, Some(&recipe), None);
    marks[3] = calls() - before;
    assert!(page.turn(Column::Ingredients, false));
    page.apply(&app, Some(&recipe), None);
    marks[4] = calls() - before;
    assert_eq!(marks[..5], [0; 5]);
}
