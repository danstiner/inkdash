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
    // Top 1 holds the clock, which has no outline.
    for s in slots(&app).into_iter().skip(1) {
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
    eq(given, ui::dashboard::WIDGETS.to_vec())?;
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

pub fn dashboard_golden() -> Result<(), String> {
    let (surface, app) = show(View::Dashboard);
    ui::dashboard::show_sample(&app);
    // As the panel draws it, the digits black and white.
    let cut = ui::cuts(&app);
    let zones = Zones {
        pictures: &[],
        cut: &cut,
    };
    golden!(golden::Image::of(&surface.render(&zones)), "dashboard")
}

/// A twelve-hour home and a 24-hour one, the way the add-on writes them.
fn homes() -> [Option<protocol::Locale<'static>>; 2] {
    use protocol::{ClockFormat, HourFormat, Locale, Period, TimeFormat};
    const PERIODS: [Period; 2] = [
        Period {
            from: 0,
            label: "am",
        },
        Period {
            from: 720,
            label: "pm",
        },
    ];
    [
        None,
        Some(Locale {
            time: TimeFormat {
                pattern: "{h}:{mm} {p}",
                with_weekday: "{E} {h}:{mm} {p}",
                periods: PERIODS[..].into(),
                clock: ClockFormat {
                    hours: HourFormat::h,
                    separator: ":",
                },
            },
            ..Locale::FALLBACK
        }),
    ]
}

/// No minute of the day draws wider than the widest time of its length, by what the Display
/// style measures for the whole string.
pub fn no_time_is_wider_than_the_widest() -> Result<(), String> {
    let (_surface, app) = show(View::Dashboard);
    let mut cache = ui::clock::Widest::new(app.measure_clock_digits());
    for home in homes() {
        for minute in 0..1440 {
            let time = ui::clock::time(home.as_ref(), minute);
            let widest = cache.of(home.as_ref(), time.chars().count()).to_string();
            let (width, most) = (app.display_width(&time), app.display_width(&widest));
            if width > most + 0.01 {
                return Err(format!("{time} is {width} px, {widest} is {most} px"));
            }
        }
    }
    Ok(())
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
