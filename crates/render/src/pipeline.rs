use crate::surface::Work;
use crate::surface::slint;
use crate::{AREAS, AreaList, ControlBox, Frame, LookStore, Panel, Rect, Scheduler, Surface};
use crate::{Zones, ends_grey, put};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Waveform {
    /// Every changed pixel ends black or white: fast, no flash.
    Du,
    /// Some changed pixel ends grey.
    Gc16,
}

/// One area to send to the panel. Its levels are the kept frame's over the area: those of the
/// whole screen are `Frame::levels`, and an area's are `Frame::area`, as it is when the update
/// is given to the scheduler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Update {
    pub area: Rect,
    pub waveform: Waveform,
    pub clear_ghost: bool,
}

/// What a draw sends, in a list of fixed size: at most `AREAS` updates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Updates {
    list: [Update; AREAS],
    len: usize,
}

impl Updates {
    fn new() -> Self {
        let area = Rect::new(0, 0, 0, 0);
        let none = Update {
            area,
            waveform: Waveform::Du,
            clear_ghost: false,
        };
        Self {
            list: [none; AREAS],
            len: 0,
        }
    }

    fn push(&mut self, update: Update) {
        self.list[self.len] = update;
        self.len += 1;
    }
}

impl IntoIterator for Updates {
    type Item = Update;
    type IntoIter = std::iter::Take<std::array::IntoIter<Update, AREAS>>;

    fn into_iter(self) -> Self::IntoIter {
        self.list.into_iter().take(self.len)
    }
}

impl std::ops::Deref for Updates {
    type Target = [Update];

