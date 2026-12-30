//! The cookbook page, drawn: its rows and pager keep to the main area, a page turn changes the
//! list alone, and a tap says which row. And how the Cook button opens it.

use std::cell::RefCell;
use std::rc::Rc;

use golden::{Image, eq};
use protocol::cooking::{Cookbook, Entry, RecipeId};
use render::{Rect, Surface, Waveform, Zones};
use slint::{ComponentHandle, Model};
use ui::cookbook_page::view;
use ui::cookbook_screen::{Shown, room};
use ui::{CookbookList, View};

use crate::looks::pipeline;
use crate::{centre, ink_in, page, show};

/// The frame's main area.
const MAIN: Rect = Rect::new(32, 184, 1184, 1188);

fn row(i: u16) -> Rect {
    Rect::new(MAIN.x, MAIN.y + 72 * i, MAIN.w, 72)
}

fn leak<T>(items: Vec<T>) -> &'static [T] {
    Box::leak(items.into_boxed_slice())
}

/// A cookbook of `recipes`, with `more` recipes left out.
fn book(recipes: usize, more: u16) -> Cookbook<'static> {
    let names = leak((0..recipes).map(|i| format!("Recipe {i:02}")).collect());
    let entries = (0..recipes).map(|i| Entry {
        id: RecipeId([i as u8; 16]),
        name: &names[i],
        categories: 0,
    });
    Cookbook {
        etag: 1,
        categories: [][..].into(),
        more_categories: 0,
        recipes: leak(entries.collect()).into(),
        more,
    }
}

/// The cookbook page with `book` on it, at page `at`.
fn shown(book: &Cookbook<'static>, at: usize) -> (Surface, ui::App) {
    let (surface, app) = show(View::CookbookPage);
    let said = view(book, None, at, room(&app));
    Shown::new(&app).show(&app, &said, None);
    (surface, app)
}

pub fn the_rows_and_the_pager_keep_to_the_main_area_and_no_tap_boxes_meet() -> Result<(), String> {
    // A list that just fits, and one row more: fourteen rows over the pager's Next.
    for (recipes, rows, pager) in [(16, 16, 0), (17, 14, 1)] {
        let (surface, app) = shown(&book(recipes, 0), 0);
        let p = page(&surface);
        let controls = ui::controls(&app);
        let inside: Vec<_> = controls.iter().filter(|c| MAIN.holds(c.tap)).collect();
        // Up and Close are in the header.
        let header = controls.len() - inside.len();
        eq((recipes, header, inside.len()), (recipes, 2, rows + pager))?;
        for (i, control) in inside.iter().take(rows).enumerate() {
            let r = row(i as u16);
            // The whole row takes the tap; the press inks its words, from its left.
            let drawn = control.drawn;
            eq((control.tap, drawn.x, r.holds(drawn)), (r, r.x, true))?;
            eq((i, ink_in(&p, r).is_some()), (i, true))?;
        }
        for (i, a) in controls.iter().enumerate() {
            for b in &controls[i + 1..] {
                let apart = !a.tap.intersects(&b.tap);
                eq((a.tap, b.tap, apart), (a.tap, b.tap, true))?;
            }
        }
    }
    Ok(())
}

pub fn a_page_turn_is_gc16_inside_the_main_area() -> Result<(), String> {
    let book = book(17, 0);
    let mut p = pipeline(View::CookbookPage);
    let room = room(p.next());
    let mut shown = Shown::new(p.next());
    shown.show(p.next(), &view(&book, None, 0, room), None);
    let zones = Zones::default();
    p.first(&zones);
    let second = view(&book, None, 1, room);
    let sent = p.advance(|app| shown.show(app, &second, None), &zones);
    let bleed = 2 * ui::INK_BLEED;
    let grown = Rect::new(
        MAIN.x - bleed,
        MAIN.y - bleed,
        MAIN.w + 2 * bleed,
        MAIN.h + 2 * bleed,
    );
    let list = sent
        .iter()
        .all(|u| u.waveform == Waveform::Gc16 && grown.holds(u.area));
    eq((!sent.is_empty(), list), (true, true)).map_err(|e| format!("{sent:?}: {e}"))?;
    // The second page has three rows: the fourth is gone, and so are the rows' taps. Up and
    // Close, three rows and the pager's Previous are left.
    let after = Image::of(p.shown());
    eq(ink_in(&after, row(3)), None)?;
    eq(ui::controls(p.next()).len(), 2 + 3 + 1)
}

