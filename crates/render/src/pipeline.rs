use crate::{ControlBox, Frame, Panel, Rect, Surface, Zones};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Waveform {
    /// Every changed pixel ends black or white: fast, no flash.
    Du,
    /// Some changed pixel ends grey.
    Gc16,
}

/// One area to send to the panel.
#[derive(Debug, PartialEq, Eq)]
pub struct Update {
    pub area: Rect,
    /// `area.w * area.h` levels, row by row.
    pub levels: Vec<u8>,
    pub waveform: Waveform,
    pub clear_ghost: bool,
}

/// The first and the last index at which `old` and `new` differ.
fn differing(old: &[u8], new: &[u8]) -> Option<(usize, usize)> {
    // Equal pixels are passed sixteen at a time, from each end.
    const GROUP: usize = 16;
    let same = |(o, n): (&[u8; GROUP], &[u8; GROUP])| o == n;
    let (o, n) = (old.as_chunks().0, new.as_chunks().0);
    let from = o.iter().zip(n).take_while(|&g| same(g)).count() * GROUP;
    let first = from
        + old[from..]
            .iter()
            .zip(&new[from..])
            .position(|(o, n)| o != n)?;
    let (o, n) = (old.as_rchunks().1, new.as_rchunks().1);
    let to = old.len() - o.iter().zip(n).rev().take_while(|&g| same(g)).count() * GROUP;
    let last = old[..to]
        .iter()
        .zip(&new[..to])
        .rposition(|(o, n)| o != n)?;
    Some((first, last))
}

/// The pixels that differ from what was there, of the rows it was given.
#[derive(Clone, Copy, Default)]
struct Changed {
    /// The smallest rect holding them.
    tight: Option<Rect>,
    /// Some of them end grey.
    grey: bool,
}

impl Changed {
    /// Compares a row of pixels whose first is at (`x`, `y`).
    fn row(&mut self, x: u16, y: u16, old: &[u8], new: &[u8], top: u8) {
        let Some((first, last)) = differing(old, new) else {
            return;
        };
        let run = Rect::new(x + first as u16, y, (last - first + 1) as u16, 1);
        self.tight = Some(self.tight.map_or(run, |t| t.union(&run)));
        let pairs = old[first..=last].iter().zip(&new[first..=last]);
        self.grey = self.grey
            || pairs.fold(false, |grey, (o, n)| {
                grey | ((o != n) & (*n != 0) & (*n != top))
            });
    }

    /// What to send of `area`, on the grid, and how; `None` when nothing differs.
    fn update(&self, panel: &Panel, area: Rect) -> Option<(Rect, Waveform)> {
        let tight = self.tight?.aligned(panel);
        let (x, right) = (tight.x.max(area.x), tight.right().min(area.right()));
        let waveform = if self.grey {
            Waveform::Gc16
        } else {
            Waveform::Du
        };
        Some((Rect::new(x, tight.y, right - x, tight.h), waveform))
    }
}

/// The tight changed part of `area`, widened to the grid; `None` when nothing differs.
///
/// `old` and `new` are the levels of `area`. The waveform follows the changed pixels alone.
pub fn diff(panel: &Panel, area: Rect, old: &[u8], new: &[u8]) -> Option<Update> {
    if area.w == 0 || area.h == 0 {
        return None;
    }
    let w = usize::from(area.w);
    let mut changed = Changed::default();
    for (y, (o, n)) in (area.y..).zip(old.chunks(w).zip(new.chunks(w))) {
        changed.row(area.x, y, o, n, panel.levels - 1);
    }
    let (tight, waveform) = changed.update(panel, area)?;
    let mut levels = Vec::with_capacity(usize::from(tight.w) * usize::from(tight.h));
    for y in tight.y..tight.bottom() {
        let row = usize::from(y - area.y) * w + usize::from(tight.x - area.x);
        levels.extend_from_slice(&new[row..row + usize::from(tight.w)]);
    }
    Some(Update {
        area: tight,
        levels,
        waveform,
        clear_ghost: false,
    })
}

/// `r` widened by `by` on every side, kept on the screen, then put on the grid.
fn grown(r: &Rect, by: u16, panel: &Panel) -> Rect {
    let x = r.x.saturating_sub(by);
    let y = r.y.saturating_sub(by);
    let right = r.right().saturating_add(by).min(panel.width);
    let bottom = r.bottom().saturating_add(by).min(panel.height);
    Rect::new(x, y, right - x, bottom - y).aligned(panel)
}

/// When the updates of a change cover at least this share of the screen, the whole screen is
/// sent instead, in GC16: one clean flash for what is nearly a new page.
const WHOLE_SHARE: (u32, u32) = (1, 2);

/// A control's look: the `area` it covers on the grid, drawn as it is and as it is while pressed.
#[derive(Debug, PartialEq, Eq)]
pub struct Look {
    pub area: Rect,
    /// `area.w * area.h` levels.
    pub normal: Vec<u8>,
    /// Black and white inside the control's drawn box; the same as `normal` outside it.
    pub pressed: Vec<u8>,
}

