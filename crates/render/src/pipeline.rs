use crate::surface::Work;
use crate::{ControlBox, Frame, Painter, Panel, Rect, Surface, Zones, ends_grey, put};

/// The derived order means "stronger": `max` of two waveforms is the one that settles more.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Waveform {
    /// Every changed pixel ends black or white: fast, no flash.
    Du,
    /// Some changed pixel ends grey.
    Gc16,
}

/// One area to send to the panel. Its levels are read from the kept frame when it is loaded,
/// so give all of a change's updates to the scheduler before its next `step`, and never hold
/// one across a later `advance` or `redraw`: either can drive a grey under DU.
#[derive(Debug, PartialEq, Eq)]
pub struct Update {
    pub area: Rect,
    pub waveform: Waveform,
    pub clear_ghost: bool,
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
    Some(Update {
        area: tight,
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

/// What hears of final rows: the frame and how many of its first rows are final.
type Rows<'a> = dyn FnMut(&[u16], u16) + 'a;

/// How many px the `updates` cover.
fn covered(updates: impl Iterator<Item = (Rect, Waveform)>) -> u32 {
    updates.map(|(a, _)| u32::from(a.w) * u32::from(a.h)).sum()
}

/// Whether `covered` px are `WHOLE_SHARE` of the screen.
pub(crate) fn covers_whole(panel: &Panel, covered: u32) -> bool {
    let screen = panel.screen();
    covered * WHOLE_SHARE.1 >= u32::from(screen.w) * u32::from(screen.h) * WHOLE_SHARE.0
}

/// A control's look: the `area` of the pressed frame that differs from the kept frame, on the
/// grid. Its release is DU, as the control's box is black and white from its first press
/// (`Pipeline::black_and_white`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    pub area: Rect,
}

/// Boxes `Pipeline::black_and_white` keeps room for.
pub(crate) const BW_BOXES: usize = 64;

/// What the pressed frame holds outside a live look: nothing that is read, so a grey that no
/// page uses shows at once if it ever is.
const POISON: u8 = 7;

/// One component and the frame the panel shows. What Slint redraws after a change is compared
/// with that frame as it is drawn, and only the pixels that differ are sent.
pub struct Pipeline<T> {
    panel: Panel,
    bleed: u16,
    live: (Surface, T),
    shown: Frame,
    /// Each live look's area holds that control pressed; nothing else is read.
    pressed: Frame,
    /// `shown` has been drawn.
    drawn: bool,
    /// Areas Slint marked dirty that `looks` took in without drawing them into `shown`.
    pending: Vec<Rect>,
    /// The picture zones of the last draw into `shown`, and its cut zones.
    zones: (Vec<Rect>, Vec<Rect>),
    /// The boxes made black and white since the last whole-screen draw: what is drawn in them
    /// is thresholded as it is written, so every change there is DU. The kept frame holds
    /// exactly what the panel shows, so a box is listed only once its control's press is
    /// inked.
    bw: Vec<Rect>,
    /// One row of a draw, made black or white.
    line: Vec<u16>,
}

/// Adds to `pending`, on the grid, each rect of `a` that `b` lacks.
fn unmatched(pending: &mut Vec<Rect>, panel: &Panel, a: &[Rect], b: &[Rect]) {
    for r in a.iter().filter(|r| !b.contains(r)) {
        note(pending, r.aligned(panel));
    }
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

/// `new`, a row of a draw whose first pixel is at (`x`, `y`), with each part of it inside a box
/// of `bw` made black or white. A row that meets no box is `new` itself; else it is `line`.
fn black_and_white_row<'a>(
    panel: &Panel,
    bw: &[Rect],
    line: &'a mut Vec<u16>,
    (x, y): (u16, u16),
    new: &'a [u16],
) -> &'a [u16] {
    let row = Rect::new(x, y, width(new), 1);
    if !bw.iter().any(|b| b.intersects(&row)) {
        return new;
    }
    line.clear();
    line.extend_from_slice(new);
    for inside in bw.iter().filter_map(|b| b.overlap(&row)) {
        black_or_white(panel, row, inside, line);
    }
    line
}

/// `areas` with each that overlaps another joined to it, so no pixel is in two.
fn merged(mut areas: Vec<Rect>) -> Vec<Rect> {
    merge(&mut areas);
    areas
}

/// `merged`, in place.
fn merge(areas: &mut Vec<Rect>) {
    while let Some((i, j)) = (0..areas.len())
        .flat_map(|i| (i + 1..areas.len()).map(move |j| (i, j)))
        .find(|&(i, j)| areas[i].intersects(&areas[j]))
    {
        areas[i] = areas[i].union(&areas[j]);
        areas.swap_remove(j);
    }
}

/// Adds `area` to `pending` unless an area there holds it already.
fn note(pending: &mut Vec<Rect>, area: Rect) {
    if !pending.iter().any(|held| held.holds(area)) {
        pending.push(area);
    }
}

impl<T> Pipeline<T> {
    /// `Surface::set_painter`, for the live page.
    pub fn set_painter(&self, painter: Painter) {
        self.live.0.set_painter(Some(painter));
    }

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
            pressed: Frame::filled(panel, POISON),
            drawn: false,
            pending: Vec::new(),
            zones: Default::default(),
            bw: Vec::with_capacity(BW_BOXES),
            line: Vec::with_capacity(usize::from(panel.width).div_ceil(4)),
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

