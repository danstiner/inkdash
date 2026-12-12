use golden::{Case, Image, eq, golden};
use render::model::{Command, Model};
use render::{Cleanup, Controller, Look, Runner, send};
use render::{
    ControlBox, E1003, Frame, Panel, Pipeline, Rect, Surface, Update, Waveform, Work, Zones,
};

slint::slint! {
    #[edition = "1.19"]
    export component Scene inherits Window {
        background: white;
        width: 1872px;
        height: 1404px;
        Rectangle { x: 40px; y: 21px; width: 70px; height: 47px; background: black; }
        for n in 16: Rectangle {
            x: 240px + n * 24px;
            y: 240px;
            width: 24px;
            height: 96px;
            background: rgb(n * 17, n * 17, n * 17);
        }
        Rectangle { x: 240px; y: 400px; width: 96px; height: 96px; background: rgb(110, 110, 110); }
        Rectangle {
            x: 48px;
            y: 480px;
            width: 104px;
            height: 104px;
            border-radius: 52px;
            background: t.pressed ? black : white;
            border-width: 4px;
            border-color: black;
            t := TouchArea {}
        }
    }
}

slint::slint! {
    #[edition = "1.19"]
    import "../../../ui/fonts/ZenKakuGothicAntique-Bold.ttf";
    import "../../../ui/fonts/ShipporiMinchoB1-Bold.ttf";
    export component Pipe inherits Window {
        background: wash ? rgb(200, 200, 200) : white;
        width: 1872px;
        height: 1404px;
        default-font-family: "Zen Kaku Gothic Antique";
        in property <bool> lit;
        in property <bool> grey;
        in property <bool> wash;
        in property <bool> lit2;
        in property <bool> lit3;
        in property <bool> tint;
        in property <bool> side;
        in property <bool> gone;
        in property <string> note;
        in property <string> accent: "Å";
        in-out property <bool> toggled;
        Text { x: 800px; y: 100px; height: 40px; font-size: 32px; text: "Hello Hello Hello"; }
        Rectangle { x: 884px; y: 100px; width: 40px; height: 40px; background: lit ? black : white; }
        Rectangle { x: 910px; y: 130px; width: 40px; height: 40px; background: lit2 ? black : white; }
        Rectangle { x: 1000px; y: 300px; width: 64px; height: 64px; background: grey ? rgb(110, 110, 110) : white; }
        Text { x: 1200px; y: 300px; font-size: 32px; text: note; }
        // Ends 28 px above the Display box: its bleed takes in the ring, not the box.
        Rectangle { x: 1232px; y: 532px; width: 64px; height: 40px; background: lit3 ? black : white; }
        // Styled as the design's Display: 180 px, a 157 px line pitch, a 261 px box.
        Text {
            x: 1200px; y: 600px; height: 261px;
            font-family: "Shippori Mincho B1"; font-weight: 700; font-size: 180px;
            line-height-factor: 157 / (1.448 * 180);
            overflow: elide;
            text: accent;
        }
        Rectangle {
            x: 100px; y: 800px; width: 96px; height: 96px;
            background: toggled ? black : white;
            TouchArea { clicked => { toggled = !toggled; } }
        }
        Rectangle {
            x: 400px; y: 800px; width: 104px; height: 104px;
            border-radius: 52px; border-width: 4px; border-color: black;
            background: pad.pressed ? black : white;
            pad := TouchArea {}
        }
        // A grey bar over the pad's left edge, as a neighbour's change reaches a control.
        Rectangle {
            x: 340px; y: 840px; width: 80px; height: 40px;
            background: side ? rgb(110, 110, 110) : transparent;
        }
        // Grey content where the pad was, once it is gone.
        Rectangle {
            x: 460px; y: 860px; width: 30px; height: 30px;
            background: gone ? rgb(110, 110, 110) : transparent;
        }
        // A grey mark inside the pad, as a tick is inside a checkbox.
        Rectangle {
            x: 440px; y: 832px; width: 24px; height: 24px;
            background: tint ? rgb(110, 110, 110) : transparent;
        }
    }
}

slint::slint! {
    #[edition = "1.19"]
    export component Gap inherits Window {
        background: white;
        width: 1872px;
        height: 1404px;
        Rectangle { x: 404px; y: 1000px; width: 236px; height: 84px; background: rgb(110, 110, 110); }
        // One press turns both black: two rects with grey between them.
        Rectangle { x: 404px; y: 1000px; width: 24px; height: 24px; background: t.pressed ? black : white; }
        Rectangle { x: 600px; y: 1060px; width: 40px; height: 24px; background: t.pressed ? black : white; }
        t := TouchArea { x: 380px; y: 980px; width: 260px; height: 120px; }
    }
}

slint::slint! {
    #[edition = "1.19"]
    // Forty small squares far apart: each turns black on its own, with its own update.
    export component Dots inherits Window {
        background: white;
        width: 1872px;
        height: 1404px;
        in property <int> count;
        in property <bool> top;
        in property <bool> bottom;
        Rectangle { x: 0px; y: 0px; width: 1872px; height: 280px; background: top ? black : white; }
        Rectangle { x: 0px; y: 900px; width: 1872px; height: 500px; background: bottom ? black : white; }
        for n in 40: Rectangle {
            x: 40px + mod(n, 18) * 100px;
            y: 300px + floor(n / 18) * 100px;
            width: 20px;
            height: 20px;
            background: n < count ? black : white;
        }
    }
}

const GOLDENS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens");
const BOX: Rect = Rect::new(40, 21, 70, 47);
const RAMP: Rect = Rect::new(240, 240, 384, 96); // sixteen columns, 24 px each
const SQUARE: Rect = Rect::new(240, 400, 96, 96); // grey 110, between levels 6 and 7
const CONTROL: Rect = Rect::new(48, 480, 104, 104); // a circle, black while pressed

fn scene() -> (Surface, Scene) {
    let (surface, scene) = Surface::new(E1003, || Scene::new().unwrap());
    slint::ComponentHandle::show(&scene).unwrap();
    (surface, scene)
}

fn page(surface: &Surface, zones: &Zones) -> Image {
    Image::of(&surface.render(zones))
}

fn on_the_main_thread() -> Result<(), String> {
    (std::thread::current().name() == Some("main"))
        .then_some(())
        .ok_or("not on main".into())
}

fn a_rect_lands_on_its_pixels() -> Result<(), String> {
    let (surface, _scene) = scene();
    let corner = page(&surface, &Zones::default()).crop(Rect::new(0, 0, 200, 100));
    eq(corner.ink(), Some(BOX))?;
    eq(corner.is_black_and_white(), true)
}

fn the_ramp_is_sixteen_exact_levels() -> Result<(), String> {
    let (surface, _scene) = scene();
    let p = page(&surface, &Zones::default());
    for n in 0..16u16 {
        let column = p.crop(Rect::new(RAMP.x + 24 * n, RAMP.y, 24, RAMP.h));
        if column.grey.iter().any(|&g| g != 17 * n as u8) {
            return Err(format!("column {n}"));
        }
    }
    Ok(())
}

fn a_grey_between_levels_is_flat_until_a_picture_zone_dithers_it() -> Result<(), String> {
    let (surface, _scene) = scene();
    let flat = page(&surface, &Zones::default()).crop(SQUARE);
    eq(flat.grey.iter().all(|&g| g == 6 * 17), true)?;
    let dithered = page(
        &surface,
        &Zones {
            pictures: &[SQUARE],
            cut: &[],
        },
    )
    .crop(SQUARE);
    let has = |level: u8| dithered.grey.contains(&(level * 17));
    eq(
        (
            has(6),
            has(7),
            dithered.grey.iter().all(|&g| g == 6 * 17 || g == 7 * 17),
        ),
        (true, true, true),
    )
}

fn a_round_edge_is_grey_until_a_cut_zone_makes_it_black_and_white() -> Result<(), String> {
    let (surface, _scene) = scene();
    let soft = page(&surface, &Zones::default());
    if soft.crop(CONTROL).greys() == 0 {
        return Err("the circle's edge is not antialiased".into());
    }
    let cut = page(
        &surface,
        &Zones {
            pictures: &[],
            cut: &[CONTROL],
        },
    );
    eq(cut.crop(CONTROL).is_black_and_white(), true)?;
    eq(
        cut.changed_from(&soft).is_some_and(|r| CONTROL.holds(r)),
        true,
    )
}

fn a_press_stays_in_its_control_and_release_restores_it() -> Result<(), String> {
    let (surface, _scene) = scene();
    let before = page(&surface, &Zones::default());
    surface.press(100, 532);
    let changed = page(&surface, &Zones::default())
        .changed_from(&before)
        .ok_or("the press changed nothing")?;
    eq(CONTROL.holds(changed), true)?;
    surface.release(100, 532);
    eq(page(&surface, &Zones::default()), before)
}

fn zones_golden() -> Result<(), String> {
    let (surface, _scene) = scene();
    golden!(
        page(
            &surface,
            &Zones {
                pictures: &[RAMP, SQUARE],
                cut: &[]
            }
        ),
        "zones"
    )
}

/// The most ink reaches outside a box in these tests.
const BLEED: u16 = 24;
const LIT: Rect = Rect::new(884, 100, 40, 40);
const TAPPED: Rect = Rect::new(100, 800, 96, 96);

fn pipe() -> Pipeline<Pipe> {
    pipe_with(BLEED)
}

fn pipe_with(bleed: u16) -> Pipeline<Pipe> {
    Pipeline::new(E1003, bleed, || {
        let p = Pipe::new().unwrap();
        slint::ComponentHandle::show(&p).unwrap();
        p
    })
}

/// Pastes `updates` onto `frame`, a whole screen of levels, one a byte; `shown` is the kept
/// frame.
fn paste(frame: &mut [u8], updates: &[Update], shown: &Frame) {
    let w = usize::from(E1003.width);
    for u in updates {
        let levels = E1003.unpack(u.area.w, &shown.area(u.area));
        for (row, y) in (u.area.y..u.area.bottom()).enumerate() {
            let at = usize::from(y) * w + usize::from(u.area.x);
            let n = usize::from(u.area.w);
            frame[at..at + n].copy_from_slice(&levels[row * n..(row + 1) * n]);
        }
    }
}

