use golden::{Case, Image, eq, golden};
use render::{E1003, Rect, Surface, Zones};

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

fn main() {
    golden::run(
        GOLDENS.as_ref(),
        vec![
            Case::new("on_the_main_thread", on_the_main_thread),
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
        ],
    )
}