/// One component and the frame the panel shows. What Slint redraws after a change is compared
/// with that frame as it is drawn, and only the pixels that differ are sent. A second copy,
/// `press`, is pressed to learn a control's look.
pub struct Pipeline<T> {
    panel: Panel,
    bleed: u16,
    live: (Surface, T),
    shown: Frame,
    /// `shown` has been drawn.
    drawn: bool,
    press: (Surface, T),
}

impl<T> Pipeline<T> {
    /// `make` creates one component, shown, in its first state. Nothing is drawn yet.
    ///
    /// `bleed` is how far, in px, ink may reach outside an element's box (Slint marks only the
    /// box dirty). Every dirty area is grown by it on all sides before it is drawn and compared;
    /// each update still holds only the pixels that changed.
    pub fn new(panel: Panel, bleed: u16, make: impl Fn() -> T) -> Self {
        let live = Surface::tracking(panel, &make);
        live.0.settle();
        let press = Surface::tracking(panel, &make);
        press.0.settle();
        Self {
            panel,
            bleed,
            live,
            shown: Frame::new(panel),
            drawn: false,
            press,
        }
    }

    /// The component `advance` changes.
    pub fn next(&self) -> &T {
        &self.live.1
    }

    /// What the panel shows once every update given out has been sent. White until the first
    /// draw.
    pub fn shown(&self) -> &Frame {
        &self.shown
    }

    /// The whole screen as the component looks now, GC16.
    pub fn first(&mut self, zones: &Zones) -> Update {
        self.draw_whole(zones);
        self.whole()
    }

    fn draw_whole(&mut self, zones: &Zones) {
        let shown = &mut self.shown;
        self.live
            .0
            .draw(&[self.panel.screen()], zones, |x, y, new| {
                shown.row_mut(y)[usize::from(x)..][..new.len()].copy_from_slice(new);
            });
        self.drawn = true;
    }

    fn whole(&self) -> Update {
        Update {
            area: self.panel.screen(),
            levels: self.shown.levels.clone(),
            waveform: Waveform::Gc16,
            clear_ghost: false,
        }
    }

    /// Applies `change` to both copies and returns what differs from the frame shown, which then
    /// holds it.
    ///
    /// Everything not yet drawn counts, a tap's effect too (`press` learns of one only by
    /// `change`). The areas Slint marks dirty are drawn once, in one pass, and only pixels that
    /// differ are sent: a redraw that moves no pixel gives nothing. When the updates cover
    /// `WHOLE_SHARE` of the screen, the whole screen is sent as one GC16 update instead.
    ///
    /// Before `first`, the look before `change` is drawn and taken as shown.
    pub fn advance(&mut self, change: impl Fn(&T), zones: &Zones) -> Vec<Update> {
        if !self.drawn {
            self.draw_whole(zones);
        }
        change(&self.live.1);
        change(&self.press.1);
        let mut areas: Vec<Rect> = (self.live.0.changed_areas().iter())
            .map(|dirty| grown(dirty, self.bleed, &self.panel))
            .collect();
        // Grown areas may overlap: merge them, so no pixel is drawn or sent twice.
        while let Some((i, j)) = (0..areas.len())
            .flat_map(|i| (i + 1..areas.len()).map(move |j| (i, j)))
            .find(|&(i, j)| areas[i].intersects(&areas[j]))
        {
            areas[i] = areas[i].union(&areas[j]);
            areas.swap_remove(j);
        }
        if areas.is_empty() {
            return Vec::new();
        }
        let mut changed = vec![Changed::default(); areas.len()];
        let (shown, top) = (&mut self.shown, self.panel.levels - 1);
        self.live.0.draw(&areas, zones, |x, y, new| {
            let old = &mut shown.row_mut(y)[usize::from(x)..][..new.len()];
            let area = areas.iter().position(|a| a.contains(x, y));
            debug_assert!(area.is_some(), "a row at ({x}, {y}), outside every area");
            if let Some(i) = area {
                changed[i].row(x, y, old, new, top);
            }
            old.copy_from_slice(new);
        });
        let sent: Vec<(Rect, Waveform)> = (areas.iter().zip(&changed))
            .filter_map(|(area, changed)| changed.update(&self.panel, *area))
            .collect();
        let covered: u32 = (sent.iter())
            .map(|(a, _)| u32::from(a.w) * u32::from(a.h))
            .sum();
        let screen = self.panel.screen();
        if covered * WHOLE_SHARE.1 >= u32::from(screen.w) * u32::from(screen.h) * WHOLE_SHARE.0 {
            return vec![self.whole()];
        }
        sent.into_iter()
            .map(|(area, waveform)| Update {
                area,
                levels: self.shown.area(area),
                waveform,
                clear_ghost: false,
            })
            .collect()
    }

