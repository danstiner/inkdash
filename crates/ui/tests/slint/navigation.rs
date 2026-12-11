use golden::{Image, eq, golden};
use render::{ControlBox, Rect};
use ui::View;

use crate::{
    MARGIN, SPAN, cell, centre, filled, ink_inside, page, pressed, pressed_in, show, sized,
    tap_last, taps_of, whole,
};

pub const CLOSE: Rect = Rect::new(1756, 40, 112, 112); // the hit area; the icon's box is (1784, 68) 56 x 56
const BACK: (u16, u16) = (76, 96); // on Back's chevron, at the header's middle
/// The controls page's pager, in the Today card: up, "page / pages", down, 368 px centred in the
/// card's 560. The rows it pages are the card's four, from y 304.
pub const UP: Rect = Rect::new(128, 1028, 112, 112);
pub const DOWN: Rect = Rect::new(384, 1028, 112, 112);
const LABEL: Rect = Rect::new(240, 1028, 144, 112);
const ROWS: Rect = Rect::new(32, 304, SPAN, 224);
/// The Today card, with its label and the pager.
const TODAY: Rect = Rect::new(32, 248, SPAN, 892);

/// View::SizedPage is a Page `probe-width` x `probe-height` at (0, 0), with Back, a 200-character
/// title, and one child: a bar `Size.rule` thick along the bottom of the children's area.
pub fn a_page_keeps_its_bounds_at_any_size() -> Result<(), String> {
    for (w, h) in [(936, 702), (1404, 1053), (1872, 1404)] {
        let (surface, _app) = sized(View::SizedPage, (w, h));
        let p = page(&surface);
        eq(p.crop(Rect::new(0, h - MARGIN, 1872, 1440 - h)).ink(), None)?; // the bottom margin and below
        eq(p.crop(Rect::new(w - MARGIN, 0, 1908 - w, 1404)).ink(), None)?; // the right margin and beyond
        eq(p.crop(Rect::new(0, 160, 1872, 24)).ink(), None)?; // header to children
        // The children's area runs from margin to margin and ends on the bottom margin: the bar.
        eq(
            p.crop(Rect::new(0, h - 88, 1872, 56)).ink(),
            Some(Rect::new(MARGIN, 54, w - 2 * MARGIN, 2)),
        )?;
        eq(p.crop(Rect::new(w - 132, MARGIN, 8, 128)).ink(), None)?; // the title stops before Close's hit area
        let header = p
            .crop(Rect::new(0, 0, 1872, 160))
            .ink()
            .ok_or("no header")?;
        // The close icon's box ends on the right margin; its strokes end 9 px inside, give or take 1.
        if !(header.x >= MARGIN
            && header.y >= MARGIN
            && (w - 42..=w - 40).contains(&header.right()))
        {
            return Err(format!("{w} x {h}: header {header:?}"));
        }
    }
    Ok(())
}