/// A look's two sets of levels, one a byte: the kept frame's and the pressed frame's.
fn unpacked<T>(p: &Pipeline<T>, look: &Look) -> (Vec<u8>, Vec<u8>) {
    let unpack = |levels: Vec<u16>| E1003.unpack(look.area.w, &levels);
    (
        unpack(p.shown().area(look.area)),
        unpack(p.pressed().area(look.area)),
    )
}

fn on_the_grid(u: &Update) -> bool {
    u.area == u.area.aligned(&E1003)
}

fn a_change_gives_one_update_on_the_grid() -> Result<(), String> {
    let mut p = pipe();
    p.first(&Zones::default());
    let u = p.advance(|c| c.set_note("Hi".into()), &Zones::default());
    eq(u.len(), 1)?;
    eq(on_the_grid(&u[0]), true)?;
    let levels = E1003.unpack(u[0].area.w, &p.shown().area(u[0].area));
    eq(levels.iter().any(|&l| l != 15), true)?;
    eq(u[0].area.x >= 1184 && u[0].area.right() <= 1232 + 16, true)
}

fn a_black_and_white_change_is_du() -> Result<(), String> {
    let mut p = pipe();
    p.first(&Zones::default());
    let u = p.advance(|c| c.set_lit(true), &Zones::default());
    eq(u.len(), 1)?;
    eq(u[0].waveform, Waveform::Du)?;
    eq(u[0].area.holds(LIT) && LIT.x - u[0].area.x < 16, true)
}

fn a_change_that_ends_grey_is_gc16() -> Result<(), String> {
    let mut p = pipe();
    p.first(&Zones::default());
    let u = p.advance(|c| c.set_grey(true), &Zones::default());
    eq(u.len(), 1)?;
    eq(u[0].waveform, Waveform::Gc16)
}

fn only_changed_pixels_choose_the_waveform() -> Result<(), String> {
    let mut p = pipe();
    p.first(&Zones::default());
    let first = p.shown();
    // The box's area is widened to the grid and takes in antialiased text that stays.
    let beside = (100..140).any(|y| (880..884).any(|x| !matches!(first.level(x, y), 0 | 15)));
    eq(beside, true)?;
    let u = p.advance(|c| c.set_lit(true), &Zones::default());
    eq(u.len(), 1)?;
    eq(u[0].waveform, Waveform::Du)
}

/// Covers changes Slint does not mark dirty: the same value again, and none at all.
fn an_unchanged_redraw_gives_nothing() -> Result<(), String> {
    let mut p = pipe();
    p.first(&Zones::default());
    p.advance(|c| c.set_note("Hi".into()), &Zones::default());
    eq(
        p.advance(|c| c.set_note("Hi".into()), &Zones::default()),
        vec![],
    )?;
    // A change that Slint redraws but that moves no pixel: the same grey, from another source.
    eq(p.advance(|_| {}, &Zones::default()), vec![])
}

fn fresh(set: impl Fn(&Pipe)) -> Frame {
    let (surface, pipe) = Surface::new(E1003, || {
        let p = Pipe::new().unwrap();
        slint::ComponentHandle::show(&p).unwrap();
        p
    });
    set(&pipe);
    surface.render(&Zones::default())
}

fn three_updates_equal_a_fresh_render() -> Result<(), String> {
    let mut p = pipe();
    p.first(&Zones::default());
    let mut frame = p.shown().unpacked();
    for change in [
        (|c: &Pipe| c.set_lit(true)) as fn(&Pipe),
        |c| c.set_note("Hi".into()),
        |c| c.set_grey(true),
    ] {
        let updates = p.advance(change, &Zones::default());
        paste(&mut frame, &updates, p.shown());
    }
    let fresh = fresh(|c| {
        c.set_lit(true);
        c.set_note("Hi".into());
        c.set_grey(true);
    });
    eq(frame == fresh.unpacked(), true)
}

fn updates_sent_through_the_model_equal_a_fresh_render() -> Result<(), String> {
    let mut p = pipe();
    let mut m = Model::new(E1003);
    {
        let first = p.first(&Zones::default());
        send(&mut m, &first, p.shown())
    }
    .map_err(|f| format!("{f:?}"))?;
    for change in [
        (|c: &Pipe| c.set_lit(true)) as fn(&Pipe),
        |c| c.set_note("Hi".into()),
        |c| c.set_grey(true),
    ] {
        for u in p.advance(change, &Zones::default()) {
            send(&mut m, &u, p.shown()).map_err(|f| format!("{f:?}"))?;
        }
    }
    eq(
        m.panel.levels
            == fresh(|c| {
                c.set_lit(true);
                c.set_note("Hi".into());
                c.set_grey(true);
            })
            .levels,
        true,
    )
}

fn shown_follows_next() -> Result<(), String> {
    let mut p = pipe();
    p.first(&Zones::default());
    p.advance(|c| c.set_lit(true), &Zones::default());
    p.first(&Zones::default());
    let again = p.shown();
    eq(again.level(900, 110), 0)?;
    // And a second change is measured from there.
    let u = p.advance(|c| c.set_lit(false), &Zones::default());
    eq((u.len(), u[0].waveform), (1, Waveform::Du))?;
    // Drawing the grown area left Slint knowing only what changed, not a whole redraw.
    eq(u[0].area.w <= 64 && u[0].area.h <= 40, true)
}

fn a_change_over_most_of_the_screen_is_one_gc16_of_the_whole() -> Result<(), String> {
    let mut p = pipe();
    p.first(&Zones::default());
    let u = p.advance(|c| c.set_wash(true), &Zones::default());
    eq(u.len(), 1)?;
    eq((u[0].area, u[0].waveform), (E1003.screen(), Waveform::Gc16))?;
    eq(p.shown().levels == fresh(|c| c.set_wash(true)).levels, true)?;
    // Drawn twice: the first frame, then the change, once.
    eq(p.draws(), 2)?;
    // The frame holds the wash: the next change is measured from it.
    let u = p.advance(|c| c.set_lit(true), &Zones::default());
    eq((u.len(), u[0].waveform), (1, Waveform::Du))?;
    eq(u[0].area.w <= 64 && u[0].area.h <= 40, true)
}

/// What it loads is the kept frame, which is the page.
fn a_whole_update_is_the_screen() -> Result<(), String> {
    let mut p = pipe();
    let first = p.first(&Zones::default());
    eq(first.area, E1003.screen())?;
    let u = p.advance(|c| c.set_wash(true), &Zones::default());
    eq(u.len(), 1)?;
    eq(u[0].area, E1003.screen())?;
    eq(p.shown().levels == fresh(|c| c.set_wash(true)).levels, true)
}

fn a_small_change_still_diffs() -> Result<(), String> {
    let mut p = pipe();
    p.first(&Zones::default());
    let u = p.advance(|c| c.set_lit(true), &Zones::default());
    eq((u.len(), u[0].waveform), (1, Waveform::Du))?;
    eq(u[0].area.w <= 64 && u[0].area.h <= 40, true)?;
    eq(p.draws(), 2)?;
    // Two changes whose grown areas overlap are one update, not two.
    let u = p.advance(
        |c| {
            c.set_lit(false);
            c.set_lit2(true);
        },
        &Zones::default(),
    );
    eq(u.len(), 1)
}

fn a_tap_alone_is_drawn_by_the_next_advance() -> Result<(), String> {
    let mut p = pipe();
    p.first(&Zones::default());
    p.tap(140, 850);
    eq(p.next().get_toggled(), true)?;
    eq(p.shown().level(140, 850), 15)?;
    let u = p.advance(|_| {}, &Zones::default());
    eq((u.len(), u[0].waveform), (1, Waveform::Du))?;
    eq(u[0].area.holds(TAPPED) && u[0].area.w <= 112, true)?;
    eq(p.shown().level(140, 850), 0)?;
    // A second tap is measured from the first: back to paper.
    p.tap(140, 850);
    let u = p.advance(|_| {}, &Zones::default());
    eq((u.len(), u[0].waveform), (1, Waveform::Du))?;
    eq(p.shown().levels == fresh(|_| {}).levels, true)
}

/// Two taps leave the box as it was, but Slint draws it again.
fn a_redraw_that_moves_no_pixel_gives_nothing() -> Result<(), String> {
    let mut p = pipe();
    p.first(&Zones::default());
    p.tap(140, 850);
    p.tap(140, 850);
    eq(p.advance(|_| {}, &Zones::default()), vec![])?;
    eq(p.draws(), 2)
}

fn a_redraw_of_the_whole_screen_sends_only_what_changed() -> Result<(), String> {
    let change = |c: &Pipe| {
        c.set_wash(true);
        c.set_wash(false);
        c.set_lit(true);
    };
    // Slint marks the whole window dirty.
    let (surface, scene) = Surface::tracking(E1003, || {
        let p = Pipe::new().unwrap();
        slint::ComponentHandle::show(&p).unwrap();
        p
    });
    surface.settle();
    change(&scene);
    eq(surface.changed_areas(), vec![E1003.screen()])?;
    let mut p = pipe();
    p.first(&Zones::default());
    let u = p.advance(change, &Zones::default());
    eq((u.len(), u[0].waveform), (1, Waveform::Du))?;
    eq(
        u[0].area.holds(LIT) && u[0].area.w <= 64 && u[0].area.h <= 40,
        true,
    )
}

/// After changes by property and by tap, small and whole, each sent as it is given out.
fn shown_is_what_the_panel_shows() -> Result<(), String> {
    let mut p = pipe();
    let mut m = Model::new(E1003);
    {
        let first = p.first(&Zones::default());
        send(&mut m, &first, p.shown())
    }
    .map_err(|f| format!("{f:?}"))?;
    eq(p.shown().levels == m.panel.levels, true)?;
    for (n, change) in [
        (|c: &Pipe| c.set_grey(true)) as fn(&Pipe),
        |c| c.set_accent("A".into()),
        |c| c.set_wash(true),
        |c| c.set_note("Hi".into()),
        |c| c.set_wash(false),
        |_| {},
    ]
    .into_iter()
    .enumerate()
    {
        p.tap(140, 850);
        for u in p.advance(change, &Zones::default()) {
            send(&mut m, &u, p.shown()).map_err(|f| format!("{f:?}"))?;
        }
        if p.shown().levels != m.panel.levels {
            return Err(format!("after change {n}"));
        }
    }
    eq(
        m.panel.levels
            == fresh(|c| {
                c.set_grey(true);
                c.set_accent("A".into());
                c.set_note("Hi".into());
            })
            .levels,
        true,
    )
}

