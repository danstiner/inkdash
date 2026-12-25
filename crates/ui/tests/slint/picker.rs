//! The picker page, drawn: its rows and pager keep to the main area, a page turn changes the
//! list alone, and a tap says which row.

use std::cell::RefCell;
use std::rc::Rc;

use golden::{Image, eq};
use protocol::cooking::{Category, Cookbook, Entry, Ingredient, Recipe, RecipeId};
use render::{Rect, Surface, Waveform, Zones};
use slint::ComponentHandle;
use ui::picker::{Scope, view};
use ui::picker_screen::{Shown, room};
use ui::{Picker, View};

use crate::looks::pipeline;
use crate::{centre, ink_in, page, show};

/// The frame's main area.
const MAIN: Rect = Rect::new(32, 184, 1340, 1188);

fn row(i: u16) -> Rect {
    Rect::new(MAIN.x, MAIN.y + 72 * i, MAIN.w, 72)
}

fn leak<T>(items: Vec<T>) -> &'static [T] {
    Box::leak(items.into_boxed_slice())
}

/// A cookbook of `recipes` spread over `categories`, with `more` recipes left out.
fn book(categories: usize, recipes: usize, more: u16) -> Cookbook<'static> {
    let names = leak((0..recipes).map(|i| format!("Recipe {i:02}")).collect());
    let entries = (0..recipes).map(|i| Entry {
        id: RecipeId([i as u8; 16]),
        name: &names[i],
        categories: if categories == 0 {
            0
        } else {
            1 << (i % categories)
        },
    });
    let long = leak(vec!["W".repeat(32)]);
    Cookbook {
        etag: 1,
        categories: leak((0..categories).map(|_| Category(&long[0])).collect()).into(),
        more_categories: 0,
        recipes: leak(entries.collect()).into(),
        more,
    }
}

/// The picker with `scope` of `book` on it, at `page`.
fn shown(book: &Cookbook<'static>, scope: Scope, at: usize) -> (Surface, ui::App) {
    let (surface, app) = show(View::Picker);
    let said = view(book, None, scope, at, room(&app)).expect("a view");
    Shown::new(&app).show(&app, &said);
    (surface, app)
}

