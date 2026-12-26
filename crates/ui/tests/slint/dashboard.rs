use golden::{eq, golden};
use render::{E1003, Rect, Surface, Zones};
use slint::ComponentHandle;
use ui::View;

use crate::{MARGIN, SPAN, STEP, cell, ink_inside, page, show, sized, taps_of, whole};

/// The nine slots of the overview layout, from the app's own `Grid`: two on top, three in the middle,
/// four at the bottom.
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
    let (y, h) = (g.get_top_y(), g.get_top_height());
    let top = [at(0, 8, y, h), at(8, 4, y, h)];
    let middle = [0, 4, 8].map(|c| at(c, 4, g.get_middle_y(), g.get_middle_height()));
    let bottom = [0, 3, 6, 9].map(|c| at(c, 3, g.get_bottom_y(), g.get_bottom_height()));
    top.into_iter().chain(middle).chain(bottom).collect()
}

pub fn the_slots_sit_on_the_grid() -> Result<(), String> {
    let (surface, app) = show(View::Dashboard);
    let p = page(&surface);
    // Top 1 and Top 2 hold widgets that have no outline, and draw nothing with no state.
    for s in slots(&app).into_iter().skip(2) {
        // A stand-in's outline is its slot, no more and no less.
        eq(ink_inside(&p, s)?, whole(s))?;
    }
    Ok(())
}

/// The slots in pixels: 1184 x 152 and 560 x 152 at y 32, three of 560 x 836 at y 248, four of
/// 404 x 224 at y 1148.
pub fn the_slots_have_these_places() -> Result<(), String> {
    let (_surface, app) = show(View::Dashboard);
    let top = [
        Rect::new(MARGIN, MARGIN, 1184, 152),
        Rect::new(MARGIN + 2 * STEP, MARGIN, SPAN, 152),
    ];
    let middle = |k: u16| Rect::new(MARGIN + k * STEP, 248, SPAN, 836);
    let bottom = |k: u16| Rect::new(MARGIN + k * 468, 1148, 404, 224);
    let mut places = top.to_vec();
    places.extend([middle(0), middle(1), middle(2)]);
    places.extend([bottom(0), bottom(1), bottom(2), bottom(3)]);
    eq(slots(&app), places)
}

pub fn the_blocks_fill_the_screen() -> Result<(), String> {
    let (_surface, app) = show(View::Dashboard);
    let (g, s) = (app.global::<ui::Grid>(), app.global::<ui::Screen>());
    eq(g.get_top_y(), g.get_margin())?;
    eq(
        g.get_top_y() + g.get_top_height() + g.get_block_gap(),
        g.get_middle_y(),
    )?;
    eq(
        g.get_middle_y() + g.get_middle_height() + g.get_block_gap(),
        g.get_bottom_y(),
    )?;
    eq(
        g.get_bottom_y() + g.get_bottom_height() + g.get_margin(),
        s.get_height(),
    )?;
    // Multiples of 8, but the two heights the bottom row leaves over: only x and width are
    // constrained, so these are on the panel's 4.
    for v in [
        g.get_top_height(),
        g.get_middle_y(),
        g.get_bottom_height(),
        g.get_block_gap(),
    ] {
        eq(v % 8.0, 0.0)?;
    }
    for v in [g.get_middle_height(), g.get_bottom_y()] {
        eq(v % 4.0, 0.0)?;
    }
    let slots = slots(&app);
    let edge = s.get_width() - g.get_margin();
    eq(
        [slots[1], slots[4], slots[8]].map(|s| s.right() as f32),
        [edge; 3],
    )
}

/// `test-columns` is a test-only layout (one wide stand-in); `ui::layouts()` does not list it.
pub fn a_layout_is_picked_by_name() -> Result<(), String> {
    eq(ui::layouts(), &["overview"][..])?;
    let (surface, app) = show(View::Dashboard);
    let grid = page(&surface);
    app.show_layout("no-such-layout");
    // An unknown name shows the first.
    eq(&page(&surface), &grid)?;
    app.set_layout("test-columns".into());
    if page(&surface) == grid {
        return Err("a second layout drew the same page".into());
    }
    app.set_layout("overview".into());
    eq(&page(&surface), &grid)
}

