//! The recipe page, drawn: that a tick is one DU inside its box, that a page turn changes one
//! column and sends GC16 over it alone, that a 48-part recipe pages with every part on one page,
//! what each tap says, and that a quantity too wide for its column wraps rather than being cut.

use golden::{Image, eq};
use render::{Rect, Waveform, Zones};
use slint::{ComponentHandle, Model};
use ui::recipe_page::{Column, INGREDIENT_ITEMS, Page, STEP_ITEMS};
use ui::{ItemKind, Recipe as Say, View};

use crate::looks::pipeline;
use crate::{centre, page, show};

use protocol::cooking::{Durations, Ingredient, List, Recipe, RecipeId, Step};

/// The two columns, from their label rows' end to the bottom margin.
const INGREDIENTS: Rect = Rect::new(32, 240, 560, 1372 - 240);
const METHOD: Rect = Rect::new(656, 240, 716, 1372 - 240);
/// Where an ingredient column starts, and its pagers' boxes.
const ITEMS_Y: u16 = 240;
const INGREDIENTS_PAGER: Rect = Rect::new(128, 1260, 368, 112);
const METHOD_PAGER: Rect = Rect::new(828, 1260, 368, 112);
/// A page that pages stops here; a pager is under it.
const PAGED_END: u16 = 1244;

fn leak<T>(items: Vec<T>) -> &'static [T] {
    Box::leak(items.into_boxed_slice())
}

/// A recipe of `ingredients` rows (a heading first when `headings`) and `steps` parts, a chip
/// under every fourth. Each text is its own number, so a page says which parts it holds.
fn recipe(ingredients: usize, headings: bool, steps: usize) -> Recipe<'static> {
    let name = |what: &str, i: usize| -> &'static str { Box::leak(format!("{what} {i}").into()) };
    let rows: Vec<Ingredient<'static>> = (0..ingredients)
        .map(|i| Ingredient {
            heading: headings && i % 12 == 0,
            quantity: if headings && i % 12 == 0 { "" } else { "1 cup" },
            text: name("flour", i),
        })
        .collect();
    let parts: Vec<Step<'static>> = (0..steps)
        .map(|i| Step {
            heading: false,
            continues: false,
            text: name(
                "Stir the pot well, and keep stirring until it is smooth, then taste it. Part",
                i,
            ),
            durations: if i % 4 == 3 {
                Durations::new(&[300, 7200]).unwrap()
            } else {
                Durations::new(&[]).unwrap()
            },
        })
        .collect();
    Recipe {
        id: RecipeId([5; 16]),
        rev: 1,
        name: "Pasta",
        meta: "Serves 4",
        photo: None,
        ingredients: List::from(leak(rows)),
        steps: List::from(leak(parts)),
        more: 0,
    }
}

/// The recipe page with `recipe` open on it.
fn shown(recipe: &Recipe<'static>) -> (render::Surface, ui::App, Page) {
    let (surface, app) = show(View::Recipe);
    let mut page = Page::new();
    page.open(&app, recipe, None);
    page.apply(&app, Some(recipe), None);
    (surface, app, page)
}

fn has_ink(p: &Image, r: Rect) -> bool {
    p.crop(r).ink().is_some()
}

/// The area each update covers, with its waveform.
fn sent(
    p: &mut render::Pipeline<ui::App>,
    zones: &Zones<'_>,
    change: impl FnOnce(&ui::App),
) -> Vec<(Rect, Waveform)> {
    p.advance(change, zones)
        .into_iter()
        .map(|u| (u.area, u.waveform))
        .collect()
}