/// The note's text and room around it, and the grey square apart from it.
const NOTE: Rect = Rect::new(1184, 280, 256, 80);

fn in_a_cut_zone(p: &Pipeline<Pipe>) -> Result<(), String> {
    let levels = E1003.unpack(NOTE.w, &p.shown().area(NOTE));
    eq(levels.iter().all(|&l| l == 0 || l == 15), true)
}

fn text_in_a_cut_zone_changes_under_du() -> Result<(), String> {
    let mut p = pipe();
    let zones = Zones {
        pictures: &[],
        cut: &[NOTE],
    };
    p.first(&zones);
    let u = p.advance(|c| c.set_note("Hi".into()), &zones);
    eq(u.len(), 1)?;
    eq(u[0].waveform, Waveform::Du)?;
    in_a_cut_zone(&p)
}

fn a_zone_that_comes_is_drawn_again_in_du() -> Result<(), String> {
    let mut p = pipe();
    p.next().set_note("Hi".into());
    p.first(&Zones::default());
    let soft = p.shown().area(NOTE);
    let zones = Zones {
        pictures: &[],
        cut: &[NOTE],
    };
    let u = p.advance(|_| {}, &zones);
    eq(u.len(), 1)?;
    eq(u[0].waveform, Waveform::Du)?;
    eq(NOTE.holds(u[0].area) && on_the_grid(&u[0]), true)?;
    eq(p.shown().area(NOTE) != soft, true)?;
    in_a_cut_zone(&p)?;
    // Drawn once: the same zones again give nothing.
    eq(p.advance(|_| {}, &zones), vec![])
}

fn a_zone_that_goes_is_drawn_again_in_gc16() -> Result<(), String> {
    let mut p = pipe();
    p.next().set_note("Hi".into());
    let zones = Zones {
        pictures: &[],
        cut: &[NOTE],
    };
    p.first(&zones);
    let cut = p.shown().area(NOTE);
    let u = p.advance(|_| {}, &Zones::default());
    eq(u.len(), 1)?;
    eq(u[0].waveform, Waveform::Gc16)?;
    eq(p.shown().area(NOTE) != cut, true)?;
    eq(p.advance(|_| {}, &Zones::default()), vec![])
}

fn a_grey_change_apart_from_a_cut_change_is_its_own_update() -> Result<(), String> {
    let mut p = pipe();
    let zones = Zones {
        pictures: &[],
        cut: &[NOTE],
    };
    p.first(&zones);
    let mut u = p.advance(
        |c| {
            c.set_note("Hi".into());
            c.set_grey(true);
        },
        &zones,
    );
    u.sort_by_key(|u| u.area.x);
    eq(
        u.iter().map(|u| u.waveform).collect::<Vec<_>>(),
        vec![Waveform::Gc16, Waveform::Du],
    )?;
    eq(u[0].area.intersects(&u[1].area), false)
}

fn the_runner_draws_through_its_cuts() -> Result<(), String> {
    let make = || {
        let p = Pipe::new().unwrap();
        slint::ComponentHandle::show(&p).unwrap();
        p
    };
    let mut r = Runner::new(
        E1003,
        BLEED,
        make,
        |_| Vec::new(),
        |_| vec![NOTE],
        Model::new(E1003),
    )
    .map_err(|f| format!("{f:?}"))?;
    let before = r.controller().log.len();
    r.change(|c| c.set_note("Hi".into()));
    while !r.settled() {
        let sent = r.step().map_err(|f| format!("{f:?}"))?.sent;
        if !sent {
            Controller::wait(r.controller()).map_err(|f| format!("{f:?}"))?;
        }
    }
    let shows: Vec<_> = r.controller().log[before..]
        .iter()
        .filter_map(|(_, c)| match c {
            Command::Show(_, w) => Some(*w),
            _ => None,
        })
        .collect();
    eq(shows, vec![Waveform::Du])
}

const PAD: Rect = Rect::new(400, 800, 104, 104);

fn a_look_is_what_a_press_redraws_through_the_cut() -> Result<(), String> {
    let mut p = pipe();
    p.first(&Zones::default());
    let pad = ControlBox {
        drawn: PAD,
        tap: Rect::new(380, 780, 144, 144),
    };
    let looks = p.looks(&[pad]);
    let look = looks[0].as_ref().ok_or("no look")?;
    eq(
        look.area == look.area.aligned(&E1003) && PAD.aligned(&E1003).holds(look.area),
        true,
    )?;
    let (normal, pressed) = unpacked(&p, look);
    eq(pressed.iter().all(|&l| l == 0 || l == 15), true)?;
    eq(normal.iter().any(|&l| l != 0 && l != 15), true)?;
    // Asking again gives the same look, in the same pixels: the press was let go.
    let kept = p.pressed().area(look.area);
    let look = *look;
    eq(p.looks(&[pad])[0] == Some(look), true)?;
    eq(p.pressed().area(look.area) == kept, true)
}

/// A look is laid down whole: inside the clip box the pressed frame is the kept frame around
/// the control's ink, and nowhere else is it anything but the poison.
fn a_look_keeps_the_kept_frame_around_its_ink() -> Result<(), String> {
    // The box of `a_look_fills_what_slint_left_between_its_rects`: its press redraws less than
    // the clip box, which starts off the grid.
    let make = || {
        let g = Gap::new().unwrap();
        slint::ComponentHandle::show(&g).unwrap();
        g
    };
    let mut p = Pipeline::new(E1003, 0, make);
    p.first(&Zones::default());
    let drawn = Rect::new(399, 990, 224, 100);
    let clip = drawn.aligned(&E1003);
    let pad = ControlBox {
        drawn,
        tap: Rect::new(380, 980, 260, 120),
    };
    let looks = p.looks(&[pad]);
    let look = looks[0].as_ref().ok_or("no look")?;
    let (kept, pressed) = (p.shown(), p.pressed());
    let mut around = 0;
    for y in 0..E1003.height {
        for x in 0..E1003.width {
            let (k, q) = (kept.level(x, y), pressed.level(x, y));
            let in_clip = clip.contains(x, y);
            if !in_clip {
                eq((x, y, q), (x, y, 7))?;
            } else if !look.area.contains(x, y) {
                eq((x, y, q), (x, y, k))?;
                around += 1;
            } else if !drawn.contains(x, y) {
                // Beside the control's box, inside what was redrawn.
                eq(q == k || q == 0 || q == 15, true)?;
            }
        }
    }
    eq(look.area != clip && around > 0, true)
}

/// A press that redraws two rects with grey between them, in a box that is off the grid and
/// wider than what is redrawn: the look is what the rects and the cut make, on either panel.
fn a_look_fills_what_slint_left_between_its_rects() -> Result<(), String> {
    let mirrored = [
        E1003,
        Panel {
            mirror_x: false,
            ..E1003
        },
    ];
    for panel in mirrored {
        // Off the grid on both sides; its right edge cuts a word of the grey in the gap.
        let drawn = Rect::new(399, 990, 224, 100);
        let tap = Rect::new(380, 980, 260, 120);
        let make = || {
            let g = Gap::new().unwrap();
            slint::ComponentHandle::show(&g).unwrap();
            g
        };
        let mut p = Pipeline::new(panel, 0, make);
        p.first(&Zones::default());
        let looks = p.looks(&[ControlBox { drawn, tap }]);
        let look = looks[0].as_ref().ok_or("no look")?;
        let area = look.area;
        eq(drawn.aligned(&panel).x < area.x, true)?;
        let normal = panel.unpack(area.w, &p.shown().area(area));

        // The reference: the normal look, the cut, then each region Slint redraws.
        let (surface, _g) = Surface::tracking(panel, make);
        surface.settle();
        surface.press(tap.x + tap.w / 2, tap.y + tap.h / 2);
        let cut = [drawn];
        let regions = surface.render_changed(&Zones {
            pictures: &[],
            cut: &cut,
        });
        let inside = |r: Rect, x: u16, y: u16| r.holds(Rect::new(x, y, 1, 1));
        let mut cut_normal = normal.clone();
        for (i, level) in cut_normal.iter_mut().enumerate() {
            let (x, y) = (
                area.x + (i % usize::from(area.w)) as u16,
                area.y + (i / usize::from(area.w)) as u16,
            );
            if inside(drawn, x, y) {
                *level = if *level > 7 { 15 } else { 0 };
            }
        }
        let mut reference = cut_normal.clone();
        for (r, levels) in &regions {
            let levels = panel.unpack(r.w, levels);
            for y in r.y.max(area.y)..r.bottom().min(area.bottom()) {
                for x in r.x.max(area.x)..r.right().min(area.right()) {
                    reference
                        [usize::from(y - area.y) * usize::from(area.w) + usize::from(x - area.x)] =
                        levels[usize::from(y - r.y) * usize::from(r.w) + usize::from(x - r.x)];
                }
            }
        }
        let pressed = panel.unpack(area.w, &p.pressed().area(area));
        eq(pressed == reference, true)?;
        // Pixels no region redraws: the cut changes some, and leaves grey beyond the box as it was.
        let gap: Vec<usize> = (0..pressed.len())
            .filter(|&i| {
                let (x, y) = (
                    area.x + (i % usize::from(area.w)) as u16,
                    area.y + (i / usize::from(area.w)) as u16,
                );
                !regions.iter().any(|(r, _)| inside(*r, x, y))
            })
            .collect();
        eq(gap.is_empty(), false)?;
        eq(gap.iter().all(|&i| pressed[i] == cut_normal[i]), true)?;
        eq(gap.iter().any(|&i| cut_normal[i] != normal[i]), true)?;
        eq(
            gap.iter()
                .any(|&i| cut_normal[i] == normal[i] && normal[i] == 6),
            true,
        )?;
    }
    Ok(())
}

/// A look draws only inside its control's box: with the box over half the pad, the press is
/// drawn over that half alone, though it redraws the whole pad.
fn a_look_draws_only_inside_its_box() -> Result<(), String> {
    let pixels = |drawn: Rect| -> Result<(usize, Rect), String> {
        let mut p = pipe();
        p.first(&Zones::default());
        let before = p.work().pixels;
        let control = ControlBox { drawn, tap: PAD };
        let looks = p.looks(&[control]);
        let look = looks[0].as_ref().ok_or("no look")?;
        Ok((p.work().pixels - before, look.area))
    };
    let half = Rect::new(PAD.x, PAD.y, PAD.w / 2, PAD.h);
    let (whole, _) = pixels(PAD)?;
    let (part, area) = pixels(half)?;
    eq(half.aligned(&E1003).holds(area), true)?;
    eq(part < whole, true)
}