pub fn a_press_inks_its_row_a_release_says_which_and_a_note_takes_none() -> Result<(), String> {
    // Three recipes and "+9 more"; then a paged list, for its Next.
    let (surface, app) = shown(&book(3, 9), 0);
    let said = Rc::new(RefCell::new(Vec::new()));
    let list = app.global::<CookbookList>();
    let log = said.clone();
    list.on_picked(move |i| log.borrow_mut().push(i));
    let before = page(&surface);
    eq(ink_in(&before, row(3)).is_some(), true)?;
    eq(ui::controls(&app).len(), 2 + 3)?;

    let at = centre(row(1));
    let controls = ui::controls(&app);
    let inked = controls.iter().find(|c| c.tap == row(1)).ok_or("no row")?;
    surface.press(at.0, at.1);
    let pressed = page(&surface);
    eq(pressed.changed_from(&before), Some(inked.drawn))?;
    eq(said.borrow().len(), 0)?;
    surface.release(at.0, at.1);
    eq(&page(&surface), &before)?;
    // A row that waits for its recipe looks pressed, and no row takes a press meanwhile: Up and
    // Close are left.
    let cooking = app.global::<ui::Cooking>();
    list.set_pending(1);
    cooking.set_pending(true);
    eq((&page(&surface), ui::controls(&app).len()), (&pressed, 2))?;
    list.set_pending(-1);
    cooking.set_pending(false);
    let note = centre(row(3));
    surface.press(note.0, note.1);
    eq(&page(&surface), &before)?;
    surface.release(note.0, note.1);
    eq(said.borrow().clone(), vec![1])?;

    let (surface, app) = shown(&book(17, 0), 0);
    let turned = Rc::new(RefCell::new(0));
    let log = turned.clone();
    app.global::<CookbookList>()
        .on_next(move || *log.borrow_mut() += 1);
    let next = ui::controls(&app).last().ok_or("no pager")?.tap;
    let at = centre(next);
    surface.press(at.0, at.1);
    surface.release(at.0, at.1);
    eq(*turned.borrow(), 1)
}