    /// How many times the component has been drawn.
    #[doc(hidden)]
    pub fn draws(&self) -> usize {
        self.live.0.renders()
    }

    /// One entry for each control; `None` where a press redraws nothing.
    ///
    /// The `press` copy has no callbacks. It is pressed at the centre of the control's tap box and
    /// what Slint redraws, within the drawn box, is the area. `pressed` is that area with the
    /// drawn box as the cut zone; `normal` is the same area after letting go. Neither uses picture
    /// zones, so a control over a picture gets no dither.
    ///
    /// Call it after `advance`: a tap's change reaches this copy only through `advance(change)`,
    /// so looks taken between a tap and that `advance` are the old ones.
    pub fn looks(&mut self, controls: &[ControlBox]) -> Vec<Option<Look>> {
        // Take in what `advance` changed, so a press shows only itself.
        self.press.0.render_changed(&Zones::default());
        controls.iter().map(|c| self.look(c)).collect()
    }

    fn look(&self, c: &ControlBox) -> Option<Look> {
        let none = Zones::default();
        let (x, y) = (c.tap.x + c.tap.w / 2, c.tap.y + c.tap.h / 2);
        let cut = [c.drawn];
        let zones = Zones {
            pictures: &[],
            cut: &cut,
        };
        let s = &self.press.0;
        s.press(x, y);
        let held = c.drawn.aligned(&self.panel);
        let area = s
            .render_changed(&zones)
            .into_iter()
            .map(|(r, _)| r)
            .reduce(|a, b| a.union(&b))
            .and_then(|r| {
                let (x, y) = (r.x.max(held.x), r.y.max(held.y));
                let (right, bottom) = (r.right().min(held.right()), r.bottom().min(held.bottom()));
                (x < right && y < bottom).then(|| Rect::new(x, y, right - x, bottom - y))
            });
        let pressed = area.map(|a| s.render_area(a, &zones));
        // Cancelled, not released: no click, so no state in the copy can flip.
        s.cancel();
        // Drawing the area leaves Slint knowing the look; with none, take in the release.
        let normal = area.map(|a| s.render_area(a, &none));
        if area.is_none() {
            s.render_changed(&none);
        }
        Some(Look {
            area: area?,
            normal: normal?,
            pressed: pressed?,
        })
    }

    /// A touch on the component. What it changes is drawn by the next `advance`.
    pub fn tap(&mut self, x: u16, y: u16) {
        self.live.0.tap(x, y);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::E1003;

    const AREA: Rect = Rect::new(32, 10, 32, 4);

    fn frame(f: impl Fn(u16, u16) -> u8) -> Vec<u8> {
        (0..AREA.h)
            .flat_map(|y| (0..AREA.w).map(move |x| (x, y)))
            .map(|(x, y)| f(x, y))
            .collect()
    }

    #[test]
    fn diff_is_tight_and_on_the_grid() {
        let old = frame(|_, _| 15);
        // Two pixels change, to black and to grey: x 35 and 41, y 11 and 12.
        let new = frame(|x, y| match (x, y) {
            (3, 1) => 0,
            (9, 2) => 7,
            _ => 15,
        });
        let u = diff(&E1003, AREA, &old, &new).unwrap();
        assert_eq!(u.area, Rect::new(32, 11, 16, 2));
        assert_eq!(u.waveform, Waveform::Gc16);
        assert_eq!(u.levels.len(), 32);
        assert_eq!((u.levels[3], u.levels[16 + 9]), (0, 7));
        let black = frame(|x, y| if (x, y) == (3, 1) { 0 } else { 15 });
        let u = diff(&E1003, AREA, &old, &black).unwrap();
        assert_eq!(
            (u.area, u.waveform),
            (Rect::new(32, 11, 16, 1), Waveform::Du)
        );
    }

    #[test]
    fn a_row_is_measured_from_its_first_changed_pixel_to_its_last() {
        let mut changed = Changed::default();
        changed.row(
            100,
            7,
            &[15, 15, 15, 15, 15, 15],
            &[15, 0, 15, 15, 0, 15],
            15,
        );
        assert_eq!(
            (changed.tight, changed.grey),
            (Some(Rect::new(101, 7, 4, 1)), false)
        );
        // A grey that stays is not a change; one that arrives is.
        changed.row(100, 8, &[7, 15, 15], &[7, 15, 0], 15);
        assert_eq!(
            (changed.tight, changed.grey),
            (Some(Rect::new(101, 7, 4, 2)), false)
        );
        changed.row(100, 9, &[7, 15, 15], &[8, 15, 15], 15);
        assert_eq!(
            (changed.tight, changed.grey),
            (Some(Rect::new(100, 7, 5, 3)), true)
        );
    }

    #[test]
    fn diff_of_equal_pixels_is_none() {
        let px = frame(|x, _| (x % 16) as u8);
        assert_eq!(diff(&E1003, AREA, &px, &px), None);
    }
}