fn looks_walk_no_scene_and_keep_what_is_not_yet_drawn() -> Result<(), String> {
    let mut p = pipe();
    p.first(&Zones::default());
    p.tap(140, 850);
    let pad = ControlBox {
        drawn: PAD,
        tap: PAD,
    };
    eq(p.looks(&[pad, pad]).iter().all(Option::is_some), true)?;
    eq(p.looks(&[pad]).iter().all(Option::is_some), true)?;
    eq(p.draws(), 1)?;
    // The tap made before the looks is still drawn, and only it.
    let u = p.advance(|_| {}, &Zones::default());
    eq((u.len(), u[0].waveform), (1, Waveform::Du))?;
    eq(u[0].area.holds(TAPPED) && u[0].area.w <= 112, true)?;
    eq(
        p.shown().levels == fresh(|c| c.set_toggled(true)).levels,
        true,
    )
}

/// A wash between two levels, dithered by a picture zone that holds the pad and its surround.
fn a_look_over_a_picture_is_drawn_through_the_frame_s_zones() -> Result<(), String> {
    let picture = [Rect::new(384, 784, 144, 144)];
    let zones = Zones {
        pictures: &picture,
        cut: &[],
    };
    let mut p = pipe();
    p.next().set_wash(true);
    p.first(&zones);
    // Inset from the grid, so the look's area has a margin on each side.
    let drawn = Rect::new(PAD.x + 2, PAD.y, PAD.w - 4, PAD.h);
    let pad = ControlBox { drawn, tap: PAD };
    let looks = p.looks(&[pad]);
    let look = looks[0].as_ref().ok_or("no look")?;
    // Beside the drawn box the look is the frame's dither, pressed or not.
    let (normal, pressed) = unpacked(&p, look);
    let beside: Vec<usize> = (0..normal.len())
        .filter(|i| {
            let (x, y) = (
                (i % usize::from(look.area.w)),
                (i / usize::from(look.area.w)),
            );
            !drawn.contains(look.area.x + x as u16, look.area.y + y as u16)
        })
        .collect();
    let levels: Vec<u8> = beside.iter().map(|&i| normal[i]).collect();
    eq(levels.contains(&11) && levels.contains(&12), true)?;
    eq(beside.iter().all(|&i| pressed[i] == normal[i]), true)?;
    // Letting go drew the frame shown again, so nothing is left for `advance`.
    eq(p.advance(|_| {}, &zones), vec![])?;
    eq(p.draws(), 1)
}

fn a_look_never_clicks() -> Result<(), String> {
    let mut p = pipe();
    p.first(&Zones::default());
    let toggle = ControlBox {
        drawn: TAPPED,
        tap: TAPPED,
    };
    p.looks(&[toggle]);
    eq(p.advance(|_| {}, &Zones::default()), vec![])?;
    // Letting go brought the frame shown back, so nothing was left to draw.
    eq(p.draws(), 1)?;
    // The toggle is untouched: setting it still draws.
    p.first(&Zones::default());
    eq(p.shown().level(140, 850), 15)?;
    let u = p.advance(|c| c.set_toggled(true), &Zones::default());
    eq(u.len(), 1)?;
    eq(p.looks(&[toggle]).len(), 1)
}

fn a_place_where_a_press_redraws_nothing_has_no_look() -> Result<(), String> {
    let mut p = pipe();
    p.first(&Zones::default());
    let blank = Rect::new(1500, 1000, 64, 64);
    eq(
        p.looks(&[ControlBox {
            drawn: blank,
            tap: blank,
        }]),
        vec![None],
    )
}

fn the_first_change_after_an_empty_frame_is_only_its_area() -> Result<(), String> {
    let mut p = pipe();
    let u = p.advance(|c| c.set_lit(true), &Zones::default());
    eq(u.len(), 1)?;
    eq(u[0].area.w <= 64 && u[0].area.h <= 40, true)
}

/// Slint cuts text at its box only when the box is no taller than the line; in the design's
/// Display box an accent's ring is drawn above it. Those rows must be redrawn too.
fn a_spilled_accent_is_redrawn() -> Result<(), String> {
    const TOP: usize = 600;
    let w = usize::from(E1003.width);
    let above = |l: &[u8]| (400..TOP).any(|y| (1100..1700).any(|x| l[y * w + x] != 15));
    let with = fresh(|_| {}).unpacked();
    let without = fresh(|c| c.set_accent("A".into())).unpacked();
    eq(above(&with), true)?;
    eq(above(&without), false)?;
    let mut p = pipe();
    p.first(&Zones::default());
    let mut frame = p.shown().unpacked();
    let updates = p.advance(|c| c.set_accent("A".into()), &Zones::default());
    paste(&mut frame, &updates, p.shown());
    eq(frame == without, true)?;
    eq(above(&frame), false)
}

/// Why the bleed exists: without it only the element's box is redrawn and the ring stays.
fn without_a_bleed_the_ring_stays() -> Result<(), String> {
    let w = usize::from(E1003.width);
    let mut p = pipe_with(0);
    p.first(&Zones::default());
    let mut frame = p.shown().unpacked();
    let updates = p.advance(|c| c.set_accent("A".into()), &Zones::default());
    paste(&mut frame, &updates, p.shown());
    let fresh = fresh(|c| c.set_accent("A".into())).unpacked();
    eq(frame[579 * w..600 * w] != fresh[579 * w..600 * w], true)
}

fn a_draw_is_counted_as_one_walk_and_a_screen_of_pixels() -> Result<(), String> {
    let (surface, _scene) = scene();
    let before = surface.work();
    surface.render(&Zones::default());
    let (w, h) = (usize::from(E1003.width), usize::from(E1003.height));
    eq(
        Work {
            walks: surface.work().walks - before.walks,
            whole: surface.work().whole - before.whole,
            lines: surface.work().lines - before.lines,
            pixels: surface.work().pixels - before.pixels,
        },
        Work {
            walks: 1,
            whole: 1,
            lines: h,
            pixels: w * h,
        },
    )
}

fn a_probe_walk_blends_nothing() -> Result<(), String> {
    let (surface, _scene) = scene();
    let before = surface.work();
    surface.probe_walk();
    eq(surface.work().lines, before.lines)?;
    eq(surface.work().walks, before.walks + 1)?;
    surface.probe_blend(|_, _, _| {});
    eq(
        surface.work().lines - before.lines,
        usize::from(E1003.height),
    )?;
    eq(surface.work().pixels, before.pixels)
}

/// One walk finds a small change and one draws it, neither of the whole scene.
fn a_small_change_walks_the_scene_at_most_once() -> Result<(), String> {
    let mut p = pipe();
    p.first(&Zones::default());
    for (tap, change) in [
        (false, (|c: &Pipe| c.set_lit(true)) as fn(&Pipe)),
        (true, |_| {}),
        (false, |c| c.set_note("Hi".into())),
    ] {
        let before = p.work();
        if tap {
            p.tap(140, 850);
        }
        let u = p.advance(change, &Zones::default());
        let work = p.work();
        eq(u.len(), 1)?;
        eq(
            (work.walks - before.walks, work.whole - before.whole),
            (2, 0),
        )?;
        eq(
            work.lines - before.lines <= usize::from(TAPPED.h + 2 * BLEED),
            true,
        )?;
    }
    let fresh = fresh(|c| {
        c.set_lit(true);
        c.set_toggled(true);
        c.set_note("Hi".into());
    });
    eq(p.shown().levels == fresh.levels, true)
}

/// The ring of the Display's accent is above its box, and stays when a change redraws its rows.
fn a_part_is_drawn_with_the_ink_that_reaches_it() -> Result<(), String> {
    let w = usize::from(E1003.width);
    let mut p = pipe();
    p.first(&Zones::default());
    let u = p.advance(|c| c.set_lit3(true), &Zones::default());
    eq(u.len(), 1)?;
    let frame = p.shown().unpacked();
    // The redrawn rows above the Display's box, where only the ring inks.
    let ring = (579..596).any(|y| (1208..1320).any(|x| frame[y * w + x] != 15));
    eq(ring, true)?;
    eq(p.shown().levels == fresh(|c| c.set_lit3(true)).levels, true)
}

/// A redraw draws the screen once: one walk, one screen of pixels, one whole update.
fn a_redraw_walks_the_scene_once() -> Result<(), String> {
    let mut p = pipe();
    p.first(&Zones::default());
    let before = p.work();
    let u = p.redraw(|c| c.set_note("Hi".into()), &Zones::default());
    let (work, screen) = (
        p.work(),
        usize::from(E1003.width) * usize::from(E1003.height),
    );
    eq(
        (
            work.walks - before.walks,
            work.whole - before.whole,
            work.pixels - before.pixels,
        ),
        (1, 1, screen),
    )?;
    eq(u.is_empty(), false)?;
    let fresh = fresh(|c| c.set_note("Hi".into()));
    eq(p.shown().levels == fresh.levels, true)
}

/// A redraw between views that differ in a small part sends that part, not the screen; one that
/// changes nothing sends nothing; one that changes most of the screen sends it whole.
fn a_small_view_change_is_sent_as_areas() -> Result<(), String> {
    let mut p = pipe();
    p.first(&Zones::default());
    let u = p.redraw(|c| c.set_lit(true), &Zones::default());
    eq((u.len(), u[0].waveform), (1, Waveform::Du))?;
    eq(
        u[0].area.holds(LIT) && u[0].area.w <= 64 && u[0].area.h <= 40,
        true,
    )?;
    eq(p.redraw(|_| {}, &Zones::default()), vec![])?;
    let u = p.redraw(|c| c.set_wash(true), &Zones::default());
    eq((u.len(), u[0].area), (1, E1003.screen()))
}

/// The whole-screen buffer is the kept frame: a second redraw draws into the same allocation.
fn a_second_redraw_reuses_its_buffer() -> Result<(), String> {
    let mut p = pipe();
    p.first(&Zones::default());
    p.redraw(|c| c.set_note("Hi".into()), &Zones::default());
    let at = p.shown().levels.as_ptr();
    p.redraw(|c| c.set_grey(true), &Zones::default());
    eq(p.shown().levels.as_ptr() == at, true)
}