pub fn a_tick_is_one_du_update_in_its_box_and_a_second_look_sends_nothing() -> Result<(), String> {
    let r = recipe(30, true, 6);
    let mut p = pipeline(View::Recipe);
    let mut page = Page::new();
    page.open(p.next(), &r, None);
    page.apply(p.next(), Some(&r), None);
    let cut = ui::cuts(p.next());
    let zones = Zones {
        pictures: &[],
        cut: &cut,
    };
    p.first(&zones);
    // Row 0 is a heading and row 1 the first with a box: 56 px down, 12 + 6 in its row.
    let row = Rect::new(32, ITEMS_Y + 56, 560, 72);
    eq(page.tick(&r, 0), false)?;
    eq(page.tick(&r, 1), true)?;
    let ticked = sent(&mut p, &zones, |app| page.apply(app, Some(&r), None));
    eq(ticked.len(), 1)?;
    let bleed = 2 * ui::INK_BLEED;
    let near = Rect::new(
        row.x - bleed,
        row.y - bleed,
        row.w + 2 * bleed,
        row.h + 2 * bleed,
    );
    eq((ticked[0].1, near.holds(ticked[0].0)), (Waveform::Du, true))?;
    eq(ticked[0].0.w <= 36 + 2 * bleed, true)?;
    // The same look again, and the tick taken back, which is one DU too.
    eq(
        sent(&mut p, &zones, |app| page.apply(app, Some(&r), None)).is_empty(),
        true,
    )?;
    eq(page.tick(&r, 1), true)?;
    let back = sent(&mut p, &zones, |app| page.apply(app, Some(&r), None));
    eq((back.len(), back[0].1), (1, Waveform::Du))
}

pub fn a_page_turn_changes_one_column_and_sends_gc16_over_it_alone() -> Result<(), String> {
    let r = recipe(30, false, 40);
    let (surface, app, mut page) = shown(&r);
    let (ingredient_pages, step_pages) = {
        let say = app.global::<Say>();
        (say.get_ingredients_pages(), say.get_steps_pages())
    };
    eq((ingredient_pages > 1, step_pages > 1), (true, true))?;
    let before = crate::page(&surface);
    eq(page.turn(Column::Steps, true), true)?;
    eq(page.pages(), (0, 1))?;
    page.apply(&app, Some(&r), None);
    let changed = crate::page(&surface)
        .changed_from(&before)
        .ok_or("a turn changed nothing")?;
    let method = Rect::new(METHOD.x, METHOD.y, METHOD.w, 1372 - METHOD.y);
    eq((changed, method.holds(changed)), (changed, true))?;
    eq(app.global::<Say>().get_steps_page(), 2)?;
    eq(app.global::<Say>().get_ingredients_page(), 1)?;

    // The same turns on a pipeline: the method's, and then the ingredients'.
    let mut p = pipeline(View::Recipe);
    let mut page = Page::new();
    page.open(p.next(), &r, None);
    page.apply(p.next(), Some(&r), None);
    let zones = Zones::default();
    p.first(&zones);
    let bleed = 2 * ui::INK_BLEED;
    for (column, area) in [(Column::Steps, METHOD), (Column::Ingredients, INGREDIENTS)] {
        let list = Rect::new(
            area.x - bleed,
            area.y - bleed,
            area.w + 2 * bleed,
            1372 - area.y + bleed,
        );
        eq(page.turn(column, true), true)?;
        let turned = sent(&mut p, &zones, |app| page.apply(app, Some(&r), None));
        eq(turned.is_empty(), false)?;
        for (area, waveform) in turned {
            eq((waveform, list.holds(area)), (Waveform::Gc16, true))?;
        }
    }
    // Past the last page a turn does nothing, and back from the first neither.
    while page.turn(Column::Ingredients, true) {}
    let last = page.pages().0;
    eq(last > 0, true)?;
    eq(page.turn(Column::Ingredients, true), false)?;
    eq(page.pages().0, last)?;
    while page.turn(Column::Ingredients, false) {}
    eq(page.pages().0, 0)?;
    eq(page.turn(Column::Ingredients, false), false)
}

