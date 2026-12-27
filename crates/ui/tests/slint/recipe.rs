//! The recipe page, drawn: what a tick and a page turn send to the panel.

use golden::eq;
use protocol::cooking::{Ingredient, Recipe, RecipeId, Step};
use render::{Rect, Waveform, Zones};
use ui::View;
use ui::recipe_page::{Column, Page};

use crate::looks::pipeline;

/// The two columns, from their label rows' end to the bottom margin.
const INGREDIENTS: Rect = Rect::new(32, 240, 560, 1372 - 240);
const METHOD: Rect = Rect::new(656, 240, 716, 1372 - 240);

fn leak<T>(items: Vec<T>) -> &'static [T] {
    Box::leak(items.into_boxed_slice())
}

/// A recipe of `ingredients` rows, a heading first, and `steps` parts, two chips under every
/// fourth.
pub fn recipe(ingredients: usize, steps: usize) -> Recipe<'static> {
    let name = |what: &str, i: usize| -> &'static str { Box::leak(format!("{what} {i}").into()) };
    let rows = (0..ingredients).map(|i| Ingredient {
        heading: i == 0,
        quantity: if i == 0 { "" } else { "1 cup" },
        text: name("flour", i),
    });
    let parts = (0..steps).map(|i| Step {
        heading: false,
        continues: false,
        text: name(
            "Stir the pot well, and keep stirring until it is smooth, then taste it. Part",
            i,
        ),
        durations: if i % 4 == 3 { &[300, 7200][..] } else { &[] }.into(),
    });
    Recipe {
        id: RecipeId([5; 16]),
        etag: 1,
        name: "Pasta",
        meta: "Serves 4",
        ingredients: leak(rows.collect()).into(),
        steps: leak(parts.collect()).into(),
        more: 0,
    }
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

/// `area` grown by what an update may bleed over.
fn near(area: Rect) -> Rect {
    let bleed = 2 * ui::INK_BLEED;
    Rect::new(
        area.x - bleed,
        area.y - bleed,
        area.w + 2 * bleed,
        area.h + 2 * bleed,
    )
}

pub fn a_tick_is_one_du_update_in_its_box_and_a_second_look_sends_nothing() -> Result<(), String> {
    let r = recipe(30, 6);
    let mut p = pipeline(View::RecipePage);
    let mut page = Page::new(p.next());
    page.open(p.next(), &r, None);
    page.show(p.next(), &r, None);
    let cut = ui::cuts(p.next());
    let zones = Zones {
        pictures: &[],
        cut: &cut,
    };
    p.first(&zones);
    // Row 0 is a heading and row 1 the first with a box, 56 px down.
    let row = Rect::new(INGREDIENTS.x, INGREDIENTS.y + 56, INGREDIENTS.w, 72);
    page.tick(1);
    let ticked = sent(&mut p, &zones, |app| page.show(app, &r, None));
    eq(ticked.len(), 1)?;
    eq(
        (ticked[0].1, near(row).holds(ticked[0].0)),
        (Waveform::Du, true),
    )?;
    eq(ticked[0].0.w <= 36 + 4 * ui::INK_BLEED, true)?;
    eq(
        sent(&mut p, &zones, |app| page.show(app, &r, None)).is_empty(),
        true,
    )
}

pub fn a_page_turn_is_gc16_over_its_own_column() -> Result<(), String> {
    let r = recipe(30, 40);
    let mut p = pipeline(View::RecipePage);
    let mut page = Page::new(p.next());
    page.open(p.next(), &r, None);
    page.show(p.next(), &r, None);
    let zones = Zones::default();
    p.first(&zones);
    for (column, area) in [(Column::Steps, METHOD), (Column::Ingredients, INGREDIENTS)] {
        page.turn(column, true);
        let turned = sent(&mut p, &zones, |app| page.show(app, &r, None));
        eq(turned.is_empty(), false)?;
        for (sent, waveform) in turned {
            eq((waveform, near(area).holds(sent)), (Waveform::Gc16, true))?;
        }
    }
    Ok(())
}