/// What a redraw's rows say to a controller, with the rows copied as they are given.
struct Fed {
    seen: Vec<u16>,
    readies: Vec<u16>,
}

impl Fed {
    fn new() -> Self {
        let words = E1003.screen().words() * usize::from(E1003.height);
        // The rows not given yet hold garbage.
        Self {
            seen: vec![0xDEAD; words],
            readies: Vec::new(),
        }
    }

    fn rows(&mut self, frame: &[u16], ready: u16) {
        let stride = E1003.screen().words();
        let from = self.readies.last().map_or(0, |&r| usize::from(r)) * stride;
        let to = usize::from(ready) * stride;
        self.seen[from..to].copy_from_slice(&frame[from..to]);
        self.readies.push(ready);
    }
}

/// Rows go to the controller once a turn is sure to be sent whole, never before: the rows
/// before that go with the first call, and the last call says every row is in.
fn a_whole_redraw_hands_its_rows_over_once_it_is_sure() -> Result<(), String> {
    let mut p = pipe();
    p.first(&Zones::default());
    let mut fed = Fed::new();
    let u = p.redraw_with(
        |c| c.set_wash(true),
        &Zones::default(),
        &mut |frame, ready| fed.rows(frame, ready),
    );
    eq(
        u.iter().map(|u| u.area).collect::<Vec<_>>(),
        vec![E1003.screen()],
    )?;
    // Every row changes, so half the screen is covered at row 701, whose rows are not final yet.
    eq(fed.readies.first(), Some(&701))?;
    eq(fed.readies.last(), Some(&E1003.height))?;
    eq(fed.readies.windows(2).all(|w| w[0] < w[1]), true)?;
    eq(fed.seen == p.shown().levels, true)
}

/// A turn that ends as areas hands no row over, so what it loads is as before.
fn a_small_redraw_hands_no_rows_over() -> Result<(), String> {
    let mut p = pipe();
    p.first(&Zones::default());
    let mut fed = Fed::new();
    let u = p.redraw_with(
        |c| c.set_lit(true),
        &Zones::default(),
        &mut |frame, ready| fed.rows(frame, ready),
    );
    eq((u.len(), fed.readies.len()), (1, 0))
}

/// The pipeline shown to a model: its first frame is sent, so memory and panel hold it.
fn sent_first(p: &mut Pipeline<Pipe>, m: &mut Model) -> Result<(), String> {
    let first = p.first(&Zones::default());
    send(m, &first, p.shown()).map_err(|f| format!("{f:?}"))
}

/// When the last row is in, the controller's memory holds what a load of the whole frame puts
/// there, and the log shows one load of the screen.
fn a_streamed_turn_leaves_memory_equal_to_a_whole_load() -> Result<(), String> {
    let (mut p, mut m) = (pipe(), Model::new(E1003));
    sent_first(&mut p, &mut m)?;
    let before = m.log.len();
    let (u, loaded) = m.stream(|rows| p.redraw_with(|c| c.set_wash(true), &Zones::default(), rows));
    eq(loaded, true)?;
    eq(
        u.iter().map(|u| u.area).collect::<Vec<_>>(),
        vec![E1003.screen()],
    )?;
    eq(m.memory.levels == p.shown().levels, true)?;
    let logged: Vec<_> = m.log[before..].iter().map(|(_, c)| *c).collect();
    eq(logged, vec![Command::Load(E1003.screen())])?;
    // The same turn sent plainly leaves the same memory.
    let (mut q, mut plain) = (pipe(), Model::new(E1003));
    sent_first(&mut q, &mut plain)?;
    let u = q.redraw(|c| c.set_wash(true), &Zones::default());
    send(&mut plain, &u[0], q.shown()).map_err(|f| format!("{f:?}"))?;
    eq(m.memory.levels == plain.memory.levels, true)
}

/// While a waveform runs the controller takes nothing, so the turn is drawn and not loaded.
fn a_turn_during_a_waveform_streams_nothing() -> Result<(), String> {
    let (mut p, mut m) = (pipe(), Model::new(E1003));
    sent_first(&mut p, &mut m)?;
    m.show(Rect::new(0, 0, 32, 4), Waveform::Du)
        .map_err(|f| format!("{f:?}"))?;
    let (kept, before) = (m.memory.levels.clone(), m.log.len());
    let (u, loaded) = m.stream(|rows| p.redraw_with(|c| c.set_wash(true), &Zones::default(), rows));
    eq((loaded, u.len(), m.log.len() == before), (false, 1, true))?;
    eq(m.memory.levels == kept, true)
}

fn commands<T>(r: &mut Runner<T, Model>, from: usize) -> Vec<Command> {
    r.controller().log[from..].iter().map(|(_, c)| *c).collect()
}

fn settle(r: &mut Runner<Pipe, Model>) -> Result<(), String> {
    while !r.settled() {
        if !r.step().map_err(|f| format!("{f:?}"))?.sent {
            Controller::wait(r.controller()).map_err(|f| format!("{f:?}"))?;
        }
    }
    Ok(())
}

fn runner() -> Result<Runner<Pipe, Model>, String> {
    let make = || {
        let p = Pipe::new().unwrap();
        slint::ComponentHandle::show(&p).unwrap();
        p
    };
    Runner::new(
        E1003,
        BLEED,
        make,
        |_| Vec::new(),
        |_| Vec::new(),
        Model::new(E1003),
    )
    .map_err(|f| format!("{f:?}"))
}

/// A page turn through the runner loads the screen once, as it draws, then shows it; the panel
/// ends on the page.
fn a_runner_turn_loads_the_screen_once_and_shows_it() -> Result<(), String> {
    let mut r = runner()?;
    let before = r.controller().log.len();
    r.redraw(|c| c.set_wash(true));
    settle(&mut r)?;
    let screen = E1003.screen();
    eq(
        commands(&mut r, before),
        vec![
            Command::Load(screen),
            Command::Table(false),
            Command::Show(screen, Waveform::Gc16),
            Command::Table(true),
        ],
    )?;
    let panel = r.controller().panel.levels.clone();
    eq(panel == r.shown().levels, true)?;
    eq(r.shown().levels == fresh(|c| c.set_wash(true)).levels, true)
}

/// A turn made while a waveform runs is loaded when its turn comes.
fn a_runner_turn_during_a_waveform_loads_when_it_can() -> Result<(), String> {
    let mut r = runner()?;
    r.change(|c| c.set_lit(true));
    // Step until its waveform is on the panel.
    while !matches!(r.controller().log.last(), Some((_, Command::Show(..)))) {
        r.step().map_err(|f| format!("{f:?}"))?;
    }
    eq(Controller::busy(r.controller()), true)?;
    let before = r.controller().log.len();
    r.redraw(|c| c.set_wash(true));
    eq(r.controller().log.len() == before, true)?;
    settle(&mut r)?;
    let screen = E1003.screen();
    let loads = |log: Vec<Command>| {
        log.into_iter()
            .filter(|c| *c == Command::Load(screen))
            .count()
    };
    eq(loads(commands(&mut r, before)), 1)?;
    let panel = r.controller().panel.levels.clone();
    eq(panel == r.shown().levels, true)
}

/// A runner with the pad as its one control.
fn pad_runner() -> Result<Runner<Pipe, Model>, String> {
    let make = || {
        let p = Pipe::new().unwrap();
        slint::ComponentHandle::show(&p).unwrap();
        p
    };
    let controls = |p: &Pipe| {
        let pad = ControlBox {
            drawn: PAD,
            tap: Rect::new(380, 780, 144, 144),
        };
        if p.get_gone() { vec![] } else { vec![pad] }
    };
    let (cuts, panel) = (|_: &Pipe| Vec::new(), E1003);
    Runner::new(panel, BLEED, make, controls, cuts, Model::new(panel)).map_err(|f| format!("{f:?}"))
}

fn finger(r: &mut Runner<Pipe, Model>, down: bool) {
    let now = r.controller().now();
    let at = (PAD.x + PAD.w / 2, PAD.y + PAD.h / 2);
    r.report(u8::from(down), down.then_some(at), now);
}

/// Steps until the last command is a show of `waveform`.
fn until_shown(r: &mut Runner<Pipe, Model>, waveform: Waveform) -> Result<(), String> {
    while !matches!(r.controller().log.last(), Some((_, Command::Show(_, w))) if *w == waveform) {
        if !r.step().map_err(|f| format!("{f:?}"))?.sent {
            Controller::wait(r.controller()).map_err(|f| format!("{f:?}"))?;
        }
    }
    Ok(())
}

/// `frame` with the pad black and white.
fn pad_thresholded(frame: &Frame) -> Vec<u16> {
    let mut levels = E1003.unpack(E1003.width, &frame.levels);
    for y in PAD.y..PAD.bottom() {
        for x in PAD.x..PAD.right() {
            let at = usize::from(y) * usize::from(E1003.width) + usize::from(x);
            levels[at] = if levels[at] > 7 { 15 } else { 0 };
        }
    }
    E1003.pack(E1003.width, &levels)
}

fn shows(r: &mut Runner<Pipe, Model>, from: usize) -> Vec<Waveform> {
    let log = &r.controller().log[from..];
    log.iter()
        .filter_map(|(_, c)| match c {
            Command::Show(_, w) => Some(*w),
            _ => None,
        })
        .collect()
}

/// The kept frame and the panel are black and white over a control from its press's ink, and its
/// release is DU.
fn a_control_is_black_and_white_from_the_ink_of_its_press() -> Result<(), String> {
    let mut r = pad_runner()?;
    eq(r.black_and_white_boxes().is_empty(), true)?;
    let before = r.controller().log.len();
    finger(&mut r, true);
    until_shown(&mut r, Waveform::Du)?;
    eq(r.black_and_white_boxes(), &[PAD][..])?;
    let calm = fresh(|_| {});
    eq(r.shown().levels == pad_thresholded(&calm), true)?;
    finger(&mut r, false);
    settle(&mut r)?;
    eq(shows(&mut r, before), vec![Waveform::Du, Waveform::Du])?;
    eq(r.controller().panel.levels == pad_thresholded(&calm), true)?;
    // The press's shape was drawn, and the release's: both inside the pad's area.
    eq(r.du_areas().areas(), &[PAD.aligned(&E1003)][..])?;
    eq(r.du_areas().whole(), false)
}

