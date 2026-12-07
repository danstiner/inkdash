use golden::{eq, golden};
use render::Rect;
use ui::View;

use crate::{MARGIN, STEP, page, show, sized};

/// Icon k of ICONS is centred in a cell 108 square at (36, 36 + 108 k), with its name beside it.
/// In column 2, at (660, 36): the first icon again in paper, on a 108-square ink cell.
fn cell(k: u16) -> Rect {
    Rect::new(MARGIN, MARGIN + 108 * k, 108, 108)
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
    let on_ink = p.crop(Rect::new(MARGIN + STEP, MARGIN, 108, 108));
    eq((on_ink.grey[0], on_ink.grey[54 * 108 + 54]), (0, 255))
}

/// A plus's bar is as many pixels thick as its icon's stroke: 2 at 18 and 36, 3 at 45 and 54, 6 at 108.
pub fn an_icon_stroke_scales_with_its_size() -> Result<(), String> {
    let mut bars = Vec::new();
    for w in [18, 36, 45, 54, 108] {
        let (surface, _app) = sized(View::SizedIcon, (w, 0));
        let p = page(&surface).crop(Rect::new(MARGIN, MARGIN, w, w));
        let ink = p.ink().ok_or("no plus")?;
        // A row just inside the top end of the plus crosses only the upright bar.
        let y = ink.y + ink.h / 8;
        let cover: u32 = (0..w.into())
            .map(|x| 255 - u32::from(p.at(x, y.into())))
            .sum();
        bars.push((cover + 127) / 255);
    }
    eq(bars, vec![2, 2, 3, 3, 6])
}

pub fn icons_golden() -> Result<(), String> {
    let (surface, _app) = show(View::Icons);
    golden!(page(&surface), "icons")
}
