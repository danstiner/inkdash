use golden::{eq, golden};
use render::Rect;
use slint::ComponentHandle;
use ui::View;

use crate::{MARGIN, SPAN, STEP, page, show};

/// Column 1 is x 36..588; its rows start at y 36 and are 54 apart. Row 6 has the long title.
const ROW: u16 = 54;

fn at(row: u16) -> Rect {
    Rect::new(MARGIN, MARGIN + ROW * row, SPAN, ROW)
}

pub fn a_long_title_stays_in_its_row() -> Result<(), String> {
    let (surface, app) = show(View::Text);
    let p = page(&surface);
    // The gutter.
    eq(
        p.crop(Rect::new(MARGIN + SPAN, MARGIN, 72, 1332)).ink(),
        None,
    )?;
    // The title gives way before the detail: between them the row is blank for at least
    // Space.s. A title cut at the column's edge, with no detail drawn, leaves no such gap.
    let row = p.crop(at(6));
    let inked: Vec<bool> = (0..row.width)
        .map(|x| (0..row.height).any(|y| row.at(x, y) < 255))
        .collect();
    let first = inked.iter().position(|&i| i).ok_or("row 6 is blank")?;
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

/// "Today" in column 1's row 0 and "TODAY" at the same height in column 2 (x 660).
pub fn a_section_label_is_capitals() -> Result<(), String> {
    let (surface, _app) = show(View::Text);
    let p = page(&surface);
    let label = p.drawing(at(0)).ok_or("no label")?;
    eq(
        Some(label),
        p.drawing(Rect::new(MARGIN + STEP, MARGIN, SPAN, ROW)),
    )
}

pub fn the_more_line_hides_at_zero() -> Result<(), String> {
    let (surface, _app) = show(View::Text);
    let p = page(&surface);
    eq(p.crop(at(8)).ink(), None)?;
    p.crop(at(7)).ink().map(|_| ()).ok_or("no +3 more".into())
}

pub fn text_golden() -> Result<(), String> {
    let (surface, _app) = show(View::Text);
    golden!(page(&surface), "text")
}