    /// The frame the looks are drawn into, each at its control's place.
    pub fn pressed(&self) -> &Frame {
        &self.pressed
    }

    /// The whole screen as the component looks now, GC16.
    pub fn first(&mut self, zones: &Zones) -> Update {
        self.draw_whole(zones);
        self.whole()
    }

    /// Applies `change`, a new view, and draws the whole screen from the component in one
    /// scene walk, comparing each row with the frame shown as it is written. What is sent is
    /// chosen as `advance` does: the changed areas, or the whole screen in GC16 when they cover
    /// `WHOLE_SHARE` of it; nothing when no pixel differs.
    pub fn redraw(&mut self, change: impl FnOnce(&T), zones: &Zones) -> Vec<Update> {
        self.redraw_with(change, zones, &mut |_, _| {})
    }

    /// `redraw`, saying as it goes which rows of the frame shown are final. `rows(frame, ready)`
    /// is called once the changes found so far cover `WHOLE_SHARE` of the screen, and so the
    /// whole screen is sure to be sent, and then as each row begins: `frame`'s first `ready` rows
    /// will not change, and the last call, once the draw is done, has every row. A redraw that
    /// sends areas, or nothing, never calls it.
    pub fn redraw_with(
        &mut self,
        change: impl FnOnce(&T),
        zones: &Zones,
        rows: &mut Rows<'_>,
    ) -> Vec<Update> {
        if !self.drawn {
            change(&self.live.1);
            self.draw_whole(zones);
            return vec![self.whole()];
        }
        change(&self.live.1);
        // A turn brings the antialiasing back: every pixel is drawn, and compared, as it is.
        self.bw.clear();
        self.pending.clear();
        self.send(&[self.panel.screen()], zones, None, Some(rows))
    }

    /// Remembers the zones of a draw, in the buffers it has.
    fn keep(&mut self, zones: &Zones) {
        let (pictures, cut) = &mut self.zones;
        pictures.clear();
        pictures.extend_from_slice(zones.pictures);
        cut.clear();
        cut.extend_from_slice(zones.cut);
    }

