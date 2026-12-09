use crate::surface::Work;
use crate::{ControlBox, Frame, Panel, Rect, Surface, Zones, ends_grey, put};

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
    /// The area's levels, packed as `Frame`'s are, row by row. Empty for the whole screen:
    /// those are the kept frame's, read when the update is loaded, so no second screen is held.
    pub levels: Vec<u16>,
    pub waveform: Waveform,
    pub clear_ghost: bool,
}

impl Update {
    /// The levels to load: its own, or, for the whole screen, `shown`, the kept frame's.
    ///
    /// A whole update has no levels of its own and reads the kept frame when it is loaded, so
    /// it may be newer than when the update was given out; later area updates, built from their
    /// own diffs, converge on that frame.
    pub fn levels_in<'a>(&'a self, shown: &'a [u16]) -> &'a [u16] {
        if self.levels.is_empty() {
            shown
        } else {
            &self.levels
        }
    }
}

/// The first and the last word at which `old` and `new` differ.
fn differing(old: &[u16], new: &[u16]) -> Option<(usize, usize)> {
    let first = old.iter().zip(new).position(|(o, n)| o != n)?;
    let last = old.iter().zip(new).rposition(|(o, n)| o != n)?;
    Some((first, last))
}

/// The lowest nibble of `word` that is not zero, and the highest. `word` is not zero.
fn nibbles(word: u16) -> (usize, usize) {
    let set = |n: usize| word >> (4 * n) & 0xF != 0;
    let low = if set(0) {
        0
    } else if set(1) {
        1
    } else if set(2) {
        2
    } else {
        3
    };
    let high = if set(3) {
        3
    } else if set(2) {
        2
    } else if set(1) {
        1
    } else {
        0
    };
    (low, high)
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
    /// Compares a packed row whose first pixel is at (`x`, `y`), and returns the first and the
    /// last word that differ. The pixels are found once, in those two words.
    fn row(
        &mut self,
        panel: &Panel,
        (x, y): (u16, u16),
        old: &[u16],
        new: &[u16],
    ) -> Option<(usize, usize)> {
        let (first, last) = differing(old, new)?;
        let low = first * 4 + nibbles(old[first] ^ new[first]).0;
        let high = last * 4 + nibbles(old[last] ^ new[last]).1;
        // A mirrored row's nibbles run right to left.
        let (left, right) = if panel.mirror_x {
            let end = old.len() * 4 - 1;
            (end - high, end - low)
        } else {
            (low, high)
        };
        let run = Rect::new(x + left as u16, y, (right - left + 1) as u16, 1);
        self.tight = Some(self.tight.map_or(run, |t| t.union(&run)));
        if !self.grey {
            let tops = Panel::flat(panel.levels - 1);
            let pairs = old[first..=last].iter().zip(&new[first..=last]);
            self.grey = pairs.fold(0, |grey, (o, n)| grey | ends_grey(o ^ n, *n, tops)) != 0;
        }
        Some((first, last))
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
/// `old` and `new` are the packed levels of `area`, which is on the grid. The waveform
/// follows the changed pixels alone.
pub fn diff(panel: &Panel, area: Rect, old: &[u16], new: &[u16]) -> Option<Update> {
    if area.w == 0 || area.h == 0 {
        return None;
    }
    let w = area.words();
    let mut changed = Changed::default();
    for (y, (o, n)) in (area.y..).zip(old.chunks(w).zip(new.chunks(w))) {
        changed.row(panel, (area.x, y), o, n);
    }
    let (tight, waveform) = changed.update(panel, area)?;
    let mut levels = Vec::with_capacity(tight.words() * usize::from(tight.h));
    for y in tight.y..tight.bottom() {
        levels.extend_from_slice(&new[panel.words_at(area, tight.x, y, tight.w)]);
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
    /// The area's levels, packed as `Frame`'s are.
    pub normal: Vec<u16>,
    /// Black and white inside the control's drawn box; the same as `normal` outside it.
    pub pressed: Vec<u16>,
}

/// One component and the frame the panel shows. What Slint redraws after a change is compared
/// with that frame as it is drawn, and only the pixels that differ are sent.
pub struct Pipeline<T> {
    panel: Panel,
    bleed: u16,
    live: (Surface, T),
    shown: Frame,
    /// `shown` has been drawn.
    drawn: bool,
    /// Areas Slint marked dirty that `looks` took in without drawing them into `shown`.
    pending: Vec<Rect>,
    /// The picture zones of the last draw into `shown`, and its cut zones.
    zones: (Vec<Rect>, Vec<Rect>),
    /// What the last look's press redrew. The press is cancelled, and Slint has yet to draw
    /// it gone.
    held: Vec<Rect>,
}

/// How many pixels `r` holds.
fn px(r: Rect) -> u32 {
    u32::from(r.w) * u32::from(r.h)
}

/// How many pixels of `r` are in `pieces`, which do not overlap.
fn px_in<'a>(r: &Rect, pieces: impl Iterator<Item = &'a Rect>) -> u32 {
    pieces.filter_map(|p| p.overlap(r)).map(px).sum()
}

/// How many pixels a packed run of whole words holds.
fn width(run: &[u16]) -> u16 {
    (run.len() * 4) as u16
}

/// Makes every pixel of `inside` black or white in `levels`, the packed levels of `area`: white
/// where its level is over half.
fn black_or_white(panel: &Panel, area: Rect, inside: Rect, levels: &mut [u16]) {
    let top = u16::from(panel.levels - 1);
    // Of 16 levels, those over half have the top bit: whole words go at once.
    let (from, to) = (inside.x.div_ceil(4) * 4, inside.right() / 4 * 4);
    let whole = if top == 15 && from < to {
        from..to
    } else {
        inside.x..inside.x
    };
    for y in inside.y..inside.bottom() {
        for x in (inside.x..inside.right()).filter(|x| !whole.contains(x)) {
            let (word, shift) = panel.nibble_at(area, x, y);
            let level = levels[word] >> shift & 0xF;
            put(levels, (word, shift), if level > top / 2 { top } else { 0 });
        }
        if !whole.is_empty() {
            for word in &mut levels[panel.words_at(area, whole.start, y, whole.end - whole.start)] {
                *word = (*word >> 3 & 0x1111) * 0xF;
            }
        }
    }
}

/// Adds `area` to `pending` unless an area there holds it already.
fn note(pending: &mut Vec<Rect>, area: Rect) {
    if !pending.iter().any(|held| held.holds(area)) {
        pending.push(area);
    }
}

impl<T> Pipeline<T> {
    /// `make` creates the component, shown, in its first state. Nothing is drawn yet.
    ///
    /// `bleed` is how far, in px, ink may reach outside an element's box (Slint marks only the
    /// box dirty). Every dirty area is grown by it on all sides before it is drawn and compared;
    /// each update still holds only the pixels that changed.
    pub fn new(panel: Panel, bleed: u16, make: impl FnOnce() -> T) -> Self {
        let live = Surface::tracking(panel, make);
        live.0.settle();
        Self {
            panel,
            bleed,
            live,
            shown: Frame::new(panel),
            drawn: false,
            pending: Vec::new(),
            zones: Default::default(),
            held: Vec::new(),
        }
    }

    /// The component `advance` and `redraw` change.
    pub fn next(&self) -> &T {
        &self.live.1
    }

    /// What the panel shows once every update given out has been sent. White until the first
    /// draw.
    pub fn shown(&self) -> &Frame {
        &self.shown
    }

    /// The whole screen as the component looks now, GC16. Its levels are `shown`'s.
    pub fn first(&mut self, zones: &Zones) -> Update {
        self.draw_whole(zones);
        self.whole()
    }

    /// Applies `change`, a new view, and draws the whole screen from the component in one
    /// scene walk, comparing each row with the frame shown as it is written. What is sent is
    /// chosen as `advance` does: the changed areas, or the whole screen in GC16 when they cover
    /// `WHOLE_SHARE` of it; nothing when no pixel differs.
    pub fn redraw(&mut self, change: impl FnOnce(&T), zones: &Zones) -> Vec<Update> {
        if !self.drawn {
            change(&self.live.1);
            self.draw_whole(zones);
            return vec![self.whole()];
        }
        change(&self.live.1);
        self.pending.clear();
        self.send(vec![self.panel.screen()], zones, None)
    }

    fn draw_whole(&mut self, zones: &Zones) {
        self.zones = (zones.pictures.to_vec(), zones.cut.to_vec());
        let shown = &mut self.shown;
        self.live
            .0
            .draw(&[self.panel.screen()], zones, |x, y, new| {
                shown.span_mut(x, y, width(new)).copy_from_slice(new);
            });
        self.drawn = true;
        self.pending.clear();
    }

    fn whole(&self) -> Update {
        Update {
            area: self.panel.screen(),
            levels: Vec::new(),
            waveform: Waveform::Gc16,
            clear_ghost: false,
        }
    }

    /// Applies `change` and returns what differs from the frame shown, which then holds it.
    ///
    /// Everything not yet drawn counts, a tap's effect too. The areas Slint marks dirty are
    /// drawn once, in one pass, and only pixels that differ are sent: a redraw that moves no
    /// pixel gives nothing. When the updates cover `WHOLE_SHARE` of the screen, the whole
    /// screen is sent as one GC16 update instead.
    ///
    /// Before `first`, the look before `change` is drawn and taken as shown.
    pub fn advance(&mut self, change: impl FnOnce(&T), zones: &Zones) -> Vec<Update> {
        if !self.drawn {
            self.draw_whole(zones);
        }
        change(&self.live.1);
        self.pending.extend(self.live.0.changed_areas());
        let mut areas: Vec<Rect> = (self.pending.drain(..))
            .map(|dirty| grown(&dirty, self.bleed, &self.panel))
            .collect();
        // Grown areas may overlap: merge them, so no pixel is drawn or sent twice.
        while let Some((i, j)) = (0..areas.len())
            .flat_map(|i| (i + 1..areas.len()).map(move |j| (i, j)))
            .find(|&(i, j)| areas[i].intersects(&areas[j]))
        {
            areas[i] = areas[i].union(&areas[j]);
            areas.swap_remove(j);
        }
        // Ink reaches `bleed` px from its item, so the items that far from an area are drawn.
        self.send(areas, zones, Some(self.bleed))
    }

    /// Draws `areas`, which are on the grid and do not overlap, into the frame shown, and
    /// returns what differs from it. With `near`, only the scene that far from them is
    /// prepared; without, the whole of it.
    fn send(&mut self, areas: Vec<Rect>, zones: &Zones, near: Option<u16>) -> Vec<Update> {
        if areas.is_empty() {
            return Vec::new();
        }
        self.zones = (zones.pictures.to_vec(), zones.cut.to_vec());
        let mut changed = vec![Changed::default(); areas.len()];
        let (shown, panel) = (&mut self.shown, self.panel);
        let row = |x, y, new: &[u16]| {
            let old = shown.span_mut(x, y, width(new));
            let area = areas.iter().position(|a| a.contains(x, y));
            debug_assert!(area.is_some(), "a row at ({x}, {y}), outside every area");
            // Only the words that differ are written: a row that stays is only read.
            let differs = area.and_then(|i| changed[i].row(&panel, (x, y), old, new));
            if let Some((first, last)) = differs {
                old[first..=last].copy_from_slice(&new[first..=last]);
            }
        };
        match near {
            Some(reach) => self.live.0.draw_near(&areas, reach, zones, row),
            None => self.live.0.draw(&areas, zones, row),
        }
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

    /// What the component's surface has done so far.
    #[doc(hidden)]
    pub fn work(&self) -> Work {
        self.live.0.work()
    }

    /// One entry for each control; `None` where a press redraws nothing.
    ///
    /// The component is pressed at the centre of the control's tap box, and what Slint redraws,
    /// within the drawn box, is the area. `pressed` is that redraw through the zones of the last
    /// `advance` or `redraw` with the drawn box as one more cut zone; `normal` is the same area of the frame
    /// shown. The press is then cancelled, not released, so nothing is clicked.
    ///
    /// A press is drawn gone in the walk that draws the next control pressed, and the last in a
    /// walk of its own: a walk a control, and one more.
    ///
    /// Call it after `advance` or `redraw`: the frame shown holds a change only once one has drawn it.
    pub fn looks(&mut self, controls: &[ControlBox]) -> Vec<Option<Look>> {
        if !self.drawn {
            self.draw_whole(&Zones::default());
        }
        // What is not yet drawn stays for `advance`, so a press shows only itself.
        for area in self.live.0.changed_areas() {
            note(&mut self.pending, area);
        }
        let looks = controls.iter().map(|c| self.look(c)).collect();
        self.let_go();
        looks
    }

    fn look(&mut self, c: &ControlBox) -> Option<Look> {
        let drawn = c.drawn.aligned(&self.panel);
        // A last press under this control could not be told from this one.
        if self.held.iter().any(|h| h.intersects(&drawn)) {
            self.let_go();
        }
        let mut redrawn = self.press(c);
        if self.apart(&redrawn) {
            let held = &self.held;
            redrawn.retain(|(r, _)| !held.iter().any(|h| h.intersects(r)));
            self.held.clear();
        } else {
            // Both presses are left to `advance` and let go, and this one is made again, alone.
            for (r, _) in &redrawn {
                note(&mut self.pending, *r);
            }
            self.held.extend(redrawn.iter().map(|(r, _)| *r));
            self.let_go();
            redrawn = self.press(c);
        }
        self.held.extend(redrawn.iter().map(|(r, _)| *r));
        let all = redrawn.iter().map(|(r, _)| *r).reduce(|a, b| a.union(&b))?;
        let area = all.overlap(&drawn)?;
        let normal = self.shown.area(area);
        let panel = self.panel;
        // Where Slint redrew nothing, the cut alone makes the pressed look.
        let mut pressed = normal.clone();
        if let Some(inside) = c.drawn.overlap(&area) {
            black_or_white(&panel, area, inside, &mut pressed);
        }
        for (r, levels) in &redrawn {
            let Some(part) = r.overlap(&area) else {
                continue;
            };
            for y in part.y..part.bottom() {
                let from = &levels[panel.words_at(*r, part.x, y, part.w)];
                pressed[panel.words_at(area, part.x, y, part.w)].copy_from_slice(from);
            }
        }
        Some(Look {
            area,
            normal,
            pressed,
        })
    }

    /// Presses `c`, draws what Slint redraws through the frame's zones with the control cut,
    /// and cancels the press. Only what the press dirtied, and the last press let go, is
    /// drawn: no other line of the scene is walked.
    fn press(&self, c: &ControlBox) -> Vec<(Rect, Vec<u16>)> {
        let (pictures, cut) = (&self.zones.0, &self.zones.1);
        let cut: Vec<Rect> = cut.iter().copied().chain([c.drawn]).collect();
        let as_held = Zones {
            pictures,
            cut: &cut,
        };
        let live = &self.live.0;
        live.press(c.tap.x + c.tap.w / 2, c.tap.y + c.tap.h / 2);
        let redrawn = live.render_changed(&as_held);
        live.cancel();
        redrawn
    }

    /// Whether the pieces of `redrawn` that let the last press go can be told from a new
    /// press: each piece is all inside what the last press redrew or clear of it, and those
    /// inside make up all of it and are the frame shown again.
    fn apart(&self, redrawn: &[(Rect, Vec<u16>)]) -> bool {
        let mut left: u32 = self.held.iter().copied().map(px).sum();
        for (r, levels) in redrawn {
            let inside = px_in(r, self.held.iter());
            if inside != 0 && (inside != px(*r) || self.shown.area(*r) != *levels) {
                return false;
            }
            left -= inside;
        }
        left == 0
    }

    /// Draws the last press gone. Where that is not the frame shown, and where it draws
    /// nothing of what the press redrew, `advance` draws again.
    fn let_go(&mut self) {
        if self.held.is_empty() {
            return;
        }
        let (pictures, cut) = (&self.zones.0, &self.zones.1);
        let redrawn = self.live.0.render_changed(&Zones { pictures, cut });
        for (r, levels) in &redrawn {
            if self.shown.area(*r) != *levels {
                note(&mut self.pending, *r);
            }
        }
        for h in self.held.drain(..) {
            if px_in(&h, redrawn.iter().map(|(r, _)| r)) != px(h) {
                note(&mut self.pending, h);
            }
        }
    }

    /// A touch on the component. What it changes is drawn by the next `advance` or `redraw`.
    pub fn tap(&mut self, x: u16, y: u16) {
        self.live.0.tap(x, y);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::E1003;

    const AREA: Rect = Rect::new(32, 10, 32, 4);

    fn frame(f: impl Fn(u16, u16) -> u8) -> Vec<u16> {
        let levels: Vec<u8> = (0..AREA.h)
            .flat_map(|y| (0..AREA.w).map(move |x| (x, y)))
            .map(|(x, y)| f(x, y))
            .collect();
        E1003.pack(AREA.w, &levels)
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
        assert_eq!(u.area, Rect::new(32, 11, 12, 2));
        assert_eq!(u.waveform, Waveform::Gc16);
        assert_eq!(u.levels.len(), 3 * 2);
        let levels = E1003.unpack(12, &u.levels);
        assert_eq!((levels.len(), levels[3], levels[12 + 9]), (24, 0, 7));
        let black = frame(|x, y| if (x, y) == (3, 1) { 0 } else { 15 });
        let u = diff(&E1003, AREA, &old, &black).unwrap();
        assert_eq!(
            (u.area, u.waveform),
            (Rect::new(32, 11, 4, 1), Waveform::Du)
        );
    }

    /// Compares two rows given one level a byte.
    fn row(changed: &mut Changed, panel: &Panel, at: (u16, u16), old: &[u8], new: &[u8]) {
        let w = old.len() as u16;
        changed.row(panel, at, &panel.pack(w, old), &panel.pack(w, new));
    }

    #[test]
    fn a_row_is_measured_from_its_first_changed_pixel_to_its_last() {
        let mut changed = Changed::default();
        row(
            &mut changed,
            &E1003,
            (100, 7),
            &[15, 15, 15, 15, 15, 15],
            &[15, 0, 15, 15, 0, 15],
        );
        assert_eq!(
            (changed.tight, changed.grey),
            (Some(Rect::new(101, 7, 4, 1)), false)
        );
        // A grey that stays is not a change; one that arrives is.
        row(&mut changed, &E1003, (100, 8), &[7, 15, 15], &[7, 15, 0]);
        assert_eq!(
            (changed.tight, changed.grey),
            (Some(Rect::new(101, 7, 4, 2)), false)
        );
        row(&mut changed, &E1003, (100, 9), &[7, 15, 15], &[8, 15, 15]);
        assert_eq!(
            (changed.tight, changed.grey),
            (Some(Rect::new(100, 7, 5, 3)), true)
        );
    }

    #[test]
    fn a_packed_row_compares_as_its_pixels_do() {
        let mut seed = 0x9e37_79b9u32;
        let mut random = move |below: u32| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed >> 8) % below
        };
        let unmirrored = Panel {
            mirror_x: false,
            ..E1003
        };
        for round in 0..4000 {
            let panel = if round % 2 == 0 { E1003 } else { unmirrored };
            let w = 4 * (1 + random(40)) as usize;
            let old: Vec<u8> = (0..w).map(|_| random(16) as u8).collect();
            let mut new = old.clone();
            // None, a few, or most of the pixels change; some to the level they had.
            for _ in 0..[0, 1, 2, 5, w][random(5) as usize] {
                new[random(w as u32) as usize] = [0, 15, random(16) as u8][random(3) as usize];
            }
            // The byte-a-pixel comparison: the first and the last pixel that differ, and
            // whether a pixel that differs ends grey.
            let differs = |i: &usize| old[*i] != new[*i];
            let ends = (0..w).find(differs).zip((0..w).rfind(differs));
            let tight = ends.map(|(a, b)| Rect::new(8 + a as u16, 3, (b - a + 1) as u16, 1));
            let grey = (0..w).filter(differs).any(|i| new[i] != 0 && new[i] != 15);
            let mut changed = Changed::default();
            row(&mut changed, &panel, (8, 3), &old, &new);
            assert_eq!(
                (changed.tight, changed.grey),
                (tight, grey),
                "{old:?} {new:?}"
            );
            let area = Rect::new(8, 3, w as u16, 1);
            let update = diff(
                &panel,
                area,
                &panel.pack(w as u16, &old),
                &panel.pack(w as u16, &new),
            );
            assert_eq!(
                update.as_ref().map(|u| u.area),
                tight.map(|t| t.aligned(&panel))
            );
            if let Some(u) = update {
                let from = usize::from(u.area.x - 8);
                let sent = &new[from..from + usize::from(u.area.w)];
                assert_eq!(panel.unpack(u.area.w, &u.levels), sent);
            }
        }
    }

    #[test]
    fn a_cut_makes_its_pixels_black_or_white_and_leaves_the_rest() {
        let four_levels = Panel { levels: 4, ..E1003 };
        let unmirrored = Panel {
            mirror_x: false,
            ..E1003
        };
        let area = Rect::new(32, 10, 24, 3);
        for panel in [E1003, unmirrored, four_levels] {
            let top = panel.levels - 1;
            // Every level, in an order that is not a mirror of itself.
            let before: Vec<u8> = (0..24 * 3)
                .map(|i| (i * 7 % 16) as u8 % panel.levels)
                .collect();
            // Insides that start and end on the grid, off it, and within one word.
            for (x, w) in [(32, 24), (33, 22), (35, 9), (41, 2), (36, 4), (39, 1)] {
                let inside = Rect::new(x, 11, w, 2);
                let mut levels = panel.pack(24, &before);
                black_or_white(&panel, area, inside, &mut levels);
                let pixel = |(i, &l): (usize, &u8)| {
                    let at = (area.x + (i % 24) as u16, area.y + (i / 24) as u16);
                    match inside.contains(at.0, at.1) {
                        true if l > top / 2 => top,
                        true => 0,
                        false => l,
                    }
                };
                let expected: Vec<u8> = before.iter().enumerate().map(pixel).collect();
                assert_eq!(panel.unpack(24, &levels), expected, "{inside:?}");
            }
        }
    }

    #[test]
    fn diff_of_equal_pixels_is_none() {
        let px = frame(|x, _| (x % 16) as u8);
        assert_eq!(diff(&E1003, AREA, &px, &px), None);
    }
}
