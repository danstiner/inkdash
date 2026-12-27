use golden::eq;
use render::Rect;
use ui::View;
use ui::strings::Key;

use crate::{page, show};

/// The frame: Size.notice wide, 96 px around a block of the icon (96), 32 px, the heading's box
/// (128), 8 px and the line's box (72), the block centred on the E1003.
const FRAME: Rect = Rect::new(416, 438, 1040, 528);
/// With its 16 px shadow: the one area the pop-up changes.
pub const BOX: Rect = Rect::new(FRAME.x, FRAME.y, FRAME.w + 16, FRAME.h + 16);
const HEADING: Rect = Rect::new(FRAME.x + 4, FRAME.y + 96 + 96 + 32, FRAME.w - 8, 128);
const DETAIL: Rect = Rect::new(FRAME.x + 4, HEADING.y + 128 + 8, FRAME.w - 8, 72);

/// The views it is checked over: the dashboard, a page and a cooking page, each with its sample.
const VIEWS: [(&str, View); 3] = [
    ("dashboard", View::Dashboard),
    ("calendar-page", View::CalendarPage),
    ("cooking", View::Cooking),
];

/// Over the bare dashboard it draws its box exactly; over a full view it changes nothing else.
pub fn the_update_pop_up_changes_only_its_box() -> Result<(), String> {
    let (surface, app) = show(View::Dashboard);
    let before = page(&surface);
    ui::update_notice::show(&app, None);
    eq(page(&surface).changed_from(&before), Some(BOX))?;
    for (name, view) in VIEWS {
        let (surface, app) = show(View::Dashboard);
        ui::gallery::show(&app, view);
        let before = page(&surface);
        ui::update_notice::show(&app, None);
        let changed = page(&surface)
            .changed_from(&before)
            .ok_or("nothing drawn")?;
        eq(BOX.holds(changed), true).map_err(|e| format!("over {name}: {e}"))?;
    }
    Ok(())
}

/// The words come from the pack in use.
pub fn the_update_pop_up_s_words_come_from_the_pack() -> Result<(), String> {
    let width = |image: &golden::Image, band: Rect| -> Result<u16, String> {
        Ok(image.crop(band).ink().ok_or("a band has no ink")?.w)
    };
    let mut strings: Vec<Option<&str>> = vec![None; Key::PackUpdatingBackSoon as usize + 1];
    strings[Key::PackUpdating as usize] = Some("Actualizando");
    strings[Key::PackUpdatingBackSoon as usize] = Some("Vuelve en un momento");
    let bytes = localepack::pack("xx", "test", &[], &strings).map_err(|e| format!("{e:?}"))?;
    let pack = localepack::parse(&bytes).map_err(|e| format!("{e:?}"))?;
    let (surface, app) = show(View::Dashboard);
    ui::update_notice::show(&app, pack.strings());
    let packed = page(&surface);
    let said = app.headline_width("Actualizando");
    let heading = width(&packed, HEADING)?;
    eq((f32::from(heading) - said).abs() <= 12.0, true)
        .map_err(|e| format!("the heading is {heading} px and Headline says {said}: {e}"))?;
    let (surface, app) = show(View::Dashboard);
    ui::update_notice::show(&app, None);
    let english = page(&surface);
    eq(width(&packed, DETAIL)? == width(&english, DETAIL)?, false)
}

/// Writes the pop-up over each view to target/tmp/update-pop-up-*.png for people to look at. No
/// golden: the other cases check it.
pub fn the_update_pop_up_is_written_for_looking_at() -> Result<(), String> {
    for (name, view) in VIEWS {
        let (surface, app) = show(View::Dashboard);
        ui::gallery::show(&app, view);
        ui::update_notice::show(&app, None);
        let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("update-pop-up-{name}.png"));
        golden::write_png(&path, &page(&surface)).map_err(|e| e.to_string())?;
    }
    Ok(())
}
