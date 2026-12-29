use golden::eq;
use render::Rect;
use ui::View;

use crate::{page, show};

/// The frame: Size.notice wide, 96 px around a block of the icon (96), 32 px, the heading's box
/// (128), 8 px and the line's box (72), the block centred on the E1003.
const FRAME: Rect = Rect::new(416, 438, 1040, 528);
/// With its 16 px shadow: the one area the pop-up changes.
pub const BOX: Rect = Rect::new(FRAME.x, FRAME.y, FRAME.w + 16, FRAME.h + 16);

/// The views it is checked over: the dashboard, a page and a cooking page, each with its sample.
const VIEWS: [(&str, View); 3] = [
    ("dashboard", View::Dashboard),
    ("calendar-page", View::CalendarPage),
    ("cooking", View::Cooking),
];

/// Over the bare dashboard it draws its box exactly; over a full view it changes nothing else,
/// and it covers a painted picture.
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
        let after = page(&surface);
        let changed = after.changed_from(&before).ok_or("nothing drawn")?;
        eq(BOX.holds(changed), true).map_err(|e| format!("over {name}: {e}"))?;
        // The sample's picture is painted after Slint draws, and still the pop-up's paper is
        // over it.
        if view == View::Dashboard {
            let (x, y) = (u32::from(FRAME.right()) - 24, u32::from(FRAME.y) + 24);
            eq((before.at(x, y) == 255, after.at(x, y)), (false, 255))?;
        }
    }
    Ok(())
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
