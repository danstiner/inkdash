use golden::eq;
use render::Rect;
use slint::ComponentHandle;
use ui::View;

use crate::{SPAN, page, show};

/// The Today card on the controls page is in the first column, x 32..592; its rows start at y 304
/// and are 56 apart. Row 3 has the long title.
const ROW: u16 = 56;

fn at(row: u16) -> Rect {
    Rect::new(32, 304 + ROW * row, SPAN, ROW)
}

pub fn a_long_title_stays_in_its_row() -> Result<(), String> {
    let (surface, app) = show(View::Controls);
    let p = page(&surface);
    // The gutter beside the list, from the header to the tiles.
    eq(p.crop(Rect::new(32 + SPAN, 184, 64, 960)).ink(), None)?;
    // The title gives way before the detail: between them the row is blank for at least
    // Space.s. A title cut at the column's edge, with no detail drawn, leaves no such gap.
    let row = p.crop(at(3));
    let inked: Vec<bool> = (0..row.width)
        .map(|x| (0..row.height).any(|y| row.at(x, y) < 255))
        .collect();
    let first = inked.iter().position(|&i| i).ok_or("row 3 is blank")?;
    let last = inked.iter().rposition(|&i| i).unwrap_or(first);
    let gap = app.global::<ui::Space>().get_s() as usize;
    let widest = inked[first..=last]
        .split(|&i| i)
        .map(<[bool]>::len)
        .max()
        .unwrap_or(0);
    if widest >= gap {
        Ok(())
    } else {
        Err(format!(
            "no {gap} px gap before the detail; widest blank run {widest} px"
        ))
    }
}

/// The type page's "Today" at (968, 1200) and "TODAY" under it, 56 px lower.
pub fn a_section_label_is_capitals() -> Result<(), String> {
    let (surface, _app) = show(View::Type);
    let p = page(&surface);
    let label = p
        .drawing(Rect::new(968, 1200, SPAN, ROW))
        .ok_or("no label")?;
    eq(Some(label), p.drawing(Rect::new(968, 1256, SPAN, ROW)))
}

/// View::Samples has "+3 more" at (32, 256) and "+0 more" under it.
pub fn the_more_line_hides_at_zero() -> Result<(), String> {
    let (surface, _app) = show(View::Samples);
    let p = page(&surface);
    eq(p.crop(Rect::new(32, 312, SPAN, ROW)).ink(), None)?;
    p.crop(Rect::new(32, 256, SPAN, ROW))
        .ink()
        .map(|_| ())
        .ok_or("no +3 more".into())
}