/// An update over a control after its touch and before its ink forgets the press: nothing is
/// made black and white, and the panel, which never showed the press, matches the kept frame.
fn a_press_forgotten_before_its_ink_leaves_the_control_antialiased() -> Result<(), String> {
    let mut r = pad_runner()?;
    r.change(|c| c.set_lit(true));
    until_shown(&mut r, Waveform::Du)?;
    finger(&mut r, true);
    r.change(|c| c.set_tint(true));
    finger(&mut r, false);
    settle(&mut r)?;
    eq(r.black_and_white_boxes().is_empty(), true)?;
    let expected = fresh(|c| {
        c.set_lit(true);
        c.set_tint(true);
    });
    eq(r.shown().levels == expected.levels, true)?;
    eq(r.controller().panel.levels == expected.levels, true)
}

/// A mark that appears inside a pressed box is drawn black or white, so its update is DU.
fn a_change_inside_a_pressed_box_is_du() -> Result<(), String> {
    let mut r = pad_runner()?;
    let before = r.controller().log.len();
    finger(&mut r, true);
    until_shown(&mut r, Waveform::Du)?;
    r.change(|c| c.set_tint(true));
    finger(&mut r, false);
    settle(&mut r)?;
    eq(shows(&mut r, before), vec![Waveform::Du; 3])?;
    let expected = pad_thresholded(&fresh(|c| c.set_tint(true)));
    eq(r.shown().levels == expected, true)?;
    eq(r.controller().panel.levels == expected, true)?;
    eq(r.black_and_white_boxes(), &[PAD][..])
}

/// A grey change that reaches a held control from outside its box is GC16: the release is too, and
/// the kept frame, black and white in the box and grey beyond it, is what both show.
fn a_grey_change_over_a_held_control_makes_its_release_gc16() -> Result<(), String> {
    let mut r = pad_runner()?;
    let before = r.controller().log.len();
    finger(&mut r, true);
    until_shown(&mut r, Waveform::Du)?;
    r.change(|c| c.set_side(true));
    finger(&mut r, false);
    settle(&mut r)?;
    eq(
        shows(&mut r, before),
        vec![Waveform::Du, Waveform::Gc16, Waveform::Gc16],
    )?;
    let expected = pad_thresholded(&fresh(|c| c.set_side(true)));
    eq(r.shown().levels == expected, true)?;
    eq(r.controller().panel.levels == expected, true)?;
    eq(r.controller().under_driven(), 0)?;
    eq(r.black_and_white_boxes(), &[PAD][..])
}

/// A change that sends the whole screen while a control is held: the box is antialiased again in
/// the kept frame, so the release, which shows it, is GC16.
fn a_whole_screen_advance_while_a_control_is_held_ends_with_the_page() -> Result<(), String> {
    let mut r = pad_runner()?;
    let before = r.controller().log.len();
    finger(&mut r, true);
    until_shown(&mut r, Waveform::Du)?;
    r.change(|c| c.set_wash(true));
    eq(r.black_and_white_boxes().is_empty(), true)?;
    finger(&mut r, false);
    settle(&mut r)?;
    let expected = fresh(|c| c.set_wash(true)).levels;
    eq(r.shown().levels == expected, true)?;
    eq(r.controller().panel.levels == expected, true)?;
    eq(r.controller().under_driven(), 0)?;
    eq(
        shows(&mut r, before),
        vec![Waveform::Du, Waveform::Gc16, Waveform::Gc16],
    )?;
    eq(
        (r.du_areas().areas().len(), r.du_areas().whole()),
        (0, false),
    )
}

/// What the pad runner shows once a cleanup is shown: the page antialiased, in the kept frame
/// and on the panel, with both lists empty and nothing under-driven.
fn is_clean(r: &mut Runner<Pipe, Model>, expected: &Frame) -> Result<(), String> {
    eq(r.shown().levels == expected.levels, true)?;
    eq(r.controller().panel.levels == expected.levels, true)?;
    eq(r.controller().under_driven(), 0)?;
    eq(r.black_and_white_boxes().is_empty(), true)?;
    eq(
        (r.du_areas().areas().len(), r.du_areas().whole()),
        (0, false),
    )
}

/// After a press, ticks and a GC16 over the pressed box, a cleanup leaves both lists empty
/// and the kept frame equal to a fresh antialiased render.
fn a_cleanup_after_presses_ticks_and_a_gc16_leaves_both_lists_empty() -> Result<(), String> {
    let mut r = pad_runner()?;
    finger(&mut r, true);
    until_shown(&mut r, Waveform::Du)?;
    finger(&mut r, false);
    settle(&mut r)?;
    r.change(|c| c.set_lit(true));
    settle(&mut r)?;
    // A grey bar reaching the box is a GC16 that does not end it.
    r.change(|c| c.set_side(true));
    settle(&mut r)?;
    r.change(|c| c.set_lit2(true));
    settle(&mut r)?;
    eq(r.black_and_white_boxes(), &[PAD][..])?;
    eq(r.du_areas().areas().is_empty(), false)?;
    let done = r.clean_up(&[]);
    // The pad with the bar that reaches it, and the two marks that overlap.
    eq(done, Cleanup::Areas(2))?;
    settle(&mut r)?;
    let expected = fresh(|c| {
        c.set_lit(true);
        c.set_side(true);
        c.set_lit2(true);
    });
    is_clean(&mut r, &expected)
}

/// A cleanup with a change waiting joins that change's DU update into its GC16.
fn a_cleanup_takes_in_a_du_update_still_waiting() -> Result<(), String> {
    let mut r = pad_runner()?;
    r.change(|c| c.set_lit(true));
    let before = r.controller().log.len();
    eq(r.clean_up(&[]), Cleanup::Areas(1))?;
    settle(&mut r)?;
    eq(shows(&mut r, before), vec![Waveform::Gc16])?;
    is_clean(&mut r, &fresh(|c| c.set_lit(true)))
}

/// A cleanup with nothing to restore sends nothing.
fn a_cleanup_with_nothing_to_restore_sends_nothing() -> Result<(), String> {
    let mut r = pad_runner()?;
    let before = r.controller().log.len();
    eq(r.clean_up(&[]), Cleanup::Areas(0))?;
    settle(&mut r)?;
    eq(commands(&mut r, before), vec![])
}

fn dots() -> Result<Runner<Dots, Model>, String> {
    let make = || {
        let d = Dots::new().unwrap();
        slint::ComponentHandle::show(&d).unwrap();
        d
    };
    let panel = E1003;
    Runner::new(
        panel,
        0,
        make,
        |_| Vec::new(),
        |_| Vec::new(),
        Model::new(panel),
    )
    .map_err(|f| format!("{f:?}"))
}

/// Squares `from`+1 to `count` black, one more at a time, each shown before the next.
fn dotted(r: &mut Runner<Dots, Model>, from: i32, count: i32) -> Result<(), String> {
    for n in from + 1..=count {
        r.change(|d| d.set_count(n));
        while !r.settled() {
            if !r.step().map_err(|f| format!("{f:?}"))?.sent {
                Controller::wait(r.controller()).map_err(|f| format!("{f:?}"))?;
            }
        }
    }
    Ok(())
}

fn dots_clean(r: &mut Runner<Dots, Model>, count: i32) -> Result<(), String> {
    while !r.settled() {
        if !r.step().map_err(|f| format!("{f:?}"))?.sent {
            Controller::wait(r.controller()).map_err(|f| format!("{f:?}"))?;
        }
    }
    let (surface, dots) = Surface::new(E1003, || Dots::new().unwrap());
    dots.set_count(count);
    slint::ComponentHandle::show(&dots).unwrap();
    let expected = surface.render(&Zones::default());
    eq(r.shown().levels == expected.levels, true)?;
    eq(r.controller().panel.levels == expected.levels, true)?;
    eq(
        (r.du_areas().areas().len(), r.du_areas().whole()),
        (0, false),
    )
}

/// More DU areas than the list holds: the whole screen is one GC16, and the list ends empty.
fn an_overflowed_du_list_is_cleaned_with_the_whole_screen() -> Result<(), String> {
    let mut r = dots()?;
    dotted(&mut r, 0, 34)?;
    eq(r.du_areas().whole(), true)?;
    let before = r.controller().log.len();
    eq(r.clean_up(&[]), Cleanup::Whole)?;
    dots_clean(&mut r, 34)?;
    let screen = E1003.screen();
    eq(
        commands(&mut r, before)
            .into_iter()
            .filter(|c| matches!(c, Command::Show(..)))
            .collect::<Vec<_>>(),
        vec![Command::Show(screen, Waveform::Gc16)],
    )
}

/// Four areas far apart are a GC16 each; a fifth makes it the whole screen.
fn four_areas_are_a_gc16_each_and_five_are_the_whole_screen() -> Result<(), String> {
    let mut r = dots()?;
    dotted(&mut r, 0, 4)?;
    eq(r.du_areas().areas().len(), 4)?;
    eq(r.clean_up(&[]), Cleanup::Areas(4))?;
    dots_clean(&mut r, 4)?;
    dotted(&mut r, 4, 9)?;
    eq(r.du_areas().areas().len(), 5)?;
    eq(r.clean_up(&[]), Cleanup::Whole)?;
    dots_clean(&mut r, 9)
}

/// Areas that cover half the screen between them are the whole screen, though there are two.
fn areas_covering_half_the_screen_are_the_whole_screen() -> Result<(), String> {
    let mut r = dots()?;
    // 280 and 500 rows of 1404: each is under half, and together they are over it.
    r.change(|d| d.set_top(true));
    settle_dots(&mut r)?;
    r.change(|d| d.set_bottom(true));
    settle_dots(&mut r)?;
    eq(r.du_areas().areas().len(), 2)?;
    eq(r.clean_up(&[]), Cleanup::Whole)?;
    settle_dots(&mut r)?;
    eq(r.du_areas().areas().is_empty(), true)?;
    // One of them alone is under half.
    let mut r = dots()?;
    r.change(|d| d.set_top(true));
    settle_dots(&mut r)?;
    eq(r.clean_up(&[]), Cleanup::Areas(1))
}

fn settle_dots(r: &mut Runner<Dots, Model>) -> Result<(), String> {
    while !r.settled() {
        if !r.step().map_err(|f| format!("{f:?}"))?.sent {
            Controller::wait(r.controller()).map_err(|f| format!("{f:?}"))?;
        }
    }
    Ok(())
}