    fn draw_whole(&mut self, zones: &Zones) {
        self.bw.clear();
        self.keep(zones);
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
    pub fn advance(&mut self, change: impl FnOnce(&T), zones: &Zones) -> Vec<Update> {
        if !self.drawn {
            self.draw_whole(zones);
        }
        change(&self.live.1);
        self.pending.extend(self.live.0.changed_areas());
        // A zone that comes, goes or moves is drawn again where it was and where it is.
        let (old, panel) = (&self.zones, self.panel);
        for (old, new) in [(&old.0, zones.pictures), (&old.1, zones.cut)] {
            unmatched(&mut self.pending, &panel, old, new);
            unmatched(&mut self.pending, &panel, new, old);
        }
        // Grown areas may overlap: merge them, so no pixel is drawn or sent twice.
        let grown = (self.pending.drain(..)).map(|dirty| grown(&dirty, self.bleed, &self.panel));
        let areas = merged(grown.collect());
        // Ink lands up to `bleed` px outside its item, so items that near an area ink it too.
        let sent = self.send(&areas, zones, Some(self.bleed), None);
        if !self.bw.is_empty() && sent.iter().any(|u| u.area == self.panel.screen()) {
            // The whole screen goes out as it is kept, and the kept frame is black and white in
            // boxes this change did not draw: draw those as they are, so the turn is
            // antialiased everywhere.
            let boxes = self.bw.iter().map(|b| b.aligned(&self.panel));
            let again = merged(boxes.collect());
            self.bw.clear();
            self.send(&again, zones, None, None);
        }
        sent
    }

    /// Ends every listed box that `keep` refuses (a control that has gone or moved): its area is
    /// drawn again, antialiased, by the next `advance`.
    pub fn drop_boxes(&mut self, keep: impl Fn(&Rect) -> bool) {
        let panel = self.panel;
        let pending = &mut self.pending;
        self.bw.retain(|b| {
            let kept = keep(b);
            if !kept {
                note(pending, b.aligned(&panel));
            }
            kept
        });
    }

    /// Ends every black and white box and draws them as the page is, antialiased: the kept frame
    /// holds it, and `areas` (replacing what it held) the boxes, aligned and merged. The panel
    /// still shows them black and white until a GC16 over `areas` is shown, so nothing is sent
    /// here: the caller's GC16 covers them.
    pub(crate) fn release_boxes(&mut self, zones: &Zones, areas: &mut Vec<Rect>) {
        areas.clear();
        if self.bw.is_empty() {
            return;
        }
        areas.extend(self.bw.iter().map(|b| b.aligned(&self.panel)));
        self.bw.clear();
        merge(areas);
        self.send(areas, zones, None, None);
    }

    /// Draws `areas`, which are on the grid and do not overlap, into the frame shown, and
    /// returns what differs from it. `near` prepares only the scene that many px from them.
    /// `rows` hears of final rows as `redraw_with` says.
    fn send(
        &mut self,
        areas: &[Rect],
        zones: &Zones,
        near: Option<u16>,
        mut rows: Option<&mut Rows<'_>>,
    ) -> Vec<Update> {
        if areas.is_empty() {
            return Vec::new();
        }
        self.keep(zones);
        let mut changed = vec![Changed::default(); areas.len()];
        let (shown, panel) = (&mut self.shown, self.panel);
        let (bw, line) = (&self.bw, &mut self.line);
        // The whole screen is sure to be sent once one area's changes cover its share, as the
        // changes only grow; its rows are then handed over.
        let (mut sure, mut reported) = (false, 0);
        let row = |x, y, new: &[u16]| {
            let _profile = profile::enter(profile::Part::Compare);
            let new = black_and_white_row(&panel, bw, line, (x, y), new);
            let old = shown.span_mut(x, y, width(new));
            let area = areas.iter().position(|a| a.contains(x, y));
            debug_assert!(area.is_some(), "a row at ({x}, {y}), outside every area");
            // Only the words that differ are written: a row that stays is only read.
            let differs = area.and_then(|i| changed[i].row(&panel, (x, y), old, new));
            if let Some((first, last)) = differs {
                old[first..=last].copy_from_slice(&new[first..=last]);
            }
            let Some(rows) = rows.as_mut() else {
                return;
            };
            if differs.is_some() && !sure {
                let sent = changed.iter().zip(areas);
                sure = covers_whole(
                    &panel,
                    covered(sent.filter_map(|(c, a)| c.update(&panel, *a))),
                );
            }
            // Slint may give a line in pieces, so a row is final once the next one begins.
            if sure && y > reported {
                reported = y;
                rows(&shown.levels, y);
            }
        };
        match near {
            Some(reach) => self.live.0.draw_near(areas, reach, zones, row),
            None => self.live.0.draw(areas, zones, row),
        }
        if let (true, Some(rows)) = (sure, rows) {
            rows(&self.shown.levels, self.panel.height);
        }
        let sent: Vec<(Rect, Waveform)> = (areas.iter().zip(&changed))
            .filter_map(|(area, changed)| changed.update(&self.panel, *area))
            .collect();
        if covers_whole(&self.panel, covered(sent.iter().copied())) {
            return vec![self.whole()];
        }
        sent.into_iter()
            .map(|(area, waveform)| Update {
                area,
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
    /// Each look is laid into the pressed frame at its clip box (the drawn box on the grid):
    /// the kept frame is copied, Slint's pressed state drawn over it through the cut, and the
    /// press cancelled — nothing is clicked. Clip boxes must not overlap
    /// (`Scheduler::set_controls` sees to it). Call after `advance` or `redraw`: the frame
    /// shown holds a change only once one has drawn it.
    pub fn looks(&mut self, controls: &[ControlBox]) -> Vec<Option<Look>> {
        if !self.drawn {
            self.draw_whole(&Zones::default());
        }
        // What is not yet drawn stays for `advance`, so a press shows only itself.
        for area in self.live.0.changed_areas() {
            note(&mut self.pending, area);
        }
        controls.iter().map(|c| self.look(c)).collect()
    }

    fn look(&mut self, c: &ControlBox) -> Option<Look> {
        let (panel, screen) = (self.panel, self.panel.screen());
        let clip = c.drawn.aligned(&panel);
        // The zones the frame shown was drawn through, and the same with the control cut.
        let (pictures, cut) = (&self.zones.0, &self.zones.1);
        let as_shown = Zones { pictures, cut };
        let cut: Vec<Rect> = cut.iter().copied().chain([c.drawn]).collect();
        let as_held = Zones {
            pictures,
            cut: &cut,
        };
        for y in clip.y..clip.bottom() {
            let kept = self.shown.span(clip.x, y, clip.w);
            self.pressed
                .span_mut(clip.x, y, clip.w)
                .copy_from_slice(kept);
        }
        let live = &self.live.0;
        live.press(c.tap.x + c.tap.w / 2, c.tap.y + c.tap.h / 2);
        let pressed = &mut self.pressed;
        let mut row = |y: u16, x: u16, words: &[u16]| {
            pressed.span_mut(x, y, width(words)).copy_from_slice(words);
        };
        let region = live.render_clipped_into(&as_held, Some(clip), &mut row);
        live.cancel();
        // Letting go is drawn too. Where that is not the frame shown, `advance` draws again.
        for (r, mut levels) in live.render_changed(&as_shown) {
            // The kept frame is black and white in the listed boxes: so is what it is compared with.
            for inside in self.bw.iter().filter_map(|b| b.overlap(&r)) {
                black_or_white(&panel, r, inside, &mut levels);
            }
            if self.shown.area(r) != levels {
                note(&mut self.pending, r);
            }
        }
        let area = Surface::areas(region.as_ref(), Some(clip)).reduce(|a, b| a.union(&b))?;
        // Where Slint redrew nothing within the area, the cut alone makes the pressed look.
        if let Some(inside) = c.drawn.overlap(&area) {
            black_or_white(&panel, screen, inside, &mut self.pressed.levels);
        }
        Some(Look { area })
    }

    /// From now until the next whole-screen draw, `area` (a pressed control's box, whose press is
    /// shown) is black and white: the kept frame is made so there, and what is drawn in it later
    /// is, so the release and every change in it are DU. The panel shows the same, as the press
    /// is shown. Returns `false`, doing nothing, when `BW_BOXES` boxes are listed already.
    pub fn black_and_white(&mut self, area: Rect) -> bool {
        if self.bw.iter().any(|b| b.holds(area)) {
            return true;
        }
        if self.bw.len() == BW_BOXES {
            return false;
        }
        self.bw.push(area);
        let (panel, screen) = (self.panel, self.panel.screen());
        black_or_white(&panel, screen, area, &mut self.shown.levels);
        true
    }

    /// The boxes made black and white since the last whole-screen draw.
    pub fn black_and_white_boxes(&self) -> &[Rect] {
        &self.bw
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
        let black = frame(|x, y| if (x, y) == (3, 1) { 0 } else { 15 });
        let u = diff(&E1003, AREA, &old, &black).unwrap();
        assert_eq!(
            (u.area, u.waveform),
            (Rect::new(32, 11, 4, 1), Waveform::Du)
        );
        // Equal pixels over all four rows change nothing.
        assert_eq!(diff(&E1003, AREA, &old, &old), None);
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
}