pub fn a_48_part_recipe_pages_with_every_part_on_exactly_one_page_in_order() -> Result<(), String> {
    let r = recipe(40, true, 48);
    let (surface, app, mut page) = shown(&r);
    let say = app.global::<Say>();
    let (pages, mut seen) = (say.get_steps_pages(), Vec::new());
    eq(pages > 2, true)?;
    for turn in 0..pages {
        let model = say.get_steps();
        let items: Vec<_> = model.iter().filter(|s| s.kind != ItemKind::None).collect();
        eq(items.is_empty(), false)?;
        eq(items.len() <= STEP_ITEMS, true)?;
        // A step ends above the pager's row, and nothing is drawn under it but the pager.
        let end = items.iter().map(|s| s.y + s.height).fold(0.0, f32::max);
        eq(end <= f32::from(PAGED_END - ITEMS_Y), true)?;
        seen.extend(items.iter().map(|s| s.text.to_string()));
        let p = crate::page(&surface);
        eq(
            has_ink(
                &p,
                Rect::new(METHOD.x, PAGED_END, METHOD.w, 1260 - PAGED_END),
            ),
            false,
        )?;
        eq(page.turn(Column::Steps, true), turn + 1 < pages)?;
        page.apply(&app, Some(&r), None);
    }
    let want: Vec<String> = r.steps.iter().map(|s| s.text.to_string()).collect();
    eq(seen, want)?;
    // The ingredients' rows are all there too, over their own pages.
    let (pages, mut rows) = (say.get_ingredients_pages(), Vec::new());
    eq(pages > 1, true)?;
    for _ in 0..pages {
        let model = say.get_ingredients();
        eq(
            model.iter().filter(|i| i.kind != ItemKind::None).count() <= INGREDIENT_ITEMS,
            true,
        )?;
        rows.extend(
            model
                .iter()
                .filter(|i| i.kind != ItemKind::None)
                .map(|i| i.row),
        );
        page.turn(Column::Ingredients, true);
        page.apply(&app, Some(&r), None);
    }
    eq(rows, (0..40).collect::<Vec<_>>())
}

pub fn a_quantity_too_wide_for_its_column_wraps_and_the_row_grows() -> Result<(), String> {
    let rows: &'static [Ingredient<'static>] = &[
        Ingredient {
            heading: false,
            quantity: "1 cup",
            text: "flour",
        },
        Ingredient {
            heading: false,
            quantity: "1 1/2 tablespoons",
            text: "flour",
        },
        Ingredient {
            heading: true,
            quantity: "",
            text: "For the sauce, a long and careful heading that wraps over lines",
        },
    ];
    let mut r = recipe(0, false, 1);
    r.ingredients = List::from(rows);
    let (_surface, app, _page) = shown(&r);
    let heights: Vec<f32> = app
        .global::<Say>()
        .get_ingredients()
        .iter()
        .filter(|i| i.kind != ItemKind::None)
        .map(|i| i.height)
        .collect();
    eq(heights[0], 72.0)?;
    eq(heights[1] > 72.0, true)?;
    eq(heights[2] >= 112.0, true)
}

pub fn a_method_heading_wraps_at_the_methods_width_and_not_the_ingredients() -> Result<(), String> {
    let (_surface, app) = show(View::Recipe);
    // The first words that wrap in the ingredients' 560 px: they still fit the method's 716.
    let mut text = String::new();
    while app.ingredient_heading_lines(&text) < 2 {
        text.push_str("Mix well ");
    }
    eq(app.step_heading_lines(&text), 1)?;
    let mut r = recipe(3, false, 2);
    let parts: &'static [Step<'static>] = leak(vec![
        Step {
            heading: true,
            continues: false,
            text: Box::leak(text.clone().into_boxed_str()),
            durations: Durations::new(&[]).unwrap(),
        },
        Step {
            heading: false,
            continues: false,
            text: "Stir.",
            durations: Durations::new(&[]).unwrap(),
        },
    ]);
    r.steps = List::from(parts);
    let mut page = Page::new();
    page.open(&app, &r, None);
    page.apply(&app, Some(&r), None);
    let heading = app
        .global::<Say>()
        .get_steps()
        .row_data(0)
        .ok_or("no step")?;
    eq((heading.kind, heading.height), (ItemKind::Heading, 56.0))
}

