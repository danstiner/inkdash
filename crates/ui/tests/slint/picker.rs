//! The picker page, drawn: that its rows are where the view says, that a page turn changes the
//! list alone, and that a stale cookbook, no categories, a category and a partial cookbook each
//! draw what the view says.

use golden::{Image, eq};
use render::{Rect, Waveform, Zones};
use slint::{ComponentHandle, Model};
use ui::picker::{Room, Scope, View as Said, view};
use ui::picker_page::Shown;
use ui::{Picker, View};

use crate::looks::pipeline;
use crate::{centre, page, show, taps_of};

use protocol::cooking::{Category, Cookbook, Day, Entry, Planned, RecipeId};
use protocol::{Date, TimeZone, UtcSeconds};

const DATE: Date = Date(20_000);
const UTC: TimeZone = TimeZone {
    offset_s: 0,
    next: None,
};
/// The main area, from the margin to the bottom margin.
const LEFT: u16 = 32;
const WIDTH: u16 = 1340;
const PAGER: Rect = Rect::new(516, 1260, 368, 112);
const CLOSE: Rect = Rect::new(1756, 40, 112, 112);
const BACK: Rect = Rect::new(32, 40, 112, 112);

fn leak<T>(items: Vec<T>) -> &'static [T] {
    Box::leak(items.into_boxed_slice())
}

fn noon(days: i64) -> UtcSeconds {
    UtcSeconds((i64::from(DATE.0) + days) * 86_400 + 12 * 3600)
}

/// A cookbook of `recipes`, `categories` categories and `meals` planned today, with `more` meals
/// left out; the recipes are spread over the categories.
fn book(
    meals: usize,
    more: u16,
    categories: usize,
    recipes: usize,
    partial: bool,
) -> Cookbook<'static> {
    let names: &'static [String] = Box::leak(
        (0..recipes.max(meals))
            .map(|i| format!("Recipe {i:02}"))
            .collect::<Vec<_>>()
            .into_boxed_slice(),
    );
    let id = |i: usize| RecipeId([i as u8; 16]);
    let planned: Vec<Planned<'static>> = (0..meals)
        .map(|i| Planned {
            id: id(i),
            name: &names[i],
        })
        .collect();
    let entries: Vec<Entry<'static>> = (0..recipes)
        .map(|i| Entry {
            id: id(i),
            name: &names[i],
            categories: if categories == 0 {
                0
            } else {
                1 << (i % categories)
            },
        })
        .collect();
    let cats: Vec<Category<'static>> = (0..categories)
        .map(|i| Category(["Mains", "Soups", "Bakes", "Sides"][i % 4]))
        .collect();
    let days: Vec<Day<'static>> = vec![
        Day {
            meals: leak(planned).into(),
            more,
        },
        Day {
            meals: [].as_slice().into(),
            more: 0,
        },
    ];
    Cookbook {
        date: DATE,
        rev: 1,
        partial,
        planned: leak(days).into(),
        categories: leak(cats).into(),
        more_categories: 0,
        recipes: leak(entries).into(),
        more: 0,
    }
}

