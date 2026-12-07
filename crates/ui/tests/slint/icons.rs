use golden::{eq, golden};
use render::Rect;
use ui::View;

use crate::{page, show};

/// Icon k of ICONS is centred in a cell 108 square at (45, 45 + 108 k), with its name beside it.
/// In column 2, at (657, 45): the first icon again in paper, on a 108-square ink cell.
fn cell(k: u16) -> Rect {
    Rect::new(45, 45 + 108 * k, 108, 108)
}

pub fn every_icon_draws() -> Result<(), String> {
    let (surface, _app) = show(View::Icons);
    let p = page(&surface);
    for (k, (name, _)) in ui::icons::ICONS.iter().enumerate() {
        if p.crop(cell(k as u16)).ink().is_none() {
            return Err(format!("{name} is not drawn"));
        }
    }
    Ok(())
}

pub fn an_icon_is_its_token_size() -> Result<(), String> {
    let (surface, _app) = show(View::Icons);
    // ICONS[0] is the plus.
    let ink = page(&surface).crop(cell(0)).ink().ok_or("no plus")?;
    eq(
        (
            ink.w == ink.h,
            (35..=37).contains(&ink.w),
            ink.x + ink.right(),
            ink.y + ink.bottom(),
        ),
        (true, true, 108, 108),
    )
}

pub fn an_icon_is_antialiased_and_takes_its_colour() -> Result<(), String> {
    let (surface, _app) = show(View::Icons);
    let p = page(&surface);
    if p.crop(cell(0)).greys() == 0 {
        return Err("the plus has hard edges".into());
    }
    // An ink corner, a paper centre.
    let on_ink = p.crop(Rect::new(657, 45, 108, 108));
    eq((on_ink.grey[0], on_ink.grey[54 * 108 + 54]), (0, 255))
}

pub fn icons_golden() -> Result<(), String> {
    let (surface, _app) = show(View::Icons);
    golden!(page(&surface), "icons")
}