pub fn the_title_is_at_the_top_margin_with_the_meta_line_under_it() -> Result<(), String> {
    let r = recipe(3, false, 2);
    let (surface, _app, _page) = shown(&r);
    let p = page(&surface);
    // Title from y 32 to its descenders above the meta line, which has its own rows to 160.
    let title = p
        .crop(Rect::new(160, 24, 1200, 80))
        .ink()
        .ok_or("no title")?;
    let meta = p
        .crop(Rect::new(160, 104, 1200, 56))
        .ink()
        .ok_or("no meta")?;
    eq((title.y >= 8, 24 + title.y + title.h <= 104), (true, true))?;
    eq(104 + meta.y + meta.h <= 160, true)
}

pub fn the_taps_say_which_row_and_which_pager_and_a_chip_takes_none() -> Result<(), String> {
    let r = recipe(30, true, 40);
    let (surface, app, _page) = shown(&r);
    let log = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
    let say = app.global::<Say>();
    let l = log.clone();
    say.on_ticked(move |row| l.borrow_mut().push(format!("ticked {row}")));
    let l = log.clone();
    say.on_ingredients_next(move || l.borrow_mut().push("ingredients next".into()));
    let l = log.clone();
    say.on_steps_next(move || l.borrow_mut().push("steps next".into()));
    let l = log.clone();
    say.on_closed(move || l.borrow_mut().push("closed".into()));
    // Row 0 is a heading and takes no tap; row 2 is the second box, 72 px under the first.
    let heading = Rect::new(32, ITEMS_Y, 560, 56);
    let row = |at: u16| Rect::new(32, ITEMS_Y + 56 + 72 * at, 560, 72);
    let chip = {
        let steps = say.get_chips();
        let first = steps.row_data(0).ok_or("no chip")?;
        Rect::new(
            656 + 72 + first.x as u16,
            ITEMS_Y + first.y as u16,
            first.width as u16,
            56,
        )
    };
    // A pager's down chevron is the last 112 px of its box.
    let down = |r: Rect| centre(Rect::new(r.x + r.w - 112, r.y, 112, r.h));
    let points = [
        centre(heading),
        centre(row(1)),
        down(INGREDIENTS_PAGER),
        down(METHOD_PAGER),
        centre(chip),
        centre(Rect::new(1756, 40, 112, 112)),
    ];
    for (x, y) in points {
        surface.press(x, y);
        surface.release(x, y);
    }
    eq(
        log.borrow().clone(),
        ["ticked 2", "ingredients next", "steps next", "closed"]
            .map(String::from)
            .to_vec(),
    )?;
    // The controls: Back, Close, the boxes of the page's rows, one pager button a column; no
    // chip, no heading, and no two tap boxes meet.
    let controls = ui::controls(&app);
    let boxes = say
        .get_ingredients()
        .iter()
        .filter(|i| i.kind == ItemKind::Item)
        .count();
    eq(controls.len(), 2 + boxes + 2)?;
    for (i, a) in controls.iter().enumerate() {
        eq(a.tap.holds(a.drawn), true)?;
        for b in &controls[i + 1..] {
            eq(
                (a.drawn, b.drawn, a.tap.intersects(&b.tap)),
                (a.drawn, b.drawn, false),
            )?;
        }
    }
    eq(controls.iter().any(|c| c.drawn.intersects(&chip)), false)
}

pub fn the_gallery_shows_a_recipe_with_both_columns_paged() -> Result<(), String> {
    eq(
        ui::gallery::views()
            .iter()
            .any(|&(n, v)| n == "recipe" && v == View::Recipe),
        true,
    )?;
    let (surface, app) = render::Surface::new(render::E1003, ui::app);
    ui::gallery::show(&app, View::Recipe);
    app.show().unwrap();
    let say = app.global::<Say>();
    eq(
        say.get_title().to_string(),
        "Slow-braised short ribs with red wine".to_string(),
    )?;
    eq(
        (say.get_ingredients_pages() > 1, say.get_steps_pages() > 1),
        (true, true),
    )?;
    let p = page(&surface);
    eq(
        (has_ink(&p, INGREDIENTS_PAGER), has_ink(&p, METHOD_PAGER)),
        (true, true),
    )?;
    // The chips have a box and their words: ink in the method column's first step.
    eq(say.get_chips().iter().any(|c| c.shown), true)
}
