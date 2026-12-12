use golden::eq;
use render::Rect;
use ui::View;

use crate::{MARGIN, page, show, sized};

/// The controls page's Icons tile: icon k of ICONS is a 56-px square, four to a row, 116 apart,
/// from (1436, 1204); the second row is 80 lower.
fn cell(k: u16) -> Rect {
    Rect::new(1436 + 116 * (k % 4), 1204 + 80 * (k / 4), 56, 56)
}

/// View::Samples' plus in paper, on a 112-square ink cell.
const ON_INK: Rect = Rect::new(MARGIN, 368, 112, 112);

/// The icons the Icons tile shows: two rows of four. Later icons are drawn where they are used,
/// and their tests (tests/slint/offline.rs) look at them there.
const TILE: usize = 8;

pub fn every_icon_draws() -> Result<(), String> {
    let (surface, _app) = show(View::Controls);
    let p = page(&surface);
    for (k, (name, _)) in ui::icons::ICONS.iter().take(TILE).enumerate() {
        if p.crop(cell(k as u16)).ink().is_none() {
            return Err(format!("{name} is not drawn"));
        }
    }
    Ok(())
}

pub fn an_icon_is_its_token_size() -> Result<(), String> {
    let (surface, _app) = show(View::Controls);
    // ICONS[0] is the plus.
    let ink = page(&surface).crop(cell(0)).ink().ok_or("no plus")?;
    eq(
        (
            ink.w == ink.h,
            (36..=38).contains(&ink.w),
            ink.x + ink.right(),
            ink.y + ink.bottom(),
        ),
        (true, true, 56, 56),
    )
}

pub fn an_icon_is_antialiased_and_takes_its_colour() -> Result<(), String> {
    let (surface, _app) = show(View::Controls);
    let p = page(&surface);
    if p.crop(cell(0)).greys() == 0 {
        return Err("the plus has hard edges".into());
    }
    // An ink corner, a paper centre, on View::Samples.
    let (surface, _app) = show(View::Samples);
    let on_ink = page(&surface).crop(ON_INK);
    eq((on_ink.grey[0], on_ink.grey[56 * 112 + 56]), (0, 255))
}

/// A plus's bar is as many pixels thick as its icon's stroke: 2 at 18, 3 at 36 and 45, 4 at 54, 8 at 108.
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
    eq(bars, vec![2, 3, 3, 4, 8])
}