/// A press held when the cleanup comes: its GC16 waits for the release, which shows the page
/// antialiased, as GC16.
fn a_cleanup_over_a_held_control_ends_with_its_release() -> Result<(), String> {
    let mut r = pad_runner()?;
    finger(&mut r, true);
    until_shown(&mut r, Waveform::Du)?;
    eq(r.black_and_white_boxes(), &[PAD][..])?;
    eq(r.clean_up(&[]), Cleanup::Areas(1))?;
    finger(&mut r, false);
    settle(&mut r)?;
    is_clean(&mut r, &fresh(|_| {}))
}

/// A touch whose ink has not started is forgotten by the cleanup's GC16 over its control.
fn a_cleanup_over_a_touch_not_yet_inked_forgets_it() -> Result<(), String> {
    let mut r = pad_runner()?;
    finger(&mut r, true);
    until_shown(&mut r, Waveform::Du)?;
    finger(&mut r, false);
    settle(&mut r)?;
    // The second touch is not stepped: the scheduler has noted it, and has not inked it.
    finger(&mut r, true);
    eq(r.clean_up(&[]), Cleanup::Areas(1))?;
    finger(&mut r, false);
    settle(&mut r)?;
    is_clean(&mut r, &fresh(|_| {}))
}

/// A release already on its way when the cleanup comes: the GC16 follows it.
fn a_cleanup_during_a_release_follows_it() -> Result<(), String> {
    let mut r = pad_runner()?;
    let before = r.controller().log.len();
    finger(&mut r, true);
    until_shown(&mut r, Waveform::Du)?;
    finger(&mut r, false);
    while shows(&mut r, before).len() < 2 {
        if !r.step().map_err(|f| format!("{f:?}"))?.sent {
            Controller::wait(r.controller()).map_err(|f| format!("{f:?}"))?;
        }
    }
    eq(r.clean_up(&[]), Cleanup::Areas(1))?;
    settle(&mut r)?;
    eq(shows(&mut r, before).last(), Some(&Waveform::Gc16))?;
    is_clean(&mut r, &fresh(|_| {}))
}

/// A press inked while the cleanup's GC16 is on the panel lists its box and its area again, and
/// nothing else is left.
fn a_press_inked_during_the_cleanup_s_gc16_is_listed_again() -> Result<(), String> {
    let mut r = pad_runner()?;
    finger(&mut r, true);
    until_shown(&mut r, Waveform::Du)?;
    finger(&mut r, false);
    settle(&mut r)?;
    eq(r.clean_up(&[]), Cleanup::Areas(1))?;
    until_shown(&mut r, Waveform::Gc16)?;
    finger(&mut r, true);
    until_shown(&mut r, Waveform::Du)?;
    eq(r.black_and_white_boxes(), &[PAD][..])?;
    finger(&mut r, false);
    settle(&mut r)?;
    let expected = pad_thresholded(&fresh(|_| {}));
    eq(r.shown().levels == expected, true)?;
    eq(r.controller().panel.levels == expected, true)?;
    eq(r.black_and_white_boxes(), &[PAD][..])?;
    eq(r.du_areas().areas(), &[PAD.aligned(&E1003)][..])?;
    eq(r.du_areas().whole(), false)
}

/// A redraw that sends only what changed still draws the box antialiased again.
fn a_partial_redraw_ends_the_black_and_white_boxes() -> Result<(), String> {
    let mut r = pad_runner()?;
    finger(&mut r, true);
    until_shown(&mut r, Waveform::Du)?;
    finger(&mut r, false);
    settle(&mut r)?;
    eq(r.black_and_white_boxes(), &[PAD][..])?;
    let before = r.controller().log.len();
    r.redraw(|c| c.set_tint(true));
    settle(&mut r)?;
    eq(r.black_and_white_boxes().is_empty(), true)?;
    let expected = fresh(|c| c.set_tint(true)).levels;
    eq(r.shown().levels == expected, true)?;
    eq(r.controller().panel.levels == expected, true)?;
    // Only the pad's changed pixels were sent, not the whole screen.
    let screen = Command::Show(E1003.screen(), Waveform::Gc16);
    eq(commands(&mut r, before).contains(&screen), false)
}

/// A box outlives its press, not its control: once the page puts other content where the control
/// was, that content is drawn as it is, not black and white.
fn a_box_ends_when_its_control_is_gone() -> Result<(), String> {
    let mut r = pad_runner()?;
    finger(&mut r, true);
    until_shown(&mut r, Waveform::Du)?;
    finger(&mut r, false);
    settle(&mut r)?;
    eq(r.black_and_white_boxes(), &[PAD][..])?;
    r.change(|c| c.set_gone(true));
    settle(&mut r)?;
    eq(r.black_and_white_boxes().is_empty(), true)?;
    let expected = fresh(|c| c.set_gone(true)).levels;
    eq(r.shown().levels == expected, true)?;
    eq(r.controller().panel.levels == expected, true)
}

/// A box whose control is still pressed on the panel stays, though the page has moved on.
fn a_box_stays_while_its_control_is_still_pressed() -> Result<(), String> {
    let mut r = pad_runner()?;
    finger(&mut r, true);
    until_shown(&mut r, Waveform::Du)?;
    r.change(|c| c.set_gone(true));
    eq(r.black_and_white_boxes(), &[PAD][..])?;
    finger(&mut r, false);
    settle(&mut r)?;
    // The next change ends it.
    eq(r.black_and_white_boxes(), &[PAD][..])?;
    r.change(|c| c.set_tint(true));
    settle(&mut r)?;
    eq(r.black_and_white_boxes().is_empty(), true)?;
    let expected = fresh(|c| {
        c.set_gone(true);
        c.set_tint(true);
    });
    eq(r.shown().levels == expected.levels, true)?;
    eq(r.controller().panel.levels == expected.levels, true)
}

/// A page turn brings the antialiasing back, and settles every DU area.
fn a_page_turn_ends_the_black_and_white_boxes_and_the_du_areas() -> Result<(), String> {
    let mut r = pad_runner()?;
    finger(&mut r, true);
    until_shown(&mut r, Waveform::Du)?;
    finger(&mut r, false);
    settle(&mut r)?;
    eq(r.du_areas().areas().is_empty(), false)?;
    r.redraw(|c| c.set_wash(true));
    settle(&mut r)?;
    eq(r.black_and_white_boxes().is_empty(), true)?;
    eq(
        (r.du_areas().areas().len(), r.du_areas().whole()),
        (0, false),
    )?;
    eq(r.shown().levels == fresh(|c| c.set_wash(true)).levels, true)
}

/// A change that sends the whole screen draws every box antialiased, not only those it changed.
fn a_whole_screen_advance_ends_the_black_and_white_boxes() -> Result<(), String> {
    let mut p = pipe();
    p.first(&Zones::default());
    eq(p.black_and_white(PAD), true)?;
    // Only the pad's box is thresholded; the change below leaves it alone.
    let sent = p.advance(|c| c.set_wash(true), &Zones::default());
    eq(sent.len(), 1)?;
    eq(sent[0].area == E1003.screen(), true)?;
    eq(p.black_and_white_boxes().is_empty(), true)?;
    eq(p.shown().levels == fresh(|c| c.set_wash(true)).levels, true)
}

/// The list holds so many boxes; past it the press is refused, and nothing is changed.
fn a_full_list_of_boxes_refuses_one_more_and_leaves_the_frame() -> Result<(), String> {
    let mut p = pipe();
    p.first(&Zones::default());
    let box_at = |n: u16| Rect::new(16 * (n % 100), 1000 + 16 * (n / 100), 8, 8);
    for n in 0..64 {
        eq(p.black_and_white(box_at(n)), true)?;
    }
    let kept = p.shown().levels.clone();
    // One that a listed box holds is already so.
    eq(p.black_and_white(Rect::new(0, 1000, 4, 4)), true)?;
    eq(p.black_and_white(box_at(64)), false)?;
    eq(
        (p.black_and_white_boxes().len(), p.shown().levels == kept),
        (64, true),
    )
}

/// For `advance` and `redraw` alike. The scheduler's promotion of queued updates rests on it.
fn changed_pixels_lie_inside_the_updates() -> Result<(), String> {
    type Change = fn(&Pipe);
    let changes: [(&str, Change); 7] = [
        ("lit", |c| c.set_lit(true)),
        ("grey", |c| c.set_grey(true)),
        ("note", |c| c.set_note("Hi".into())),
        ("accent", |c| c.set_accent("A".into())),
        ("wash", |c| c.set_wash(true)),
        ("lit2 and lit3", |c| {
            c.set_lit2(true);
            c.set_lit3(true);
        }),
        ("toggled", |c| c.set_toggled(true)),
    ];
    let w = usize::from(E1003.width);
    for (name, change) in changes {
        for by_redraw in [false, true] {
            let mut p = pipe();
            p.first(&Zones::default());
            // A second change, so the first one's state is the one measured from.
            p.advance(|c| c.set_note("Ho".into()), &Zones::default());
            let old = p.shown().levels.clone();
            let updates = if by_redraw {
                p.redraw(change, &Zones::default())
            } else {
                p.advance(change, &Zones::default())
            };
            let new = &p.shown().levels;
            let inside = |x: usize, y: usize| {
                updates.iter().any(|u| {
                    let (x, y) = (x as u16, y as u16);
                    x >= u.area.x && x < u.area.right() && y >= u.area.y && y < u.area.bottom()
                })
            };
            let (old, new) = (
                E1003.unpack(E1003.width, &old),
                E1003.unpack(E1003.width, new),
            );
            let outside = (0..old.len()).find(|&i| old[i] != new[i] && !inside(i % w, i / w));
            if let Some(i) = outside {
                let how = if by_redraw { "redraw" } else { "advance" };
                return Err(format!(
                    "{name} by {how}: pixel {},{} changed outside",
                    i % w,
                    i / w
                ));
            }
        }
    }
    Ok(())
}