/// The Cook button makes one request and waits. A request that ends without a cookbook leaves
/// a failure, which the next tap takes away. Its page opens when the request ends and the
/// cookbook has come, then follows its pager and the minute. A row opens its recipe the same
/// way, and Up goes from the recipe to the cookbook page and from there to the dashboard. A
/// page whose copy is still held opens at once, and a fresh copy takes its place.
pub fn the_cook_button_waits_for_the_cookbook_and_its_page_follows_its_taps() -> Result<(), String>
{
    use std::time::Instant;

    use protocol::cooking::{Ingredient, Recipe};
    use protocol::{RequestKind, ToDevice, UtcSeconds, encode};
    use ui::cooking::Page;
    use ui::navigation::{Draw, Navigation};

    let (_surface, app) = show(View::Dashboard);
    let mut navigation = Navigation::new(&app, 64 * 1024);
    let events = app.global::<ui::PageEvents>();
    let list = app.global::<CookbookList>();
    let kind = RequestKind::Cookbook { etag: None };
    let at = Instant::now();
    let requests = RefCell::new(Vec::new());
    let step = |navigation: &mut Navigation, minute: i64| {
        let now = Some(UtcSeconds(minute * 60));
        navigation.step(None, now, at, None, false, &mut |kind| {
            requests.borrow_mut().push(kind);
            true
        })
    };

    events.invoke_open_cooking();
    step(&mut navigation, 0);
    navigation.ended(kind, |_| false);
    eq(step(&mut navigation, 0), Draw::Dashboard)?;
    eq(navigation.cooking().failed, Some(Page::Cookbook))?;

    // A tap makes the request, and a second tap none while the first waits.
    for _ in 0..2 {
        events.invoke_open_cooking();
        eq(step(&mut navigation, 0), Draw::Dashboard)?;
    }
    let waits = ui::cooking::View {
        waiting: Some(Page::Cookbook),
        ..Default::default()
    };
    eq(
        (requests.borrow().clone(), navigation.cooking()),
        (vec![kind; 2], waits),
    )?;

    // Seventeen recipes: fourteen rows over a pager, then three.
    let mut came = encode(&ToDevice::Cookbook(book(17, 0)));
    navigation.ended(kind, |into| {
        std::mem::swap(into, &mut came);
        true
    });
    eq(step(&mut navigation, 0), Draw::Opened)?;
    navigation.show(&app, None, &Default::default());
    eq(
        (app.get_view(), list.get_shown(), list.get_page()),
        (View::CookbookPage, 14, 1),
    )?;
    eq(step(&mut navigation, 0), Draw::Same)?;
    list.invoke_next();
    eq(step(&mut navigation, 0), Draw::Changed)?;
    navigation.show(&app, None, &Default::default());
    eq((list.get_shown(), list.get_page()), (3, 2))?;
    // The minute: the time in the frame.
    eq(step(&mut navigation, 1), Draw::Changed)?;

    // A row waits for its recipe, pressed, and the recipe opens when it has come. A tick
    // changes it, and Up is the cookbook page as it was left.
    let id = RecipeId([14; 16]);
    let recipe = RequestKind::Recipe { id, etag: None };
    list.invoke_picked(0);
    eq(step(&mut navigation, 1), Draw::Changed)?;
    navigation.show(&app, None, &Default::default());
    eq(
        (requests.borrow().last().copied(), list.get_pending()),
        (Some(recipe), 0),
    )?;
    let mut came = encode(&ToDevice::Recipe(Recipe {
        id,
        etag: 1,
        name: "Soup",
        yields: 2.0,
        yield_text: "",
        times: "",
        ingredients: [Ingredient {
            heading: false,
            amount: 1.0,
            unit: "cup",
            unit_plural: "cups",
            text: "stock",
        }]
        .as_slice()
        .into(),
        steps: [].as_slice().into(),
        more: 0,
        photo: None,
    }));
    navigation.ended(recipe, |into| {
        std::mem::swap(into, &mut came);
        true
    });
    eq(step(&mut navigation, 1), Draw::Opened)?;
    navigation.show(&app, None, &Default::default());
    eq(app.get_view(), View::RecipePage)?;
    let page = app.global::<ui::Recipe>();
    page.invoke_ticked(0);
    eq(step(&mut navigation, 1), Draw::Changed)?;
    // A servings mark scales the amounts, and the fewer mark goes at one serving.
    let mut served = |more: bool| {
        if more {
            page.invoke_more();
        } else {
            page.invoke_fewer();
        }
        let draw = step(&mut navigation, 1);
        navigation.show(&app, None, &Default::default());
        let quantity = page.get_ingredients().row_data(0).unwrap().quantity;
        (draw, page.get_servings(), quantity, page.get_can_fewer())
    };
    let is = |draw, servings: &str, quantity: &str, fewer| {
        (draw, servings.into(), quantity.into(), fewer)
    };
    let changed = Draw::Changed;
    eq(
        served(true),
        is(changed, "3 servings", "1\u{202f}\u{bd} cups", true),
    )?;
    // Each mark is a small box with a control's tap box, clear of every other.
    let controls = ui::controls(&app);
    let marks = controls.iter().filter(|c| c.drawn.w == 44);
    let taps: Vec<_> = marks.map(|c| (c.drawn.h, c.tap.w, c.tap.h)).collect();
    eq(taps, vec![(44, 112, 112); 2])?;
    let meets = |(i, a): (usize, &render::ControlBox)| {
        controls[i + 1..].iter().any(|b| a.tap.intersects(&b.tap))
    };
    eq(controls.iter().enumerate().any(meets), false)?;
    served(false);
    eq(served(false), is(changed, "1 serving", "\u{bd} cup", false))?;
    // Only the mark for more is left to press.
    let marks = ui::controls(&app).into_iter().filter(|c| c.drawn.w == 44);
    eq(marks.count(), 1)?;
    eq(
        served(false),
        is(Draw::Same, "1 serving", "\u{bd} cup", false),
    )?;
    events.invoke_up();
    eq(step(&mut navigation, 1), Draw::Opened)?;
    navigation.show(&app, None, &Default::default());
    eq(
        (app.get_view(), list.get_page(), list.get_pending()),
        (View::CookbookPage, 2, -1),
    )?;

    // The recipe is still held: its row opens it at once and requests a fresh copy. Another
    // recipe's row waits.
    let etag = Some(1);
    list.invoke_picked(0);
    eq(step(&mut navigation, 1), Draw::Opened)?;
    eq(
        (
            requests.borrow().last().copied(),
            navigation.cooking().shown,
        ),
        (
            Some(RequestKind::Recipe { id, etag }),
            Some(Page::Recipe(id)),
        ),
    )?;
    events.invoke_up();
    step(&mut navigation, 1);
    list.invoke_picked(1);
    eq(step(&mut navigation, 1), Draw::Changed)?;
    let other = Page::Recipe(RecipeId([15; 16]));
    eq(
        (navigation.cooking().shown, navigation.cooking().waiting),
        (Some(Page::Cookbook), Some(other)),
    )?;

    // Up from the cookbook page is the dashboard.
    events.invoke_up();
    eq(step(&mut navigation, 1), Draw::Closed)?;
    eq(navigation.cooking(), Default::default())?;

    // The cookbook is still held: the button opens it at once, at its first page. No copy
    // comes while the held one is current, and one that comes takes its place on the page.
    let held = RequestKind::Cookbook { etag };
    events.invoke_open_cooking();
    eq(step(&mut navigation, 2), Draw::Opened)?;
    navigation.show(&app, None, &Default::default());
    eq(
        (requests.borrow().last().copied(), list.get_page()),
        (Some(held), 1),
    )?;
    navigation.ended(held, |_| false);
    eq(step(&mut navigation, 2), Draw::Same)?;
    events.invoke_up();
    step(&mut navigation, 2);
    events.invoke_open_cooking();
    step(&mut navigation, 2);
    let mut came = encode(&ToDevice::Cookbook(Cookbook {
        etag: 2,
        ..book(3, 0)
    }));
    navigation.ended(held, |into| {
        std::mem::swap(into, &mut came);
        true
    });
    eq(step(&mut navigation, 2), Draw::Changed)?;
    navigation.show(&app, None, &Default::default());
    eq(list.get_shown(), 3)
}

