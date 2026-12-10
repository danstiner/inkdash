//! The pipeline's pixels against a reference that keeps one level a byte: every gallery page
//! is drawn again here, from the greys Slint blends, and compared.

use golden::eq;
use render::{E1003, Grey, LookStore, Rect, Surface, Update, Waveform, Zones};
use slint::Model;

use crate::looks::pipeline;
use crate::{centre, show};

const W: usize = E1003.width as usize;
const BAYER: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

/// One grey to a level, as `Panel::reduce` chose it a pixel at a time.
fn level(grey: u8, x: usize, y: usize, zones: &Zones) -> u8 {
    let (v, at) = (u32::from(grey), (x as u16, y as u16));
    let level = if zones.cut.iter().any(|r| r.contains(at.0, at.1)) {
        if v >= 128 { 15 } else { 0 }
    } else if zones.pictures.iter().any(|r| r.contains(at.0, at.1)) {
        let (whole, rem) = (v * 15 / 255, v * 15 % 255);
        let threshold = (u32::from(BAYER[y & 3][x & 3]) * 2 + 1) * 255 / 32;
        whole + u32::from(rem > threshold)
    } else {
        (v * 15 + 127) / 255
    };
    level as u8
}

/// The whole screen, one level a byte, row by row.
fn bytes(surface: &Surface, zones: &Zones) -> Vec<u8> {
    let mut levels = vec![15; W * usize::from(E1003.height)];
    surface.probe_blend(|y, x0, line: &[Grey]| {
        for (i, grey) in line.iter().enumerate() {
            levels[y * W + x0 + i] = level(grey.0, x0 + i, y, zones);
        }
    });
    levels
}

fn crop(levels: &[u8], area: Rect) -> Vec<u8> {
    (area.y..area.bottom())
        .flat_map(|y| {
            let at = usize::from(y) * W + usize::from(area.x);
            levels[at..at + usize::from(area.w)].iter().copied()
        })
        .collect()
}

/// What a byte-a-pixel comparison of `area` sends: the box of the pixels that differ, on the
/// grid, and GC16 when one of them ends grey.
fn compared(area: Rect, old: &[u8], new: &[u8]) -> Option<(Rect, Waveform)> {
    let (mut tight, mut grey) = (None::<Rect>, false);
    for y in area.y..area.bottom() {
        for x in area.x..area.right() {
            let at = usize::from(y) * W + usize::from(x);
            if old[at] != new[at] {
                let px = Rect::new(x, y, 1, 1);
                tight = Some(tight.map_or(px, |t| t.union(&px)));
                grey |= new[at] != 0 && new[at] != 15;
            }
        }
    }
    let tight = tight?.aligned(&E1003);
    let (x, right) = (tight.x.max(area.x), tight.right().min(area.right()));
    let waveform = if grey { Waveform::Gc16 } else { Waveform::Du };
    Some((Rect::new(x, tight.y, right - x, tight.h), waveform))
}

/// `updates` take the screen from `old` to `new`, as a byte a pixel had them.
fn same(updates: &[Update], shown: &[u16], old: &[u8], new: &[u8]) -> Result<(), String> {
    let mut pasted = old.to_vec();
    for u in updates {
        let levels = E1003.unpack(u.area.w, u.levels_in(shown));
        eq(levels == crop(new, u.area), true)?;
        if u.area != E1003.screen() {
            eq(compared(u.area, old, new), Some((u.area, u.waveform)))?;
        }
        for (row, y) in (u.area.y..u.area.bottom()).enumerate() {
            let (at, n) = (
                usize::from(y) * W + usize::from(u.area.x),
                usize::from(u.area.w),
            );
            pasted[at..at + n].copy_from_slice(&levels[row * n..(row + 1) * n]);
        }
    }
    eq(pasted == new, true)
}

pub fn same_pixels_at_four_bits() -> Result<(), String> {
    let zones = Zones::default();
    let views = ui::views();
    let (mut looks, mut parts) = (0, 0);
    for (i, &(name, view)) in views.iter().enumerate() {
        let (_, next) = views[(i + 1) % views.len()];
        let fail = |what: &str, e: String| format!("{name}: {what}: {e}");
        let (surface, _app) = show(view);
        let page = bytes(&surface, &zones);

        // The whole screen: the update's levels are the kept frame's.
        let mut p = pipeline(view);
        let first = p.first(&zones);
        eq(
            (first.area, first.waveform),
            (E1003.screen(), Waveform::Gc16),
        )?;
        let shown = &p.shown().levels;
        same(std::slice::from_ref(&first), shown, &page, &page).map_err(|e| fail("first", e))?;
        eq(p.shown().unpacked() == page, true)?;
        eq(p.shown().level(700, 300), page[300 * W + 700])?;

        // Each control's looks.
        for c in ui::controls(p.next()) {
            let mut store = LookStore::plain();
            let look = p
                .looks(&[c], &mut store)
                .pop()
                .flatten()
                .ok_or("a control has no look")?;
            eq(
                E1003.unpack(look.area.w, &p.shown().area(look.area)) == crop(&page, look.area),
                true,
            )?;
            let (held, _app) = show(view);
            let (x, y) = centre(c.tap);
            held.press(x, y);
            let cut = [c.drawn];
            let down = bytes(
                &held,
                &Zones {
                    pictures: &[],
                    cut: &cut,
                },
            );
            eq(
                E1003.unpack(look.area.w, look.pressed) == crop(&down, look.area),
                true,
            )
            .map_err(|e| fail("pressed", e))?;
            looks += 1;
        }

        // A small change: the first control tapped.
        if let Some(c) = ui::controls(p.next()).first() {
            let (x, y) = centre(c.tap);
            p.tap(x, y);
            let updates = p.advance(|_| {}, &zones);
            surface.tap(x, y);
            let tapped = bytes(&surface, &zones);
            parts += updates.iter().filter(|u| u.area != E1003.screen()).count();
            same(&updates, &p.shown().levels, &page, &tapped).map_err(|e| fail("tap", e))?;
        }

        // A change of page.
        let mut p = pipeline(view);
        p.first(&zones);
        let updates = p.redraw(|app| app.set_view(next), &zones);
        let (surface, app) = show(view);
        app.set_view(next);
        let turned = bytes(&surface, &zones);
        parts += updates.iter().filter(|u| u.area != E1003.screen()).count();
        same(&updates, &p.shown().levels, &page, &turned).map_err(|e| fail("turn", e))?;
        eq(p.shown().unpacked() == turned, true)?;
    }
    // A black-and-white change: one touch target lit.
    let lit = |app: &ui::App| app.get_lit().set_row_data(0, true);
    let (surface, app) = show(views[0].1);
    app.show_touch_sizes();
    let page = bytes(&surface, &zones);
    lit(&app);
    let after = bytes(&surface, &zones);
    let mut p = pipeline(views[0].1);
    p.advance(|app| app.show_touch_sizes(), &zones);
    let updates = p.advance(lit, &zones);
    let waveforms: Vec<_> = updates.iter().map(|u| u.waveform).collect();
    eq(waveforms, vec![Waveform::Du])?;
    same(&updates, &p.shown().levels, &page, &after)?;
    // Every look of `looks.rs`, and updates of less than the screen among the changes.
    eq((looks, parts > 0, views.len()), (14, true, 8))
}