    fn deref(&self) -> &[Update] {
        &self.list[..self.len]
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

/// The tight changed part of `area`, widened to the grid, with its levels; `None` when nothing
/// differs.
///
/// `old` and `new` are the packed levels of `area`, which is on the grid. The waveform
/// follows the changed pixels alone.
pub fn diff(panel: &Panel, area: Rect, old: &[u16], new: &[u16]) -> Option<(Update, Vec<u16>)> {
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
    let update = Update {
        area: tight,
        waveform,
        clear_ghost: false,
    };
    Some((update, levels))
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

/// One component and the frame the panel shows. What Slint redraws after a change is compared
/// with that frame as it is drawn, and only the pixels that differ are sent.
///
/// Every list it works in is made at start: nothing here allocates after.
pub struct Pipeline<T> {
    panel: Panel,
    bleed: u16,
    live: (Surface, T),
    shown: Frame,
    /// `shown` has been drawn.
    drawn: bool,
    /// Areas Slint marked dirty that `looks` took in without drawing them into `shown`.
    pending: AreaList,
    /// The picture zones of the last draw into `shown`, and its cut zones.
    zones: (Vec<Rect>, Vec<Rect>),
    /// The areas of the draw under way, and what changed in each.
    areas: AreaList,
    changed: Vec<Changed>,
    sent: Vec<(Rect, Waveform)>,
    /// A look's own cut zones, and where letting go drew other than the frame shown.
    cut: Vec<Rect>,
    drift: AreaList,
    /// What Slint has marked dirty, each time `notice` asks.
    marked: AreaList,
    /// The lines of a look's press as Slint drew them, end to end.
    strips: Vec<Strip>,
    strip_words: Vec<u16>,
}

/// One line, or part of one, drawn for a look: its place, and where its words start in
/// `strip_words`.
struct Strip {
    y: u16,
    x: u16,
    len: u16,
    at: usize,
}

/// The zones a page may have before the lists that hold them grow.
const ZONES: usize = 64;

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

impl<T> Pipeline<T> {
    /// `make` creates the component, shown, in its first state. Nothing is drawn yet.
    ///
    /// `bleed` is how far, in px, ink may reach outside an element's box (Slint marks only the
    /// box dirty). Every dirty area is grown by it on all sides before it is drawn and compared;
    /// each update still holds only the pixels that changed.
    pub fn new(panel: Panel, bleed: u16, make: impl FnOnce() -> T) -> Self {
        Self::with_frame(panel, bleed, Frame::new(panel), make)
    }

    /// `new`, keeping the frame shown in `frame`, which the caller made.
    pub fn with_frame(panel: Panel, bleed: u16, frame: Frame, make: impl FnOnce() -> T) -> Self {
        let live = Surface::tracking(panel, make);
        live.0.settle();
        Self {
            panel,
            bleed,
            live,
            shown: frame,
            drawn: false,
            pending: AreaList::default(),
            zones: (Vec::with_capacity(ZONES), Vec::with_capacity(ZONES)),
            areas: AreaList::default(),
            changed: Vec::with_capacity(AREAS),
            sent: Vec::with_capacity(AREAS),
            cut: Vec::with_capacity(ZONES + 1),
            drift: AreaList::default(),
            marked: AreaList::default(),
            strips: Vec::with_capacity(2 * usize::from(panel.height)),
            strip_words: Vec::with_capacity(panel.look_words()),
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
    pub fn redraw(&mut self, change: impl FnOnce(&T), zones: &Zones) -> Updates {
        if !self.drawn {
            slint(|| change(&self.live.1));
            self.draw_whole(zones);
            let mut updates = Updates::new();
            updates.push(self.whole());
            return updates;
        }
        slint(|| change(&self.live.1));
        self.pending.clear();
        self.areas.clear();
        self.areas.push(self.panel.screen());
        self.send(zones, None)
    }

    fn keep_zones(&mut self, zones: &Zones) {
        let (pictures, cut) = (&mut self.zones.0, &mut self.zones.1);
        pictures.clear();
        pictures.extend_from_slice(zones.pictures);
        cut.clear();
        cut.extend_from_slice(zones.cut);
    }

    fn draw_whole(&mut self, zones: &Zones) {
        self.keep_zones(zones);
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
    pub fn advance(&mut self, change: impl FnOnce(&T), zones: &Zones) -> Updates {
        if !self.drawn {
            self.draw_whole(zones);
        }
        slint(|| change(&self.live.1));
        self.live.0.changed_areas_into(&mut self.pending);
        self.areas.clear();
        for dirty in self.pending.as_slice() {
            self.areas.push(grown(dirty, self.bleed, &self.panel));
        }
        self.pending.clear();
        // Grown areas may overlap: merge them, so no pixel is drawn or sent twice.
        self.areas.merge();
        // Ink lands up to `bleed` px outside its item, so items that near an area ink it too.
        self.send(zones, Some(self.bleed))
    }

    /// Draws `areas`, which are on the grid and do not overlap, into the frame shown, and
    /// returns what differs from it. `near` prepares only the scene that many px from them.
    fn send(&mut self, zones: &Zones, near: Option<u16>) -> Updates {
        let mut updates = Updates::new();
        if self.areas.as_slice().is_empty() {
            return updates;
        }
        self.keep_zones(zones);
        let areas = self.areas.as_slice();
        self.changed.clear();
        self.changed.resize(areas.len(), Changed::default());
        let (shown, panel, changed) = (&mut self.shown, self.panel, &mut self.changed);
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
            Some(reach) => self.live.0.draw_near(areas, reach, zones, row),
            None => self.live.0.draw(areas, zones, row),
        }
        self.sent.clear();
        let pairs = areas.iter().zip(&self.changed);
        self.sent
            .extend(pairs.filter_map(|(area, changed)| changed.update(&self.panel, *area)));
        let covered: u32 = (self.sent.iter())
            .map(|(a, _)| u32::from(a.w) * u32::from(a.h))
            .sum();
        let screen = self.panel.screen();
        if covered * WHOLE_SHARE.1 >= u32::from(screen.w) * u32::from(screen.h) * WHOLE_SHARE.0 {
            updates.push(self.whole());
            return updates;
        }
        for &(area, waveform) in &self.sent {
            updates.push(Update {
                area,
                waveform,
                clear_ghost: false,
            });
        }
        updates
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

    /// Prepares the controls of the page as the scheduler's looks, in the scheduler's store:
    /// see `looks` and `Scheduler::set_controls`. `asked` counts the looks taken.
    pub fn prepare(&mut self, scheduler: &mut Scheduler, boxes: &[ControlBox], asked: &mut usize) {
        self.notice();
        let mut parts = self.parts();
        scheduler.set_controls(boxes, &parts.shown.levels, |c, out| {
            *asked += 1;
            parts.look(c, out)
        });
    }

    /// One entry for each control; `None` where a press redraws nothing, or the control is
    /// larger than `Panel::look_px`, or `store` has no room. The looks are in `store`, which
    /// is cleared first.
    ///
    /// The component is pressed at the centre of the control's tap box, and what Slint redraws,
    /// within the drawn box, is the area. `pressed` is that redraw through the zones of the last
    /// `advance` or `redraw` with the drawn box as one more cut zone, over the frame shown. The
    /// press is then cancelled, not released, so nothing is clicked.
    ///
    /// Call it after `advance` or `redraw`: the frame shown holds a change only once one has drawn it.
    pub fn looks<'s>(
        &mut self,
        controls: &[ControlBox],
        store: &'s mut LookStore,
    ) -> Vec<Option<crate::Look<'s>>> {
        self.notice();
        store.clear();
        let mut parts = self.parts();
        let ids: Vec<Option<usize>> = (controls.iter())
            .map(|c| store.make(|out| parts.look(c, out)))
            .collect();
        ids.into_iter().map(|id| store.get(id?)).collect()
    }

    fn notice(&mut self) {
        if !self.drawn {
            self.draw_whole(&Zones::default());
        }
        // What is not yet drawn stays for `advance`, so a press shows only itself.
        self.marked.clear();
        self.live.0.changed_areas_into(&mut self.marked);
        for &area in self.marked.as_slice() {
            self.pending.note(area);
        }
    }

    fn parts(&mut self) -> Parts<'_> {
        Parts {
            live: &self.live.0,
            panel: self.panel,
            shown: &self.shown,
            zones: &self.zones,
            pending: &mut self.pending,
            cut: &mut self.cut,
            drift: &mut self.drift,
            strips: &mut self.strips,
            strip_words: &mut self.strip_words,
        }
    }

    /// A touch on the component. What it changes is drawn by the next `advance` or `redraw`.
    pub fn tap(&mut self, x: u16, y: u16) {
        self.live.0.tap(x, y);
    }
}

/// What a look is made of.
struct Parts<'a> {
    live: &'a Surface,
    panel: Panel,
    shown: &'a Frame,
    zones: &'a (Vec<Rect>, Vec<Rect>),
    pending: &'a mut AreaList,
    cut: &'a mut Vec<Rect>,
    drift: &'a mut AreaList,
    strips: &'a mut Vec<Strip>,
    strip_words: &'a mut Vec<u16>,
}

impl Parts<'_> {
    /// Presses `c` and draws what that redraws, within its drawn box, into `out`: its pressed
    /// levels. The area they cover, or `None` where a press redraws nothing, the control is
    /// larger than `Panel::look_px`, or `out` is too short.
    fn look(&mut self, c: &ControlBox, out: &mut [u16]) -> Option<Rect> {
        let (panel, shown, live) = (self.panel, self.shown, self.live);
        let clip = c.drawn.aligned(&panel);
        let words = clip.words() * usize::from(clip.h);
        if usize::from(clip.w) * usize::from(clip.h) > panel.look_px() || words > out.len() {
            return None;
        }
        // The zones the frame shown was drawn through, and the same with the control cut.
        let (pictures, cut) = (&self.zones.0, &self.zones.1);
        let as_shown = Zones { pictures, cut };
        self.cut.clear();
        self.cut.extend_from_slice(cut);
        self.cut.push(c.drawn);
        let as_held = Zones {
            pictures,
            cut: self.cut,
        };
        // Only what the press dirtied inside the box is drawn: no other line of the scene is
        // walked.
        self.strips.clear();
        self.strip_words.clear();
        live.press(c.tap.x + c.tap.w / 2, c.tap.y + c.tap.h / 2);
        let (strips, words) = (&mut *self.strips, &mut *self.strip_words);
        let draws = live.render_changed(&as_held, Some(clip), |x, y, levels| {
            let (len, at) = (width(levels), words.len());
            words.extend_from_slice(levels);
            strips.push(Strip { y, x, len, at });
        });
        live.cancel();
        // Letting go is drawn too. Where that is not the frame shown, `advance` draws again.
        self.drift.clear();
        live.render_changed(&as_shown, None, |x, y, levels| {
            if shown.span(x, y, width(levels)) != levels {
                self.drift.push(Rect::new(x, y, width(levels), 1));
            }
        });
        live.regions(|regions| {
            for r in regions {
                if self.drift.as_slice().iter().any(|d| d.intersects(r)) {
                    self.pending.note(*r);
                }
            }
        });
        let area = draws?;
        let pressed = &mut out[..area.words() * usize::from(area.h)];
        // The frame shown over the area, black and white inside the drawn box: where Slint
        // redrew nothing, the cut alone makes the pressed look.
        for (row, y) in pressed.chunks_mut(area.words()).zip(area.y..) {
            row.copy_from_slice(shown.span(area.x, y, area.w));
        }
        if let Some(inside) = c.drawn.overlap(&area) {
            black_or_white(&panel, area, inside, pressed);
        }
        for s in self.strips.iter() {
            let line = Rect::new(s.x, s.y, s.len, 1);
            let Some(part) = line.overlap(&area) else {
                continue;
            };
            let from = &self.strip_words[s.at..][panel.words_at(line, part.x, s.y, part.w)];
            pressed[panel.words_at(area, part.x, s.y, part.w)].copy_from_slice(from);
        }
        Some(area)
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
        let (u, levels) = diff(&E1003, AREA, &old, &new).unwrap();
        assert_eq!(u.area, Rect::new(32, 11, 12, 2));
        assert_eq!(u.waveform, Waveform::Gc16);
        assert_eq!(levels.len(), 3 * 2);
        let levels = E1003.unpack(12, &levels);
        assert_eq!((levels.len(), levels[3], levels[12 + 9]), (24, 0, 7));
        let black = frame(|x, y| if (x, y) == (3, 1) { 0 } else { 15 });
        let (u, _) = diff(&E1003, AREA, &old, &black).unwrap();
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
                update.as_ref().map(|(u, _)| u.area),
                tight.map(|t| t.aligned(&panel))
            );
            if let Some((u, levels)) = update {
                let from = usize::from(u.area.x - 8);
                let sent = &new[from..from + usize::from(u.area.w)];
                assert_eq!(panel.unpack(u.area.w, &levels), sent);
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