fn main() {
    golden::run(
        GOLDENS.as_ref(),
        vec![
            Case::new("on_the_main_thread", on_the_main_thread),
            Case::new(
                "a_grey_change_over_a_held_control_makes_its_release_gc16",
                a_grey_change_over_a_held_control_makes_its_release_gc16,
            ),
            Case::new(
                "a_whole_screen_advance_while_a_control_is_held_ends_with_the_page",
                a_whole_screen_advance_while_a_control_is_held_ends_with_the_page,
            ),
            Case::new(
                "a_partial_redraw_ends_the_black_and_white_boxes",
                a_partial_redraw_ends_the_black_and_white_boxes,
            ),
            Case::new(
                "a_box_ends_when_its_control_is_gone",
                a_box_ends_when_its_control_is_gone,
            ),
            Case::new(
                "a_box_stays_while_its_control_is_still_pressed",
                a_box_stays_while_its_control_is_still_pressed,
            ),
            Case::new(
                "a_control_is_black_and_white_from_the_ink_of_its_press",
                a_control_is_black_and_white_from_the_ink_of_its_press,
            ),
            Case::new(
                "a_press_forgotten_before_its_ink_leaves_the_control_antialiased",
                a_press_forgotten_before_its_ink_leaves_the_control_antialiased,
            ),
            Case::new(
                "a_change_inside_a_pressed_box_is_du",
                a_change_inside_a_pressed_box_is_du,
            ),
            Case::new(
                "a_page_turn_ends_the_black_and_white_boxes_and_the_du_areas",
                a_page_turn_ends_the_black_and_white_boxes_and_the_du_areas,
            ),
            Case::new(
                "a_whole_screen_advance_ends_the_black_and_white_boxes",
                a_whole_screen_advance_ends_the_black_and_white_boxes,
            ),
            Case::new(
                "a_full_list_of_boxes_refuses_one_more_and_leaves_the_frame",
                a_full_list_of_boxes_refuses_one_more_and_leaves_the_frame,
            ),
            Case::new(
                "changed_pixels_lie_inside_the_updates",
                changed_pixels_lie_inside_the_updates,
            ),
            Case::new(
                "a_draw_is_counted_as_one_walk_and_a_screen_of_pixels",
                a_draw_is_counted_as_one_walk_and_a_screen_of_pixels,
            ),
            Case::new("a_probe_walk_blends_nothing", a_probe_walk_blends_nothing),
            Case::new("a_rect_lands_on_its_pixels", a_rect_lands_on_its_pixels),
            Case::new(
                "the_ramp_is_sixteen_exact_levels",
                the_ramp_is_sixteen_exact_levels,
            ),
            Case::new(
                "a_grey_between_levels_is_flat_until_a_picture_zone_dithers_it",
                a_grey_between_levels_is_flat_until_a_picture_zone_dithers_it,
            ),
            Case::new(
                "a_round_edge_is_grey_until_a_cut_zone_makes_it_black_and_white",
                a_round_edge_is_grey_until_a_cut_zone_makes_it_black_and_white,
            ),
            Case::new(
                "a_press_stays_in_its_control_and_release_restores_it",
                a_press_stays_in_its_control_and_release_restores_it,
            ),
            Case::new("zones_golden", zones_golden),
            Case::new(
                "a_change_gives_one_update_on_the_grid",
                a_change_gives_one_update_on_the_grid,
            ),
            Case::new(
                "updates_sent_through_the_model_equal_a_fresh_render",
                updates_sent_through_the_model_equal_a_fresh_render,
            ),
            Case::new(
                "a_change_over_most_of_the_screen_is_one_gc16_of_the_whole",
                a_change_over_most_of_the_screen_is_one_gc16_of_the_whole,
            ),
            Case::new("a_whole_update_is_the_screen", a_whole_update_is_the_screen),
            Case::new("a_small_change_still_diffs", a_small_change_still_diffs),
            Case::new(
                "a_black_and_white_change_is_du",
                a_black_and_white_change_is_du,
            ),
            Case::new(
                "a_change_that_ends_grey_is_gc16",
                a_change_that_ends_grey_is_gc16,
            ),
            Case::new(
                "only_changed_pixels_choose_the_waveform",
                only_changed_pixels_choose_the_waveform,
            ),
            Case::new(
                "an_unchanged_redraw_gives_nothing",
                an_unchanged_redraw_gives_nothing,
            ),
            Case::new(
                "three_updates_equal_a_fresh_render",
                three_updates_equal_a_fresh_render,
            ),
            Case::new("shown_follows_next", shown_follows_next),
            Case::new(
                "a_tap_alone_is_drawn_by_the_next_advance",
                a_tap_alone_is_drawn_by_the_next_advance,
            ),
            Case::new(
                "a_redraw_that_moves_no_pixel_gives_nothing",
                a_redraw_that_moves_no_pixel_gives_nothing,
            ),
            Case::new(
                "a_redraw_of_the_whole_screen_sends_only_what_changed",
                a_redraw_of_the_whole_screen_sends_only_what_changed,
            ),
            Case::new(
                "shown_is_what_the_panel_shows",
                shown_is_what_the_panel_shows,
            ),
            Case::new(
                "a_look_is_what_a_press_redraws_through_the_cut",
                a_look_is_what_a_press_redraws_through_the_cut,
            ),
            Case::new(
                "a_look_keeps_the_kept_frame_around_its_ink",
                a_look_keeps_the_kept_frame_around_its_ink,
            ),
            Case::new(
                "a_look_over_a_picture_is_drawn_through_the_frame_s_zones",
                a_look_over_a_picture_is_drawn_through_the_frame_s_zones,
            ),
            Case::new("a_look_never_clicks", a_look_never_clicks),
            Case::new(
                "a_look_draws_only_inside_its_box",
                a_look_draws_only_inside_its_box,
            ),
            Case::new(
                "a_look_fills_what_slint_left_between_its_rects",
                a_look_fills_what_slint_left_between_its_rects,
            ),
            Case::new(
                "looks_walk_no_scene_and_keep_what_is_not_yet_drawn",
                looks_walk_no_scene_and_keep_what_is_not_yet_drawn,
            ),
            Case::new(
                "a_place_where_a_press_redraws_nothing_has_no_look",
                a_place_where_a_press_redraws_nothing_has_no_look,
            ),
            Case::new(
                "the_first_change_after_an_empty_frame_is_only_its_area",
                the_first_change_after_an_empty_frame_is_only_its_area,
            ),
            Case::new("a_spilled_accent_is_redrawn", a_spilled_accent_is_redrawn),
            Case::new(
                "a_whole_redraw_hands_its_rows_over_once_it_is_sure",
                a_whole_redraw_hands_its_rows_over_once_it_is_sure,
            ),
            Case::new(
                "a_small_redraw_hands_no_rows_over",
                a_small_redraw_hands_no_rows_over,
            ),
            Case::new(
                "a_streamed_turn_leaves_memory_equal_to_a_whole_load",
                a_streamed_turn_leaves_memory_equal_to_a_whole_load,
            ),
            Case::new(
                "a_turn_during_a_waveform_streams_nothing",
                a_turn_during_a_waveform_streams_nothing,
            ),
            Case::new(
                "a_runner_turn_loads_the_screen_once_and_shows_it",
                a_runner_turn_loads_the_screen_once_and_shows_it,
            ),
            Case::new(
                "a_runner_turn_during_a_waveform_loads_when_it_can",
                a_runner_turn_during_a_waveform_loads_when_it_can,
            ),
            Case::new(
                "a_redraw_walks_the_scene_once",
                a_redraw_walks_the_scene_once,
            ),
            Case::new(
                "a_small_change_walks_the_scene_at_most_once",
                a_small_change_walks_the_scene_at_most_once,
            ),
            Case::new(
                "a_part_is_drawn_with_the_ink_that_reaches_it",
                a_part_is_drawn_with_the_ink_that_reaches_it,
            ),
            Case::new(
                "a_small_view_change_is_sent_as_areas",
                a_small_view_change_is_sent_as_areas,
            ),
            Case::new(
                "a_second_redraw_reuses_its_buffer",
                a_second_redraw_reuses_its_buffer,
            ),
            Case::new(
                "text_in_a_cut_zone_changes_under_du",
                text_in_a_cut_zone_changes_under_du,
            ),
            Case::new(
                "a_zone_that_comes_is_drawn_again_in_du",
                a_zone_that_comes_is_drawn_again_in_du,
            ),
            Case::new(
                "a_zone_that_goes_is_drawn_again_in_gc16",
                a_zone_that_goes_is_drawn_again_in_gc16,
            ),
            Case::new(
                "a_grey_change_apart_from_a_cut_change_is_its_own_update",
                a_grey_change_apart_from_a_cut_change_is_its_own_update,
            ),
            Case::new(
                "the_runner_draws_through_its_cuts",
                the_runner_draws_through_its_cuts,
            ),
            Case::new(
                "a_cleanup_after_presses_ticks_and_a_gc16_leaves_both_lists_empty",
                a_cleanup_after_presses_ticks_and_a_gc16_leaves_both_lists_empty,
            ),
            Case::new(
                "a_cleanup_takes_in_a_du_update_still_waiting",
                a_cleanup_takes_in_a_du_update_still_waiting,
            ),
            Case::new(
                "a_cleanup_with_nothing_to_restore_sends_nothing",
                a_cleanup_with_nothing_to_restore_sends_nothing,
            ),
            Case::new(
                "an_overflowed_du_list_is_cleaned_with_the_whole_screen",
                an_overflowed_du_list_is_cleaned_with_the_whole_screen,
            ),
            Case::new(
                "four_areas_are_a_gc16_each_and_five_are_the_whole_screen",
                four_areas_are_a_gc16_each_and_five_are_the_whole_screen,
            ),
            Case::new(
                "areas_covering_half_the_screen_are_the_whole_screen",
                areas_covering_half_the_screen_are_the_whole_screen,
            ),
            Case::new(
                "a_cleanup_over_a_held_control_ends_with_its_release",
                a_cleanup_over_a_held_control_ends_with_its_release,
            ),
            Case::new(
                "a_cleanup_over_a_touch_not_yet_inked_forgets_it",
                a_cleanup_over_a_touch_not_yet_inked_forgets_it,
            ),
            Case::new(
                "a_cleanup_during_a_release_follows_it",
                a_cleanup_during_a_release_follows_it,
            ),
            Case::new(
                "a_press_inked_during_the_cleanup_s_gc16_is_listed_again",
                a_press_inked_during_the_cleanup_s_gc16_is_listed_again,
            ),
            Case::new(
                "without_a_bleed_the_ring_stays",
                without_a_bleed_the_ring_stays,
            ),
        ],
    )
}