pub fn the_rows_and_the_pager_keep_to_the_main_area_and_no_tap_boxes_meet() -> Result<(), String> {
    // A list that just fits, and one row more: fourteen rows over the pager's Next.
    for (recipes, rows, pager) in [(16, 16, 0), (17, 14, 1)] {
        let (surface, app) = shown(&book(0, recipes, 0), Scope::Home, 0);
        let p = page(&surface);
        let controls = ui::controls(&app);
        let inside: Vec<_> = controls.iter().filter(|c| MAIN.holds(c.tap)).collect();
        // Close alone is in the header.
        let header = controls.len() - inside.len();
        eq((recipes, header, inside.len()), (recipes, 1, rows + pager))?;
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
    let book = book(0, 17, 0);
    let mut p = pipeline(View::Picker);
    let room = room(p.next());
    let mut shown = Shown::new(p.next());
    shown.show(p.next(), &view(&book, None, Scope::Home, 0, room).unwrap());
    let zones = Zones::default();
    p.first(&zones);
    let second = view(&book, None, Scope::Home, 1, room).unwrap();
    let sent = p.advance(|app| shown.show(app, &second), &zones);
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
    // The second page has three rows: the fourth is gone, and so are the rows' taps. Close,
    // three rows and the pager's Previous are left.
    let after = Image::of(p.shown());
    eq(ink_in(&after, row(3)), None)?;
    eq(ui::controls(p.next()).len(), 1 + 3 + 1)
}

pub fn a_press_inks_its_row_a_release_says_which_and_a_note_takes_none() -> Result<(), String> {
    // Three recipes and "+9 more"; then a paged list, for its Next.
    let (surface, app) = shown(&book(0, 3, 9), Scope::Home, 0);
    let said = Rc::new(RefCell::new(Vec::new()));
    let picker = app.global::<Picker>();
    let log = said.clone();
    picker.on_picked(move |i| log.borrow_mut().push(i));
    let before = page(&surface);
    eq(ink_in(&before, row(3)).is_some(), true)?;
    eq(ui::controls(&app).len(), 1 + 3)?;

    let at = centre(row(1));
    let controls = ui::controls(&app);
    let inked = controls.iter().find(|c| c.tap == row(1)).ok_or("no row")?;
    surface.press(at.0, at.1);
    eq(page(&surface).changed_from(&before), Some(inked.drawn))?;
    eq(said.borrow().len(), 0)?;
    surface.release(at.0, at.1);
    eq(&page(&surface), &before)?;
    let note = centre(row(3));
    surface.press(note.0, note.1);
    eq(&page(&surface), &before)?;
    surface.release(note.0, note.1);
    eq(said.borrow().clone(), vec![1])?;

    let (surface, app) = shown(&book(0, 17, 0), Scope::Home, 0);
    let turned = Rc::new(RefCell::new(0));
    let log = turned.clone();
    app.global::<Picker>()
        .on_next(move || *log.borrow_mut() += 1);
    let next = ui::controls(&app).last().ok_or("no pager")?.tap;
    let at = centre(next);
    surface.press(at.0, at.1);
    surface.release(at.0, at.1);
    eq(*turned.borrow(), 1)
}

/// The Cook button opens the picker at once from a cached cookbook and asks quietly for a
/// fresh one; with none cached it waits, opens when the cookbook comes, and lets go when the
/// request runs out. The open picker keeps its copy and follows its own taps.
pub fn the_cook_button_opens_the_picker_and_the_picker_follows_its_taps() -> Result<(), String> {
    use std::time::{Duration, Instant};

    use protocol::{Request, RequestKind, RequestResult, Response, ToDevice, UtcSeconds, encode};
    use ui::cooking::Page;
    use ui::navigation::{Draw, Navigation};

    let (_surface, app) = show(View::Dashboard);
    let mut navigation = Navigation::new(&app, 64 * 1024);
    let events = app.global::<ui::PageEvents>();
    let picker = app.global::<Picker>();
    let frame = encode(&ToDevice::Cookbook(book(3, 9, 0)));
    let newer = encode(&ToDevice::Cookbook(Cookbook {
        etag: 2,
        ..book(0, 2, 0)
    }));
    let start = Instant::now();
    let s = |seconds| start + Duration::from_secs(seconds);
    let now = Some(UtcSeconds(0));
    let step = |navigation: &mut Navigation, seconds, cached: Option<&[u8]>| {
        navigation.step(None, now, s(seconds), None, false, |_, into| {
            into.extend_from_slice(cached.unwrap_or_default());
        })
    };
    let held = |held| Some(RequestKind::Cookbook { held });

    // Nothing cached: the button waits, and the cookbook's arrival opens the picker.
    events.invoke_open_cooking();
    eq(step(&mut navigation, 0, None), Draw::Dashboard)?;
    eq(navigation.cooking().waiting, Some(Page::Picker))?;
    let sent = navigation.take_unsent();
    eq(sent.map(|r: Request| r.kind), held(None))?;
    navigation.arrived(&frame);
    navigation.answered(Response {
        seq: sent.map_or(0, |r| r.seq),
        result: RequestResult::Done,
    });
    eq(step(&mut navigation, 1, None), Draw::Opened)?;
    navigation.show(&app, None, &Default::default());
    eq((app.get_view(), picker.get_back()), (View::Picker, false))?;
    eq(step(&mut navigation, 1, None), Draw::Same)?;

    // A category's list, then back; a newer cookbook does not move the rows.
    picker.invoke_picked(0);
    eq(step(&mut navigation, 2, None), Draw::Changed)?;
    navigation.show(&app, None, &Default::default());
    eq((picker.get_back(), picker.get_shown()), (true, 3))?;
    navigation.arrived(&newer);
    eq(step(&mut navigation, 3, None), Draw::Same)?;
    events.invoke_back();
    eq(step(&mut navigation, 4, None), Draw::Changed)?;
    events.invoke_close();
    eq(step(&mut navigation, 5, None), Draw::Closed)?;

    // Cached: open at once, and a quiet request says what is held.
    events.invoke_open_cooking();
    eq(step(&mut navigation, 6, Some(&newer)), Draw::Opened)?;
    eq(navigation.take_unsent().map(|r| r.kind), held(Some(2)))?;
    navigation.show(&app, None, &Default::default());
    eq(picker.get_shown(), 2)?;

    // A recipe that is not cached opens when it comes, a tick changes it, and Back is the
    // picker again.
    let id = RecipeId([0; 16]);
    let soup = encode(&ToDevice::Recipe(Recipe {
        id,
        etag: 1,
        name: "Soup",
        meta: "",
        ingredients: [Ingredient {
            heading: false,
            quantity: "1",
            text: "leek",
        }]
        .as_slice()
        .into(),
        steps: [].as_slice().into(),
        more: 0,
    }));
    picker.invoke_picked(0);
    step(&mut navigation, 7, Some(&newer));
    let asked = navigation.take_unsent().map(|r| r.kind);
    eq(asked, Some(RequestKind::Recipe { id, held: None }))?;
    navigation.arrived(&soup);
    eq(step(&mut navigation, 7, None), Draw::Opened)?;
    navigation.show(&app, None, &Default::default());
    eq(app.get_view(), View::Recipe)?;
    app.global::<ui::Recipe>().invoke_ticked(0);
    eq(step(&mut navigation, 7, None), Draw::Changed)?;
    events.invoke_back();
    eq(step(&mut navigation, 7, None), Draw::Opened)?;
    navigation.show(&app, None, &Default::default());
    eq((app.get_view(), picker.get_shown()), (View::Picker, 2))?;
    events.invoke_close();
    eq(step(&mut navigation, 7, None), Draw::Closed)?;

    // Nothing cached and no answer: the button lets go when the request's time is up.
    events.invoke_open_cooking();
    eq(step(&mut navigation, 100, None), Draw::Dashboard)?;
    let wait = navigation
        .wait(None, s(100))
        .ok_or("no wait for the request")?;
    eq(
        step(&mut navigation, 100 + wait.as_secs(), None),
        Draw::Dashboard,
    )?;
    let cooking = navigation.cooking();
    eq(
        (cooking.waiting, cooking.failed),
        (None, Some(Page::Picker)),
    )
}