/// A page the caller has cached opens at once, with a request that carries the cached copy's
/// `etag`, and the pages name the frame for the caller to keep.
pub fn a_page_opens_from_the_cache_and_the_pages_name_the_frames_they_hold() -> Result<(), String> {
    use protocol::{RequestKind, ToDevice, encode};
    use ui::cooking::{Page, Source};
    use ui::navigation::{Draw, Navigation};

    struct Cached {
        cookbook: Vec<u8>,
        requests: Vec<RequestKind>,
    }
    impl Source for Cached {
        fn load(&mut self, page: Page, into: &mut Vec<u8>) {
            if page == Page::Cookbook {
                into.clone_from(&self.cookbook);
            }
        }

        fn request(&mut self, kind: RequestKind) -> bool {
            self.requests.push(kind);
            true
        }
    }

    let (_surface, app) = show(View::Dashboard);
    let mut navigation = Navigation::new(&app, 64 * 1024);
    let mut cached = Cached {
        cookbook: encode(&ToDevice::Cookbook(book(3, 0))),
        requests: Vec::new(),
    };
    eq(navigation.held().count(), 0)?;
    app.global::<ui::PageEvents>().invoke_open_cooking();
    let at = std::time::Instant::now();
    let draw = navigation.step(None, None, at, None, false, &mut cached);
    eq(draw, Draw::Opened)?;
    eq(
        &cached.requests,
        &vec![RequestKind::Cookbook { etag: Some(1) }],
    )?;
    let held = navigation.held().map(|h| (h.key, h.etag, h.frame));
    eq(
        held.collect::<Vec<_>>(),
        vec![(Page::Cookbook.key(), 1, &cached.cookbook[..])],
    )
}