/// Boxes 0 to 2 of View::SizedNavigation: a pager on 2 / 3, Back with a 200-character word, Close.
pub fn navigation_controls_fit_any_size() -> Result<(), String> {
    for size in [(368, 112), (560, 112), (952, 224)] {
        let (surface, app) = sized(View::SizedNavigation, size);
        let (taps, p) = (taps_of(&app), page(&surface));
        let [pager, back, close] = [0, 1, 2].map(|k| cell(size, k));
        // The pager's 368 px stay together, centred: its up chevron is centred in their first 112.
        let first = Rect::new(pager.x + (pager.w - 368) / 2, pager.y, 112, pager.h);
        let chevron =
            ink_inside(&p, pager).and(p.crop(first).ink().ok_or("no up chevron".to_string()))?;
        eq(
            (chevron.x + chevron.right(), chevron.y + chevron.bottom()),
            (112, pager.h),
        )?;
        eq(ink_inside(&p, back)?.right() + 9 <= back.w, true)?; // the word elides, clear of the edge
        let x = ink_inside(&p, close)?;
        eq((x.x + x.right(), x.y + x.bottom()), (close.w, close.h))?; // the cross is centred
        for at in [
            centre(first),
            centre(Rect::new(first.x + 256, first.y, 112, first.h)),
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

/// View::SizedNavigation's pager, 368 x 112, on `page` of `pages`: the chevrons' boxes and the
/// page's own picture.
fn fixture(page: i32, pages: i32) -> (render::Surface, ui::App, Rect, Rect) {
    let (surface, app) = sized(View::SizedNavigation, (368, 112));
    app.set_probe_page(page);
    app.set_probe_pages(pages);
    let b = cell((368, 112), 0);
    let (up, down) = (
        Rect::new(b.x, b.y, 112, 112),
        Rect::new(b.x + 256, b.y, 112, 112),
    );
    (surface, app, up, down)
}

pub fn a_pager_hides_the_way_it_cannot_go() -> Result<(), String> {
    // Pagers on 1 / 3, 2 / 3, 3 / 3 and 1 / 1: up, down, and anything at all.
    let shown = [(1, 3), (2, 3), (3, 3), (1, 1)].map(|(page_no, pages)| {
        let (surface, _app, up, down) = fixture(page_no, pages);
        let p = page(&surface);
        let b = cell((368, 112), 0);
        (
            p.crop(up).ink().is_some(),
            p.crop(down).ink().is_some(),
            p.crop(Rect::new(b.x, b.y, 368, 112)).ink().is_some(),
        )
    });
    eq(
        shown,
        [
            (false, true, true),
            (true, true, true),
            (true, false, true),
            (false, false, false),
        ],
    )?;
    // The page's own, on 1 / 3.
    let (surface, _app) = show(View::Controls);
    let p = page(&surface);
    eq(
        (p.crop(UP).ink().is_some(), p.crop(DOWN).ink().is_some()),
        (false, true),
    )
}

pub fn close_back_and_the_chevrons_fire() -> Result<(), String> {
    let (surface, app) = show(View::Controls);
    let taps = taps_of(&app);
    // Down turns the list to 2 / 3, where up has somewhere to go.
    for at in [centre(CLOSE), BACK, centre(DOWN), centre(UP)] {
        surface.press(at.0, at.1);
        surface.release(at.0, at.1);
    }
    eq(
        taps.borrow().clone(),
        ["close", "back", "next", "previous"]
            .map(String::from)
            .to_vec(),
    )
}

pub fn a_pager_at_its_end_does_not_fire() -> Result<(), String> {
    let (surface, app) = show(View::Controls);
    let taps = taps_of(&app);
    let tap = |at: (u16, u16)| {
        surface.press(at.0, at.1);
        surface.release(at.0, at.1);
    };
    // 1 / 3's up fires nothing; down twice reaches 3 / 3, whose down fires nothing.
    for at in [UP, DOWN, DOWN, DOWN].map(centre) {
        tap(at);
    }
    eq(taps.borrow().clone(), vec!["next".to_string(); 2])?;
    eq(app.get_today_page(), 3)
}

/// The Today list's pager pages the list, 1 / 3 to 3 / 3 and back: the label and the rows follow,
/// and the chevrons are listed (and drawn) only where they have somewhere to go.
pub fn the_pager_pages_the_today_list() -> Result<(), String> {
    let (surface, app) = show(View::Controls);
    let taps = taps_of(&app);
    let label = |n: i32| -> Result<Image, String> {
        let (fixture, _app, _, _) = fixture(n, 3);
        let b = cell((368, 112), 0);
        Ok(page(&fixture).crop(Rect::new(b.x + 112, b.y, 144, 112)))
    };
    let tap = |r: Rect| {
        let at = centre(r);
        surface.press(at.0, at.1);
        surface.release(at.0, at.1);
    };
    let listed = |r: Rect| ui::controls(&app).contains(&ControlBox { drawn: r, tap: r });
    // From each state: the page it is on, the rows and the chevrons.
    let mut rows: Vec<Option<Image>> = vec![None; 4];
    // 1/3 -> 2/3 -> 3/3 -> 2/3 -> 1/3
    let walk = [
        (1, None),
        (2, Some(DOWN)),
        (3, Some(DOWN)),
        (2, Some(UP)),
        (1, Some(UP)),
    ];
    let start = page(&surface);
    for (n, by) in walk {
        if let Some(by) = by {
            tap(by);
        }
        let p = page(&surface);
        eq(app.get_today_page(), n)?;
        eq(p.crop(LABEL), label(n)?)?;
        eq((listed(UP), listed(DOWN)), (n > 1, n < 3))?;
        eq(
            (p.crop(UP).ink().is_some(), p.crop(DOWN).ink().is_some()),
            (n > 1, n < 3),
        )?;
        // The rows follow the page, and only the Today card changes.
        let shown = p.crop(ROWS);
        match &rows[n as usize] {
            None => {
                eq(shown.ink().is_some(), true)?;
                rows[n as usize] = Some(shown);
            }
            Some(seen) => eq(&shown, seen)?,
        }
        if n == 1 {
            eq(&p, &start)?;
        } else {
            let changed = p.changed_from(&start).ok_or("the page did not change")?;
            eq(TODAY.holds(changed), true)?;
        }
    }
    let (two, three) = (rows[2].as_ref().unwrap(), rows[3].as_ref().unwrap());
    eq(
        (
            two == three,
            rows[1].as_ref().unwrap() == two,
            rows[1] == rows[3],
        ),
        (false, false, false),
    )?;
    eq(
        taps.borrow().clone(),
        ["next", "next", "previous", "previous"]
            .map(String::from)
            .to_vec(),
    )?;
    // The two pages the golden does not show.
    for n in [2, 3] {
        app.set_today_page(n);
        golden!(page(&surface).crop(TODAY), &format!("controls-today-{n}"))?;
    }
    Ok(())
}

pub fn pressed_close() -> Result<(), String> {
    let press = pressed(View::Controls, "close", centre(CLOSE), CLOSE)?;
    eq(press.changed, CLOSE)?;
    filled(&press, whole(CLOSE))
}

/// The chevrons press as View::SizedNavigation's pager, on 2 / 3, has them: the page's own turns
/// the list on release, which the press check does not expect.
pub fn pressed_previous() -> Result<(), String> {
    let (_s, _a, r, _) = fixture(2, 3);
    let press = pressed_in(
        || sized(View::SizedNavigation, (368, 112)),
        "previous",
        centre(r),
        r,
    )?;
    eq(press.changed, r)?;
    filled(&press, whole(r))
}

pub fn pressed_next() -> Result<(), String> {
    let (_s, _a, _, r) = fixture(2, 3);
    let press = pressed_in(
        || sized(View::SizedNavigation, (368, 112)),
        "next",
        centre(r),
        r,
    )?;
    eq(press.changed, r)?;
    filled(&press, whole(r))
}

/// Back is as wide as its word, so the press is checked within Back's own maximum rectangle,
/// four columns (560 px), and what changed must be a full-height block starting at the margin.
pub fn pressed_back() -> Result<(), String> {
    let press = pressed(
        View::Controls,
        "back",
        BACK,
        Rect::new(MARGIN, 40, SPAN, 112),
    )?;
    let changed = press.changed;
    eq(
        (changed.x, changed.y, changed.h, changed.w >= 112),
        (MARGIN, 40, 112, true),
    )?;
    filled(&press, Rect::new(0, 0, changed.w, 112))
}