/// View::ReachWidget is a fixture widget with a control at its left edge, in a slot whose reach
/// is 24 on every side.
pub fn a_slots_reach_reaches_the_edge_control() -> Result<(), String> {
    let (surface, app) = show(View::ReachWidget);
    let taps = taps_of(&app);
    let b = cell((SPAN, 836), 0);
    // Outside the widget, inside its slot's reach.
    surface.press(b.x - 12, b.y + b.h / 2);
    surface.release(b.x - 12, b.y + b.h / 2);
    eq(taps.borrow().clone(), vec!["edge".to_string()])
}

/// View::SizedWidgets is one stand-in with a 200-character name, in box 0.
pub fn a_widget_fills_any_slot() -> Result<(), String> {
    for size in [
        (272, 168),
        (404, 224),
        (SPAN, 152),
        (1184, 152),
        (SPAN, 836),
    ] {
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

/// The overview's slots name their widgets by `App.widgets`, slot n by `widgets[n]`, in the
/// order of `protocol::overview`: top left to right, then middle, then bottom.
pub fn the_slots_take_their_widgets_in_protocol_order() -> Result<(), String> {
    use slint::Model;
    let (_surface, app) = show(View::Dashboard);
    let given: Vec<_> = app.get_widgets().iter().collect();
    eq(given, ui::slots::Layout::FRESH.widgets.to_vec())?;
    // A device that has seen no state says the same fresh layout.
    let mut kept = crate::Kept::new(&app);
    crate::say(&app, &ui::dashboard::Seen::default(), &mut kept);
    let given: Vec<_> = app.get_widgets().iter().collect();
    eq(given, ui::slots::Layout::FRESH.widgets.to_vec())?;
    let layout = include_str!("../../layouts/overview.slint");
    let field = |key: &str| -> Vec<String> {
        layout
            .lines()
            .filter_map(|l| l.trim().strip_prefix(key)?.strip_suffix(';'))
            .map(String::from)
            .collect()
    };
    let names = [
        "Top 1", "Top 2", "Middle 1", "Middle 2", "Middle 3", "Bottom 1", "Bottom 2", "Bottom 3",
        "Bottom 4",
    ];
    eq(field("name: "), names.map(|n| format!("\"{n}\"")).to_vec())?;
    let indexes = (0..9)
        .map(|n| format!("root.widgets[{n}]"))
        .collect::<Vec<_>>();
    eq(field("widget: "), indexes)
}

/// The state's slots with `widgets` placed in them, from the sample home's widgets.
fn placed(
    widgets: &[(protocol::SlotId, protocol::Widget<'static>)],
) -> protocol::DashState<'static> {
    let mut state = ui::dashboard::sample_state();
    state.slots = widgets
        .iter()
        .map(|&(id, widget)| protocol::Slot { id, widget })
        .collect::<Vec<_>>()
        .into();
    state
}

fn the_sample_widgets() -> (protocol::Widget<'static>, protocol::Widget<'static>) {
    let state = ui::dashboard::sample_state();
    let mut slots = state.slots.iter();
    (slots.next().unwrap().widget, slots.next().unwrap().widget)
}

fn kinds_after(state: &protocol::DashState<'_>) -> Vec<ui::WidgetKind> {
    use slint::Model;
    let (_surface, app) = show(View::Dashboard);
    let mut kept = crate::Kept::new(&app);
    let seen = crate::clock::seen(state, 0);
    crate::say(&app, &seen, &mut kept);
    app.get_widgets().iter().collect()
}

/// A bottom slot draws the actions widget with the buttons this build knows; a middle slot
/// does not draw it, and a state without it takes the buttons away.
pub fn a_bottom_slot_draws_the_buttons_the_state_lists() -> Result<(), String> {
    use protocol::overview::{BOTTOM_2, MIDDLE_1, TOP_1};
    use protocol::{Action, Widget};
    use slint::Model;
    const LISTED: [Action; 3] = [Action::Cook, Action::Unknown, Action::Cook];
    let actions = Widget::Actions(LISTED[..].into());
    let (_surface, app) = show(View::Dashboard);
    let mut kept = crate::Kept::new(&app);
    let state = placed(&[(BOTTOM_2, actions), (MIDDLE_1, actions)]);
    crate::say(&app, &crate::clock::seen(&state, 0), &mut kept);
    let kinds: Vec<_> = app.get_widgets().iter().collect();
    eq(
        (kinds[6], kinds[2]),
        (ui::WidgetKind::Actions, ui::WidgetKind::None),
    )?;
    // Two Cook buttons, none for the kind this build does not know. Bottom 2 starts at x = 500:
    // the first tap box reaches half the gutter before it, and the second starts a cell on.
    let lefts: Vec<_> = ui::controls(&app).iter().map(|c| c.tap.x).collect();
    eq(lefts, vec![500 - 32, 500 + 127])?;
    let (clock, _) = the_sample_widgets();
    let state = placed(&[(TOP_1, clock)]);
    crate::say(&app, &crate::clock::seen(&state, 0), &mut kept);
    eq(ui::controls(&app).len(), 0)
}

/// Each slot draws the kind the state puts there; the slots it leaves out are empty.
pub fn the_state_names_each_slots_widget() -> Result<(), String> {
    use protocol::overview::{TOP_1, TOP_2};
    use ui::WidgetKind::{Clock, None as N, Weather};
    let (clock, weather) = the_sample_widgets();
    let both = placed(&[(TOP_1, clock), (TOP_2, weather)]);
    eq(
        kinds_after(&both),
        vec![Clock, Weather, N, N, N, N, N, N, N],
    )?;
    // No weather: Top 2 is empty. The clock alone is the same.
    let clock_only = placed(&[(TOP_1, clock)]);
    eq(
        kinds_after(&clock_only),
        vec![Clock, N, N, N, N, N, N, N, N],
    )?;
    // An unknown kind leaves its slot empty.
    let unknown = placed(&[(TOP_1, clock), (TOP_2, protocol::Widget::Unknown)]);
    eq(kinds_after(&unknown), vec![Clock, N, N, N, N, N, N, N, N])?;
    // The weather in Middle 2, which cannot draw it, leaves Middle 2 empty, and Top 2 is empty
    // because the weather is not there.
    let misplaced = placed(&[(TOP_1, clock), (protocol::overview::MIDDLE_2, weather)]);
    eq(kinds_after(&misplaced), vec![Clock, N, N, N, N, N, N, N, N])?;
    // A layout other than the overview is not placed by the overview's slot numbers.
    let mut other = placed(&[(TOP_1, clock), (TOP_2, weather)]);
    other.layout = protocol::LayoutId(1);
    eq(kinds_after(&other), vec![N; 9])
}

/// Showing the same state again changes no row, so nothing is redrawn.
pub fn the_same_state_twice_changes_no_row() -> Result<(), String> {
    let (tracking, app) = render::Surface::tracking(E1003, ui::app);
    app.set_view(View::Dashboard);
    app.show().unwrap();
    tracking.settle();
    let mut kept = crate::Kept::new(&app);
    let state = ui::dashboard::sample_state();
    let seen = crate::clock::seen(&state, 9 * 60 + 41);
    crate::say(&app, &seen, &mut kept);
    tracking.settle();
    tracking.render_changed(&Zones::default());
    crate::say(&app, &seen, &mut kept);
    eq(tracking.render_changed(&Zones::default()).len(), 0)
}

pub fn dashboard_golden() -> Result<(), String> {
    let (surface, app) = show(View::Dashboard);
    ui::dashboard::Sample::new(&app).show(&app, ui::dashboard::SAMPLE_MINUTE);
    // As the panel draws it, the digits black and white.
    let cut = ui::cuts(&app);
    let zones = Zones {
        pictures: &[],
        cut: &cut,
    };
    golden!(golden::Image::of(&surface.render(&zones)), "dashboard")
}

/// Measuring text leaves the screen as it was and Slint with nothing to draw.
pub fn measuring_dirties_nothing() -> Result<(), String> {
    let (tracking, app) = Surface::tracking(E1003, ui::app);
    app.set_view(View::Dashboard);
    app.show().unwrap();
    tracking.settle();
    let advances = app.measure_clock_digits();
    app.display_width("10:08");
    eq(tracking.render_changed(&Zones::default()).len(), 0)?;
    // The ten digits are measured, and 8 is the widest.
    let widest = advances.0.iter().cloned().fold(0.0, f32::max);
    eq(advances.0[8], widest)
}