/// A swipe up or down turns the list under its start, the cookbook's or one of a recipe's
/// columns, and a swipe to the right from the header over the main area is Up. Any other
/// swipe is nothing, and so is every swipe with no page open.
pub fn a_swipe_turns_the_list_under_its_start_and_goes_up_from_the_header() -> Result<(), String> {
    use std::time::Instant;

    use protocol::{RequestKind, ToDevice, UtcSeconds, encode};
    use render::Direction::{Down, Left, Right, Up};
    use ui::navigation::{Draw, Navigation};

    // Inside the header's title, each column of a recipe, and the side column.
    const HEADER: (u16, u16) = (600, 80);
    const INGREDIENTS: (u16, u16) = (100, 700);
    const METHOD: (u16, u16) = (800, 700);
    const SIDE: (u16, u16) = (1500, 700);

    let (_surface, app) = show(View::Dashboard);
    let mut navigation = Navigation::new(&app, 64 * 1024);
    let at = Instant::now();
    let step = |navigation: &mut Navigation| {
        let draw = navigation.step(None, Some(UtcSeconds(0)), at, None, false, &mut |_| true);
        navigation.show(&app, None, &Default::default());
        draw
    };
    let come = |navigation: &mut Navigation, kind, message: &ToDevice<'_>| {
        let mut came = encode(message);
        navigation.ended(kind, |into| {
            std::mem::swap(into, &mut came);
            true
        });
        eq(step(navigation), Draw::Opened)
    };
    let list = app.global::<CookbookList>();
    let recipe = app.global::<ui::Recipe>();
    // The cookbook's page, then the recipe's ingredients' and its method's.
    let pages = || {
        (
            list.get_page(),
            recipe.get_ingredients_page(),
            recipe.get_steps_page(),
        )
    };

    navigation.swiped(Right, HEADER);
    navigation.swiped(Up, METHOD);
    eq(step(&mut navigation), Draw::Dashboard)?;

    app.global::<ui::PageEvents>().invoke_open_cooking();
    step(&mut navigation);
    let book = ToDevice::Cookbook(book(17, 0));
    come(&mut navigation, RequestKind::Cookbook { etag: None }, &book)?;
    for (direction, from, draw, page) in [
        (Up, SIDE, Draw::Same, 1),
        (Up, HEADER, Draw::Same, 1),
        (Up, METHOD, Draw::Changed, 2),
        (Right, METHOD, Draw::Same, 2),
        (Down, INGREDIENTS, Draw::Changed, 1),
        (Down, INGREDIENTS, Draw::Same, 1),
    ] {
        navigation.swiped(direction, from);
        eq((step(&mut navigation), list.get_page()), (draw, page))?;
    }

    let soup = crate::recipe::recipe(40, 30);
    list.invoke_picked(0);
    step(&mut navigation);
    let kind = RequestKind::Recipe {
        id: RecipeId([0; 16]),
        etag: None,
    };
    come(
        &mut navigation,
        kind,
        &ToDevice::Recipe(protocol::cooking::Recipe {
            id: RecipeId([0; 16]),
            ..soup
        }),
    )?;
    for (direction, from, draw, columns) in [
        (Up, SIDE, Draw::Same, (1, 1)),
        (Up, HEADER, Draw::Same, (1, 1)),
        (Left, HEADER, Draw::Same, (1, 1)),
        (Right, METHOD, Draw::Same, (1, 1)),
        (Up, INGREDIENTS, Draw::Changed, (2, 1)),
        (Up, METHOD, Draw::Changed, (2, 2)),
        (Down, METHOD, Draw::Changed, (2, 1)),
        (Down, METHOD, Draw::Same, (2, 1)),
    ] {
        navigation.swiped(direction, from);
        eq(
            (step(&mut navigation), pages()),
            (draw, (1, columns.0, columns.1)),
        )?;
    }

    navigation.swiped(Right, HEADER);
    eq(
        (step(&mut navigation), app.get_view()),
        (Draw::Opened, View::CookbookPage),
    )?;
    navigation.swiped(Right, HEADER);
    eq(step(&mut navigation), Draw::Closed)
}

