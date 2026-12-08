use golden::{eq, golden};
use render::Rect;
use ui::View;

use crate::{
    MARGIN, SPAN, cell, centre, filled, ink_inside, page, pressed, show, sized, tap_last, taps_of,
    whole,
};

pub const CLOSE: Rect = Rect::new(1755, 45, 108, 108); // the hit area; the icon's box is (1782, 72) 54 x 54
const BACK: (u16, u16) = (90, 99); // on Back's chevron, at the header's middle
pub const PAGER_Y: [u16; 4] = [189, 315, 441, 567];

pub fn up(y: u16) -> Rect {
    Rect::new(MARGIN, y, 108, 108)
}

pub fn down(y: u16) -> Rect {
    Rect::new(288, y, 108, 108) // after the 144 px number
}

/// View::SizedPage is a Page `probe-width` x `probe-height` at (0, 0), with Back, a 200-character
/// title, and one child: a bar `Size.rule` thick along the bottom of the children's area.
pub fn a_page_keeps_its_bounds_at_any_size() -> Result<(), String> {
    for (w, h) in [(936, 702), (1404, 1053), (1872, 1404)] {
        let (surface, _app) = sized(View::SizedPage, (w, h));
        let p = page(&surface);
        eq(p.crop(Rect::new(0, h - MARGIN, 1872, 1440 - h)).ink(), None)?; // the bottom margin and below
        eq(p.crop(Rect::new(w - MARGIN, 0, 1908 - w, 1404)).ink(), None)?; // the right margin and beyond
        eq(p.crop(Rect::new(0, 162, 1872, 27)).ink(), None)?; // header to children
        // The children's area runs from margin to margin and ends on the bottom margin: the bar.
        eq(
            p.crop(Rect::new(0, h - 90, 1872, 54)).ink(),
            Some(Rect::new(MARGIN, 52, w - 2 * MARGIN, 2)),
        )?;
        eq(p.crop(Rect::new(w - 126, MARGIN, 9, 126)).ink(), None)?; // the title stops before Close's hit area
        let header = p
            .crop(Rect::new(0, 0, 1872, 162))
            .ink()
            .ok_or("no header")?;
        // The close icon's box ends on the right margin; its strokes end 9 px inside, give or take 1.
        if !(header.x >= MARGIN
            && header.y >= MARGIN
            && (w - 46..=w - 44).contains(&header.right()))
        {
            return Err(format!("{w} x {h}: header {header:?}"));
        }
    }
    Ok(())
}

/// Boxes 0 to 2 of View::SizedNavigation: a pager on 2 / 3, Back with a 200-character word, Close.
pub fn navigation_controls_fit_any_size() -> Result<(), String> {
    for size in [(360, 108), (558, 108), (954, 216)] {
        let (surface, app) = sized(View::SizedNavigation, size);
        let (taps, p) = (taps_of(&app), page(&surface));
        let [pager, back, close] = [0, 1, 2].map(|k| cell(size, k));
        // The pager's 360 px stay together, centred: its up chevron is centred in their first 108.
        let first = Rect::new(pager.x + (pager.w - 360) / 2, pager.y, 108, pager.h);
        let chevron =
            ink_inside(&p, pager).and(p.crop(first).ink().ok_or("no up chevron".to_string()))?;
        eq(
            (chevron.x + chevron.right(), chevron.y + chevron.bottom()),
            (108, pager.h),
        )?;
        eq(ink_inside(&p, back)?.right() + 9 <= back.w, true)?; // the word elides, clear of the edge
        let x = ink_inside(&p, close)?;
        eq((x.x + x.right(), x.y + x.bottom()), (close.w, close.h))?; // the cross is centred
        for at in [
            centre(first),
            centre(Rect::new(first.x + 252, first.y, 108, first.h)),
        ] {
            surface.press(at.0, at.1);
            surface.release(at.0, at.1);
        }
        tap_last(&surface, back);
        tap_last(&surface, close);
        eq(
            taps.borrow().clone(),
            ["previous", "next", "back", "close"]
                .map(String::from)
                .to_vec(),
        )?;
    }
    let (surface, app) = sized(View::SizedNavigation, (36, 36)); // less than the 72 px minimum
    let taps = taps_of(&app);
    for k in 0..3 {
        tap_last(&surface, Rect::new(MARGIN, cell((36, 36), k).y, 72, 72));
    }
    eq(
        taps.borrow().clone(),
        ["previous", "back", "close"].map(String::from).to_vec(),
    )
}

pub fn a_pager_hides_the_way_it_cannot_go() -> Result<(), String> {
    let (surface, _app) = show(View::Navigation);
    let p = page(&surface);
    let has_up = |k: usize| p.crop(up(PAGER_Y[k])).ink().is_some();
    let its_down = |k: usize| p.crop(down(PAGER_Y[k])).ink();
    eq(
        (has_up(0), has_up(1), has_up(2), has_up(3)),
        (false, true, true, false),
    )?;
    eq(
        (
            its_down(0).is_some(),
            its_down(0) == its_down(1),
            its_down(2),
        ),
        (true, true, None),
    )?;
    eq(p.crop(Rect::new(MARGIN, PAGER_Y[3], SPAN, 108)).ink(), None) // one page: nothing
}

pub fn close_back_and_the_chevrons_fire() -> Result<(), String> {
    let (surface, app) = show(View::Navigation);
    let taps = taps_of(&app);
    for at in [
        centre(CLOSE),
        BACK,
        centre(up(PAGER_Y[1])),
        centre(down(PAGER_Y[1])),
    ] {
        surface.press(at.0, at.1);
        surface.release(at.0, at.1);
    }
    eq(
        taps.borrow().clone(),
        ["close", "back", "previous", "next"]
            .map(String::from)
            .to_vec(),
    )
}

pub fn a_pager_at_its_end_does_not_fire() -> Result<(), String> {
    let (surface, app) = show(View::Navigation);
    let taps = taps_of(&app);
    for at in [centre(up(PAGER_Y[0])), centre(down(PAGER_Y[2]))] {
        // 1 / 3's up, 3 / 3's down
        surface.press(at.0, at.1);
        surface.release(at.0, at.1);
    }
    eq(taps.borrow().len(), 0)
}

pub fn pressed_close() -> Result<(), String> {
    let press = pressed(View::Navigation, "close", centre(CLOSE), CLOSE)?;
    eq(press.changed, CLOSE)?;
    filled(&press, whole(CLOSE))
}

pub fn pressed_previous() -> Result<(), String> {
    let r = up(PAGER_Y[1]);
    let press = pressed(View::Navigation, "previous", centre(r), r)?;
    eq(press.changed, r)?;
    filled(&press, whole(r))
}

pub fn pressed_next() -> Result<(), String> {
    let r = down(PAGER_Y[1]);
    let press = pressed(View::Navigation, "next", centre(r), r)?;
    eq(press.changed, r)?;
    filled(&press, whole(r))
}

/// Back is as wide as its word, so the press is checked within Back's own maximum rectangle,
/// four columns (552 px), and what changed must be a full-height block starting at the margin.
pub fn pressed_back() -> Result<(), String> {
    let press = pressed(
        View::Navigation,
        "back",
        BACK,
        Rect::new(MARGIN, 45, SPAN, 108),
    )?;
    let changed = press.changed;
    eq(
        (changed.x, changed.y, changed.h, changed.w >= 108),
        (MARGIN, 45, 108, true),
    )?;
    filled(&press, Rect::new(0, 0, changed.w, 108))
}

pub fn navigation_golden() -> Result<(), String> {
    let (surface, _app) = show(View::Navigation);
    golden!(page(&surface), "navigation")
}
