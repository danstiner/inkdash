//! The recipe page, drawn: what crossing a row off and a page turn send to the panel.

use golden::eq;
use protocol::cooking::{Ingredient, Recipe, RecipeId, Step};
use render::{Rect, Waveform, Zones};
use ui::View;
use ui::recipe_page::{Column, Page};

use crate::looks::pipeline;

/// The two columns, from their label rows' end to the bottom margin.
const INGREDIENTS: Rect = Rect::new(32, 240, 404, 1372 - 240);
const METHOD: Rect = Rect::new(500, 240, 716, 1372 - 240);

fn leak<T>(items: Vec<T>) -> &'static [T] {
    Box::leak(items.into_boxed_slice())
}

/// A recipe of `ingredients` rows, a heading first, and `steps` parts, two chips under every
/// fourth.
pub fn recipe(ingredients: usize, steps: usize) -> Recipe<'static> {
    let name = |what: &str, i: usize| -> &'static str { Box::leak(format!("{what} {i}").into()) };
    let rows = (0..ingredients).map(|i| Ingredient {
        heading: i == 0,
        amount: if i == 0 { 0.0 } else { 1.0 },
        unit: if i == 0 { "" } else { "cup" },
        unit_plural: "",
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
        yields: 4.0,
        yield_text: "",
        times: "",
        ingredients: leak(rows.collect()).into(),
        steps: leak(parts.collect()).into(),
        more: 0,
        photo: None,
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

pub fn a_pressed_row_is_crossed_off_and_back_in_du_and_a_second_look_sends_nothing()
-> Result<(), String> {
    let r = recipe(30, 6);
    let mut p = pipeline(View::RecipePage);
    let mut page = Page::new(p.next());
    page.open(p.next(), &r, None);
    page.show(p.next(), &r, None);
    let zones = Zones::default();
    p.first(&zones);
    // Row 0 is a heading and row 1 the first that takes a press, 56 px down. A press inks the
    // row and 8 px each side.
    let row = Rect::new(
        INGREDIENTS.x - 8,
        INGREDIENTS.y + 56,
        INGREDIENTS.w + 16,
        72,
    );
    let pressed = ui::controls(p.next()).into_iter().find(|c| c.tap == row);
    eq(pressed.map(|c| c.drawn), Some(row))?;
    // The press's ink leaves its box black and white, as the runner does.
    p.black_and_white(row);
    for _ in 0..2 {
        page.tick(1);
        let crossed = sent(&mut p, &zones, |app| page.show(app, &r, None));
        eq(crossed.len(), 1)?;
        eq(
            (crossed[0].1, near(row).holds(crossed[0].0)),
            (Waveform::Du, true),
        )?;
    }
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
