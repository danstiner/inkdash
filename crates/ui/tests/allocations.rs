//! Building the weather view, writing its numbers into a buffer with room, and keeping them
//! in the widget, building the calendar's lists and their wake-up, keeping the lists in the
//! calendar widgets, and building the timers' places and their wake-up, allocate nothing.
//!
//! The count is per thread, so a neighbouring test or the harness is not counted.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::fmt::Write;

use protocol::calendar::{Calendar, DAYS_MAX, Event, Events, When};
use protocol::weather::{Condition, Day, Forecast, Reading};
use protocol::{DashState, Date, Locale, TimeZone, Timer, TimerState, Timers, UtcSeconds};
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

/// A calendar of `days` days from `date`, with the counts its events give in `zone`.
fn calendar<'a>(date: Date, days: u8, zone: TimeZone, events: &'a [Event<'a>]) -> Calendar<'a> {
    let mut calendar = Calendar {
        date,
        days,
        event_counts: [0; DAYS_MAX],
        events: Events::from(events),
    };
    for i in 0..usize::from(days) {
        calendar.event_counts[i] = calendar.day_events(i, zone).count() as u16;
    }
    calendar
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
    let calendar = calendar(day, 2, zone, &list);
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
        timers: None,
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
fn the_calendar_page_keeps_its_texts_and_looks_again_without_allocating() {
    use ui::calendar_page::{self, Page};
    use ui::calendar_screen::Shown;

    let day = Date(20_808);
    let at = |hour: i64| UtcSeconds(i64::from(day.0) * 86_400 + hour * 3600);
    let timed = |hour, minutes| Event {
        when: When::Timed {
            start: at(hour),
            duration_min: minutes,
        },
        tentative: false,
        title: "A meeting",
    };
    let all_day = |n: i32, title| Event {
        when: When::AllDay {
            date: day.saturating_add(i64::from(n)),
            days: 1,
        },
        tentative: n == 1,
        title,
    };
    // Three all-day events on the first day make a count; the timed ones widen the hours.
    let list = [
        all_day(0, "One"),
        all_day(0, "Three"),
        all_day(0, "Two"),
        all_day(1, "Ski trip?"),
        timed(7, 60),
        timed(9, 45),
        timed(9, 30),
        timed(9, 30),
        timed(9, 30),
        // Ends at 10:20, so it turns past in the loop below.
        timed(10, 20),
        timed(21, 60),
    ];
    let tz = TimeZone {
        offset_s: 0,
        next: None,
    };
    let calendar = calendar(day, 3, tz, &list);
    let locale = Locale::FALLBACK;
    // `minute` past 10:00.
    let look = |minute: i64| -> Page<'_> {
        calendar_page::view(
            Some(&calendar),
            Some(&locale),
            None,
            &tz,
            at(10) + minute * 60,
            1088,
            44,
        )
        .unwrap()
    };
    let mut shown = Shown::new();

    // A first look keeps its texts in the room made at start, so even it needs no more.
    let page = look(0);
    let before = calls();
    assert!(shown.update(&page, Some(&locale)));
    assert_eq!(calls(), before);

    // The same page, and the same texts a minute later: nothing is kept anew.
    for minute in [0, 1] {
        let page = look(minute);
        let before = calls();
        assert!(!shown.update(&page, Some(&locale)));
        assert_eq!(calls(), before);
    }

    // A 5-minute mark moves the now line, and an event that ends turns grey: the boxes and the
    // line are kept anew in their room, with nothing allocated.
    for minute in [5, 15, 25, 35] {
        let page = look(minute);
        let before = calls();
        assert!(shown.update(&page, Some(&locale)));
        assert_eq!(calls(), before);
    }
}

#[test]
fn a_second_look_at_the_cooking_frame_allocates_nothing() {
    use std::time::{Duration, Instant};

    use render::{E1003, Surface};
    use ui::actions::Actions;
    use ui::cooking::{Page, View};
    use ui::cooking_frame::show;

    ui::fonts::install().unwrap();
    let (_surface, app) = Surface::new(E1003, ui::app);
    let (mut view, mut actions, at) = (View::default(), Actions::default(), Instant::now());
    view.tap(Page::Picker, None, &mut actions, at);
    let ended = actions.tick(at + Duration::from_secs(3600)).unwrap();
    assert!(view.ended(ended));
    // The first look makes Slint's string.
    show(&app, None, &view);

    let before = calls();
    show(&app, None, &view);
    assert_eq!(calls(), before);
}

#[test]
fn the_picker_s_view_and_its_rows_allocate_nothing() {
    use protocol::cooking::{Category, Cookbook, Entry, RecipeId};
    use protocol::{List, Read, ToDevice, decode, encode};
    use ui::picker::{Room, Scope, view};

    let categories = [Category("Mains"), Category("Soups")];
    let recipes = [1, 2, 3].map(|categories| Entry {
        id: RecipeId([0; 16]),
        name: "Soup",
        categories,
    });
    let sent = ToDevice::Cookbook(Cookbook {
        rev: 1,
        partial: false,
        categories: List::from(&categories[..]),
        more_categories: 0,
        recipes: List::from(&recipes[..]),
        more: 4,
    });
    // The cookbook is read in place from its bytes, as the device reads it.
    let bytes = encode(&sent);
    let Ok(Read::Message(ToDevice::Cookbook(book))) = decode::<ToDevice>(&bytes) else {
        panic!("the cookbook reads back");
    };
    let room = Room { rows: 2, paged: 1 };

    let before = calls();
    for scope in [Scope::Home, Scope::Category(1), Scope::All] {
        let view = view(&book, None, scope, 1, room).unwrap();
        assert!(view.rows().count() > 0);
    }
    assert_eq!(calls(), before);
}

#[test]
fn a_second_look_at_the_picker_page_allocates_nothing() {
    use protocol::List;
    use protocol::cooking::{Category, Cookbook, Entry, RecipeId};
    use render::{E1003, Surface};
    use ui::picker::{Scope, view};
    use ui::picker_screen::{Shown, room};

    ui::fonts::install().unwrap();
    let (_surface, app) = Surface::new(E1003, ui::app);
    let categories = [Category("Mains"), Category("Soups")];
    let recipes = [1, 2, 3].map(|categories| Entry {
        id: RecipeId([0; 16]),
        name: "Soup",
        categories,
    });
    let book = Cookbook {
        rev: 1,
        partial: true,
        categories: List::from(&categories[..]),
        more_categories: 3,
        recipes: List::from(&recipes[..]),
        more: 4,
    };
    let room = room(&app);
    let mut shown = Shown::new(room);
    // Home has counts and "+3 more", whose texts are written on every look.
    let home = view(&book, None, Scope::Home, 0, room).unwrap();
    shown.show(&app, &home);

    let before = calls();
    shown.show(&app, &home);
    assert_eq!(calls(), before);
}

#[test]
fn opening_a_recipe_and_reading_its_pages_allocates_nothing() {
    use protocol::cooking::{Ingredient, Recipe, RecipeId, Step};
    use protocol::{List, Read, ToDevice, decode, encode};
    use ui::recipe::{Pages, Ticks, ingredient_height, step_height};

    let ingredients = [Ingredient {
        heading: false,
        quantity: "2½ cups",
        text: "plain flour, sifted",
    }; 40];
    let steps = [Step {
        heading: false,
        continues: false,
        text: "Bring a large pot of salted water to the boil.",
        durations: List::from(&[480, 900][..]),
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
        pages.open(
            &recipe,
            |i| ingredient_height(i.heading, 2),
            |s| step_height(s.heading, 5, 1),
        );
        let mut seen = 0;
        for page in 0..pages.ingredients.pages() {
            let ticks = Ticks::NONE.toggled(1);
            seen += pages
                .ingredients_on(&recipe, page, ticks)
                .filter(|r| r.ticked || !r.text.is_empty())
                .count();
        }
        for page in 0..pages.steps.pages() {
            seen += pages
                .steps_on(&recipe, page)
                .map(|s| s.durations.iter().count())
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
    let timers = Timers::from(&timers[..]);
    let mut out = String::with_capacity(256);

    let before = calls();
    for at in [now, now + 300, now + 800] {
        for place in ui::timers::view(Some(timers), at, None).iter().flatten() {
            write!(out, "{}{}", place.label, place.left).unwrap();
        }
        for open in [true, false] {
            ui::timers::changes_at(Some(timers), at, open).unwrap();
        }
    }
    assert_eq!(calls(), before);
    assert!(out.contains("12 min") && out.contains("Done") && out.contains("1 hr 32 min"));
}