fn look(book: &Cookbook<'static>, days: i64, scope: Scope, page: usize) -> Said<'static> {
    view(Some(book), &UTC, noon(days), None, scope, page, Room::E1003).expect("a view")
}

/// The picker with `view` on it.
fn shown(view: &Said<'static>) -> (render::Surface, ui::App, Shown) {
    let (surface, app) = show(View::Picker);
    let mut shown = Shown::new();
    shown.apply(&app, Some(view));
    (surface, app, shown)
}

fn row(i: u16, top: u16) -> Rect {
    Rect::new(LEFT, top + 72 * i, WIDTH, 72)
}

fn has_ink(p: &Image, r: Rect) -> bool {
    p.crop(r).ink().is_some()
}

pub fn the_rows_are_where_the_view_says_and_the_gaps_between_are_clear() -> Result<(), String> {
    let book = book(3, 2, 11, 5, false);
    let said = look(&book, 0, Scope::Home, 0);
    let top = said.top;
    eq(top, 592)?;
    let (surface, _app, _shown) = shown(&said);
    let p = page(&surface);
    // PLANNED TODAY, three meals, "+2 more", BROWSE, then the first page's nine rows.
    let boxes = [
        Rect::new(LEFT, 184, WIDTH, 56),
        row(0, 240),
        row(1, 240),
        row(2, 240),
        Rect::new(LEFT, 456, WIDTH, 56),
        Rect::new(LEFT, 536, WIDTH, 56),
    ];
    for r in boxes.into_iter().chain((0..9).map(|i| row(i, top))) {
        eq((r, has_ink(&p, r)), (r, true))?;
    }
    // The gap before BROWSE, the one before the pager, and the room under the last row.
    for gap in [
        Rect::new(LEFT, 512, WIDTH, 24),
        Rect::new(LEFT, 1240, WIDTH, 20),
    ] {
        eq((gap, has_ink(&p, gap)), (gap, false))?;
    }
    eq(has_ink(&p, PAGER), true)
}

pub fn the_controls_are_close_the_meals_the_rows_and_the_pager_and_no_tap_boxes_meet()
-> Result<(), String> {
    let book = book(3, 2, 11, 5, false);
    let said = look(&book, 0, Scope::Home, 0);
    let (_surface, app, _shown) = shown(&said);
    let controls = ui::controls(&app);
    let drawn: Vec<_> = controls.iter().map(|c| c.drawn).collect();
    let mut expected = vec![CLOSE];
    expected.extend((0..3).map(|i| row(i, 240)));
    expected.extend((0..9).map(|i| row(i, 592)));
    // Page 1 of 2: the pager's way up is not drawn and takes no press.
    expected.push(Rect::new(772, 1260, 112, 112));
    let mut sorted = drawn.clone();
    sorted.sort_by_key(|r| (r.y, r.x));
    let mut want = expected.clone();
    want.sort_by_key(|r| (r.y, r.x));
    eq(sorted, want)?;
    for (i, a) in controls.iter().enumerate() {
        eq(a.tap.holds(a.drawn), true)?;
        for b in &controls[i + 1..] {
            eq(
                (a.drawn, b.drawn, a.tap.intersects(&b.tap)),
                (a.drawn, b.drawn, false),
            )?;
        }
    }
    Ok(())
}

pub fn a_page_turn_changes_only_the_list_and_its_pager() -> Result<(), String> {
    let book = book(3, 2, 11, 5, false);
    let first = look(&book, 0, Scope::Home, 0);
    let second = look(&book, 0, Scope::Home, 1);
    eq((first.top, second.top, second.page), (592, 592, 1))?;
    let (surface, app, mut shown) = shown(&first);
    let before = page(&surface);
    shown.apply(&app, Some(&second));
    let changed = page(&surface)
        .changed_from(&before)
        .ok_or("a page turn changed nothing")?;
    let list = Rect::new(LEFT, 592, WIDTH, 1372 - 592);
    eq((changed, list.holds(changed)), (changed, true))?;
    // The last page's three rows, and the nine before them gone below.
    let p = page(&surface);
    eq((0..3).all(|i| has_ink(&p, row(i, 592))), true)?;
    eq(
        has_ink(
            &p,
            Rect::new(LEFT, 592 + 3 * 72, WIDTH, 1240 - 592 - 3 * 72),
        ),
        false,
    )
}

pub fn a_page_turn_sends_gc16_over_the_list_alone() -> Result<(), String> {
    let book = book(3, 2, 11, 5, false);
    let (first, second) = (
        look(&book, 0, Scope::Home, 0),
        look(&book, 0, Scope::Home, 1),
    );
    let mut p = pipeline(View::Picker);
    let zones = Zones::default();
    let mut shown = Shown::new();
    p.advance(|app| shown.apply(app, Some(&first)), &zones);
    let sent = p.advance(|app| shown.apply(app, Some(&second)), &zones);
    let bleed = 2 * ui::INK_BLEED;
    let list = Rect::new(
        LEFT - bleed,
        592 - bleed,
        WIDTH + 2 * bleed,
        1372 - 592 + bleed,
    );
    eq(sent.is_empty(), false)?;
    for u in &sent {
        eq((u.waveform, list.holds(u.area)), (Waveform::Gc16, true))?;
    }
    Ok(())
}

pub fn a_stale_cookbook_keeps_its_lists_and_loses_its_plan() -> Result<(), String> {
    let book = book(3, 2, 3, 5, false);
    let fresh = look(&book, 0, Scope::Home, 0);
    let stale = look(&book, 2, Scope::Home, 0);
    eq(fresh.plan.is_some(), true)?;
    eq((stale.plan.is_none(), stale.top), (true, 240))?;
    let (surface, app, _shown) = shown(&stale);
    let p = page(&surface);
    // BROWSE takes the first label's place, the three categories and "All recipes" follow it.
    eq(has_ink(&p, Rect::new(LEFT, 184, WIDTH, 56)), true)?;
    eq((0..4).all(|i| has_ink(&p, row(i, 240))), true)?;
    eq(
        has_ink(
            &p,
            Rect::new(LEFT, 240 + 4 * 72, WIDTH, 1372 - 240 - 4 * 72),
        ),
        false,
    )?;
    let say = app.global::<Picker>();
    eq(
        (
            say.get_plan_label().to_string(),
            say.get_plan_more().to_string(),
            say.get_plan_count(),
        ),
        (String::new(), String::new(), 0),
    )?;
    eq(ui::controls(&app).len(), 1 + 4)
}

pub fn no_categories_lists_the_recipes_under_browse_with_no_all_recipes_row() -> Result<(), String>
{
    let book = book(0, 0, 0, 4, false);
    let said = look(&book, 0, Scope::Home, 0);
    eq(said.top, 240)?;
    let (surface, app, _shown) = shown(&said);
    let rows: Vec<String> = app
        .global::<Picker>()
        .get_rows()
        .iter()
        .map(|r| r.text.to_string())
        .filter(|t| !t.is_empty())
        .collect();
    eq(
        rows,
        ["Recipe 00", "Recipe 01", "Recipe 02", "Recipe 03"]
            .map(String::from)
            .to_vec(),
    )?;
    let p = page(&surface);
    eq((0..4).all(|i| has_ink(&p, row(i, 240))), true)?;
    // No count at the right of a recipe.
    eq(has_ink(&p, Rect::new(1100, 240, 272, 4 * 72)), false)
}

pub fn a_category_shows_back_its_name_and_its_recipes_from_the_first_row() -> Result<(), String> {
    let book = book(3, 2, 3, 6, false);
    let said = look(&book, 0, Scope::Category(1), 0);
    eq((said.top, said.back(), said.title), (184, true, "Soups"))?;
    let (surface, app, _shown) = shown(&said);
    let p = page(&surface);
    eq((0..2).all(|i| has_ink(&p, row(i, 184))), true)?;
    eq(
        has_ink(
            &p,
            Rect::new(LEFT, 184 + 2 * 72, WIDTH, 1372 - 184 - 2 * 72),
        ),
        false,
    )?;
    let controls: Vec<Rect> = ui::controls(&app).iter().map(|c| c.drawn).collect();
    eq(
        (
            controls.contains(&BACK),
            controls.contains(&CLOSE),
            controls.len(),
        ),
        (true, true, 4),
    )?;
    // The title follows Back.
    let title = p
        .crop(Rect::new(144, 32, 600, 128))
        .ink()
        .ok_or("no title")?;
    eq((160..=172).contains(&(144 + title.x)), true)
}

pub fn a_partial_cookbook_has_the_cloud_off_mark_after_the_title() -> Result<(), String> {
    let title = Rect::new(32, 32, 1340, 128);
    let whole = look(&book(0, 0, 3, 3, false), 0, Scope::Home, 0);
    let partial = look(&book(0, 0, 3, 3, true), 0, Scope::Home, 0);
    let (surface, _app, _shown) = shown(&whole);
    let plain = page(&surface).crop(title).ink().ok_or("no title")?;
    let (surface, _app, _shown) = shown(&partial);
    let marked = page(&surface).crop(title).ink().ok_or("no title")?;
    // The mark adds a 56 px icon and a gap to the title's ink, and nothing before it.
    eq(
        (
            marked.x,
            marked.right() > plain.right() + 16,
            marked.h >= plain.h,
        ),
        (plain.x, true, true),
    )?;
    eq(marked.right() <= plain.right() + 16 + 56 + 4, true)
}

pub fn a_tap_on_a_meal_a_row_and_the_pager_says_which() -> Result<(), String> {
    let book = book(3, 2, 11, 5, false);
    let said = look(&book, 0, Scope::Home, 0);
    let (surface, app, _shown) = shown(&said);
    let taps = taps_of(&app);
    let log = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
    let say = app.global::<Picker>();
    let l = log.clone();
    say.on_planned(move |i| l.borrow_mut().push(format!("planned {i}")));
    let l = log.clone();
    say.on_picked(move |i| l.borrow_mut().push(format!("picked {i}")));
    let l = log.clone();
    say.on_next(move || l.borrow_mut().push("next".into()));
    let l = log.clone();
    say.on_previous(move || l.borrow_mut().push("previous".into()));
    let l = log.clone();
    say.on_closed(move || l.borrow_mut().push("closed".into()));
    for r in [
        row(1, 240),
        row(4, 592),
        Rect::new(772, 1260, 112, 112),
        CLOSE,
    ] {
        let (x, y) = centre(r);
        surface.press(x, y);
        surface.release(x, y);
    }
    eq(
        log.borrow().clone(),
        ["planned 1", "picked 4", "next", "closed"]
            .map(String::from)
            .to_vec(),
    )?;
    eq(taps.borrow().clone(), vec!["close".to_string()])
}

pub fn the_gallery_shows_the_picker_with_its_sample_cookbook() -> Result<(), String> {
    eq(
        ui::gallery::views()
            .iter()
            .any(|&(n, v)| n == "picker" && v == View::Picker),
        true,
    )?;
    let (surface, app) = {
        let (surface, app) = render::Surface::new(render::E1003, ui::app);
        ui::gallery::show(&app, View::Picker);
        app.show().unwrap();
        (surface, app)
    };
    let say = app.global::<Picker>();
    eq(
        (
            say.get_title().to_string(),
            say.get_plan_count(),
            say.get_partial(),
            say.get_pages(),
            say.get_top(),
        ),
        ("What's cooking?".into(), 3, true, 2, 592.0),
    )?;
    eq(has_ink(&page(&surface), PAGER), true)
}

pub fn the_picker_s_room_is_the_page_s_tokens() -> Result<(), String> {
    let (_surface, app) = show(View::Picker);
    let place = app.global::<ui::CookingPlace>();
    let room = Room::E1003;
    eq(
        (place.get_weekday_y(), place.get_failure_y() + 56.0),
        (f32::from(room.top), f32::from(room.end)),
    )
}
