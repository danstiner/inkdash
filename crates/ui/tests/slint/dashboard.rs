use golden::{eq, golden};
use render::Rect;
use slint::ComponentHandle;
use ui::View;

use crate::{MARGIN, SPAN, STEP, cell, ink_inside, page, show, sized, taps_of, whole};

/// The seven slots of the grid layout, from the app's own `Grid`: three on top, four cards.
pub fn slots(app: &ui::App) -> Vec<Rect> {
    let g = app.global::<ui::Grid>();
    let at = |column: i32, span: i32, y: f32, h: f32| {
        Rect::new(
            g.invoke_left(column) as u16,
            y as u16,
            g.invoke_span(span) as u16,
            h as u16,
        )
    };
    let top = [0, 4, 8].map(|c| at(c, 4, g.get_top_y(), g.get_top_height()));
    let cards = [0, 3, 6, 9].map(|c| at(c, 3, g.get_cards_y(), g.get_card_height()));
    top.into_iter().chain(cards).collect()
}

pub fn the_slots_sit_on_the_grid() -> Result<(), String> {
    let (surface, app) = show(View::Dashboard);
    // No widget in any slot: seven stand-ins.
    app.set_widgets(Default::default());
    let p = page(&surface);
    for s in slots(&app) {
        // A stand-in's outline is its slot, no more and no less.
        eq(ink_inside(&p, s)?, whole(s))?;
    }
    Ok(())
}

/// The slots in pixels: three of 560 x 1052 at y 32, four of 404 x 224 at y 1148.
pub fn the_slots_have_these_places() -> Result<(), String> {
    let (_surface, app) = show(View::Dashboard);
    let top = |k: u16| Rect::new(MARGIN + k * STEP, MARGIN, SPAN, 1052);
    let card = |k: u16| Rect::new(MARGIN + k * 468, 1148, 404, 224);
    eq(
        slots(&app),
        vec![top(0), top(1), top(2), card(0), card(1), card(2), card(3)],
    )
}

pub fn the_blocks_fill_the_screen() -> Result<(), String> {
    let (_surface, app) = show(View::Dashboard);
    let (g, s) = (app.global::<ui::Grid>(), app.global::<ui::Screen>());
    eq(
        g.get_top_y() + g.get_top_height() + g.get_block_gap(),
        g.get_cards_y(),
    )?;
    eq(
        g.get_cards_y() + g.get_card_height() + g.get_margin(),
        s.get_height(),
    )?;
    // Multiples of 8, but the two heights the card row leaves over: only x and width are
    // constrained, so these are on the panel's 4.
    for v in [g.get_top_y(), g.get_card_height(), g.get_block_gap()] {
        eq(v % 8.0, 0.0)?;
    }
    for v in [g.get_top_height(), g.get_cards_y()] {
        eq(v % 4.0, 0.0)?;
    }
    let slots = slots(&app);
    let edge = s.get_width() - g.get_margin();
    eq(
        (slots[2].right() as f32, slots[6].right() as f32),
        (edge, edge),
    )
}

/// `test-columns` is a test-only layout (one wide stand-in); `ui::layouts()` does not list it.
pub fn a_layout_is_picked_by_name() -> Result<(), String> {
    eq(ui::layouts(), &["grid"][..])?;
    let (surface, app) = show(View::Dashboard);
    let grid = page(&surface);
    app.show_layout("no-such-layout");
    // An unknown name shows the first.
    eq(&page(&surface), &grid)?;
    app.set_layout("test-columns".into());
    if page(&surface) == grid {
        return Err("a second layout drew the same page".into());
    }
    app.set_layout("grid".into());
    eq(&page(&surface), &grid)
}

/// View::ReachWidget is a fixture widget with a control at its left edge, in a slot whose reach
/// is 24 on every side.
pub fn a_slots_reach_reaches_the_edge_control() -> Result<(), String> {
    let (surface, app) = show(View::ReachWidget);
    let taps = taps_of(&app);
    let b = cell((SPAN, 1052), 0);
    // Outside the widget, inside its slot's reach.
    surface.press(b.x - 12, b.y + b.h / 2);
    surface.release(b.x - 12, b.y + b.h / 2);
    eq(taps.borrow().clone(), vec!["edge".to_string()])
}

/// View::SizedWidgets is one stand-in with a 200-character name, in box 0.
pub fn a_widget_fills_any_slot() -> Result<(), String> {
    for size in [(272, 168), (404, 224), (SPAN, 1052)] {
        let (surface, _app) = sized(View::SizedWidgets, size);
        let (p, b) = (page(&surface), cell(size, 0));
        // The outline is the box, with nothing outside it.
        eq(ink_inside(&p, b)?, whole(b))?;
        // The name elides inside the outline.
        eq(
            p.crop(Rect::new(b.right() - 11, b.y + 2, 9, b.h - 4)).ink(),
            None,
        )?;
        p.crop(Rect::new(b.x + 2, b.y + 2, b.w - 13, 56))
            .ink()
            .map(|_| ())
            .ok_or("no name")?;
    }
    Ok(())
}

/// Top 1 is the masthead of the invented home.
pub fn dashboard_golden() -> Result<(), String> {
    let (surface, app) = show(View::Dashboard);
    ui::dashboard::show_invented(&app);
    golden!(page(&surface), "dashboard")
}