/// A tap on a chip requests its timer by the step's number and the chip's seconds. The chip
/// shows pressed and takes no tap until the request ends, and names itself the same at the
/// next tap.
pub fn a_chip_requests_its_timer_and_waits_pressed_until_the_request_ends() -> Result<(), String> {
    use std::time::Instant;

    use protocol::{RequestKind, ToDevice, UtcSeconds, encode};
    use slint::Model;
    use ui::navigation::{Draw, Navigation};

    let (surface, app) = show(View::Dashboard);
    let mut navigation = Navigation::new(&app, 64 * 1024);
    let at = Instant::now();
    let asked = RefCell::new(Vec::new());
    let step = |navigation: &mut Navigation| {
        let mut source = |kind| {
            asked.borrow_mut().push(kind);
            true
        };
        let draw = navigation.step(None, Some(UtcSeconds(0)), at, None, false, &mut source);
        navigation.show(&app, None, &Default::default());
        draw
    };
    let come = |navigation: &mut Navigation, kind, message: &ToDevice<'_>| {
        let mut came = encode(message);
        navigation.ended(kind, |into| {
            std::mem::swap(into, &mut came);
            true
        });
        step(navigation);
    };
    app.global::<ui::PageEvents>().invoke_open_cooking();
    step(&mut navigation);
    let book = ToDevice::Cookbook(book(1, 0));
    come(&mut navigation, RequestKind::Cookbook { etag: None }, &book);
    app.global::<CookbookList>().invoke_picked(0);
    step(&mut navigation);
    let id = RecipeId([0; 16]);
    // Steps 4 and 8 have chips of 300 s and 7200 s; the second step's part continues the first.
    let mut soup = crate::recipe::recipe(4, 8);
    let mut parts = soup.steps.iter().collect::<Vec<_>>();
    parts[1].continues = true;
    soup.steps = leak(parts).into();
    let recipe = ToDevice::Recipe(protocol::cooking::Recipe { id, ..soup });
    come(
        &mut navigation,
        RequestKind::Recipe { id, etag: None },
        &recipe,
    );
    asked.borrow_mut().clear();

    // The first row of chips is the fourth part's, and the 7200 s chip the one at its right.
    let chips = app.global::<ui::Recipe>().get_chips();
    let boxes = ui::controls(&app).into_iter().map(|c| c.drawn);
    let mut boxes = boxes.filter(|b| b.h == 56).collect::<Vec<_>>();
    boxes.sort_by_key(|b| (b.y, b.x));
    let tap = || {
        let (x, y) = centre(boxes[1]);
        surface.press(x, y);
        surface.release(x, y);
    };
    tap();
    eq(step(&mut navigation), Draw::Changed)?;
    let [kind] = asked.borrow()[..] else {
        return Err(format!("asked {:?}", asked.borrow()));
    };
    let RequestKind::StartTimer {
        step: 3,
        seconds: 7200,
        recipe,
        ..
    } = kind
    else {
        return Err(format!("asked {kind:?}"));
    };
    eq(recipe.as_str(), "Pasta")?;
    let on = || chips.iter().map(|chip| chip.on).collect::<Vec<_>>();
    eq(&on()[..3], &[false, true, false])?;

    tap();
    eq(
        (step(&mut navigation), asked.borrow().len()),
        (Draw::Same, 1),
    )?;

    navigation.ended(kind, |_| false);
    eq(step(&mut navigation), Draw::Changed)?;
    eq(on().contains(&true), false)?;
    tap();
    step(&mut navigation);
    eq(asked.borrow()[1], kind)
}
