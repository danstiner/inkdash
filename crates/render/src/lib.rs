use std::ops::Range;

mod gestures;
pub mod model;
mod pipeline;
mod press;
mod runner;
mod surface;
mod touch;
pub use gestures::{Direction, Event, Gestures};
pub use model::{Controller, send};
pub use pipeline::{Look, Pipeline, Update, Waveform, diff};
pub use press::{Control, PressTiming, Scheduler};
pub use runner::{Runner, Step};
pub use surface::Surface;
#[doc(hidden)]
pub use surface::Work;
pub use touch::{TouchMap, calibration};

/// Pixels in a word of packed levels.
const PER_WORD: usize = 4;

/// 4 x 4 ordered-dither matrix.
const BAYER: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

/// One pixel as Slint draws it: 0 black ..= 255 white.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
#[repr(transparent)]
pub struct Grey(pub u8);

/// Screen px.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
}

impl Rect {
    pub const fn new(x: u16, y: u16, w: u16, h: u16) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(&self) -> u16 {
        self.x.saturating_add(self.w)
    }

    pub fn bottom(&self) -> u16 {
        self.y.saturating_add(self.h)
    }

    pub fn contains(&self, x: u16, y: u16) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }

    /// Widened to the panel's grid (`align_x` columns) and kept on the screen.
    pub fn aligned(&self, panel: &Panel) -> Rect {
        let a = u32::from(panel.align_x.max(1));
        let x = (u32::from(self.x) / a * a).min(u32::from(panel.width));
        let right = (u32::from(self.right()).div_ceil(a) * a).min(u32::from(panel.width));
        let y = self.y.min(panel.height);
        let bottom = self.bottom().min(panel.height);
        Rect::new(x as u16, y, (right - x) as u16, bottom - y)
    }

    pub fn intersects(&self, o: &Rect) -> bool {
        self.x < o.right() && o.x < self.right() && self.y < o.bottom() && o.y < self.bottom()
    }

    /// The part in both; `None` when they do not intersect.
    pub fn overlap(&self, o: &Rect) -> Option<Rect> {
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        let (right, bottom) = (self.right().min(o.right()), self.bottom().min(o.bottom()));
        (x < right && y < bottom).then(|| Rect::new(x, y, right - x, bottom - y))
    }

    /// The smallest rect holding both.
    pub fn union(&self, o: &Rect) -> Rect {
        let (x, y) = (self.x.min(o.x), self.y.min(o.y));
        Rect::new(
            x,
            y,
            self.right().max(o.right()) - x,
            self.bottom().max(o.bottom()) - y,
        )
    }

    /// True when `inner` lies wholly inside.
    pub fn holds(&self, inner: Rect) -> bool {
        inner.x >= self.x
            && inner.y >= self.y
            && inner.right() <= self.right()
            && inner.bottom() <= self.bottom()
    }

    /// The words in one row of its packed levels.
    pub fn words(&self) -> usize {
        usize::from(self.w).div_ceil(PER_WORD)
    }
}

/// A control that takes a press, in screen px: the box it draws in, and the box a tap may land
/// in, which is that box and its reach.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ControlBox {
    pub drawn: Rect,
    pub tap: Rect,
}

/// A screen: its size in pixels and how many levels a pixel has (0 black ..= levels - 1 white).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Panel {
    pub width: u16,
    pub height: u16,
    pub levels: u8,
    /// The controller's horizontal grid for update areas: x and width are widened to multiples of it.
    /// The IT8951 packs four pixels a 16-bit word, so 4 is all it needs.
    pub align_x: u16,
    /// The controller's columns run right to left.
    pub mirror_x: bool,
    /// Common-electrode voltage, in millivolts.
    pub vcom_mv: u16,
    /// Up to this temperature the fast waveform (DU) is allowed.
    pub fast_celsius: u16,
    pub touch: TouchMap,
}

pub const E1003: Panel = Panel {
    width: 1872,
    height: 1404,
    levels: 16,
    align_x: 4,
    mirror_x: true,
    vcom_mv: 1400,
    fast_celsius: 45,
    touch: TouchMap {
        swap: false,
        mirror_x: false,
        mirror_y: false,
    },
};

/// Where a pixel is not simply rounded to the nearest level.
///
/// An update whose changed pixels all end black or white can use DU; any grey needs GC16.
#[derive(Clone, Copy, Debug, Default)]
pub struct Zones<'a> {
    /// Pictures: ordered dither, so smooth tones don't band.
    pub pictures: &'a [Rect],
    /// A pressed control, while it is pressed: black or white, so the panel's
    /// fast waveform (DU) can draw it. Wins over a picture zone.
    pub cut: &'a [Rect],
}

impl Panel {
    pub const fn screen(&self) -> Rect {
        Rect::new(0, 0, self.width, self.height)
    }

    /// Panics unless packed levels can hold this panel's pixels: a level is four bits, and
    /// the screen and every area on its grid are whole words wide.
    pub(crate) fn check(&self) {
        assert!(
            self.levels <= 16,
            "{} levels are over four bits",
            self.levels
        );
        let grid = usize::from(self.align_x);
        assert!(
            grid.is_multiple_of(PER_WORD) && usize::from(self.width).is_multiple_of(grid),
            "a {grid}-px grid on a screen {} px wide is not whole words",
            self.width
        );
    }

    /// Where the pixel `i` px into a packed row of `w` is: its word, and the shift of its
    /// nibble there.
    fn nibble(&self, i: usize, w: usize) -> (usize, u32) {
        let column = if self.mirror_x {
            w.div_ceil(PER_WORD) * PER_WORD - 1 - i
        } else {
            i
        };
        (column / PER_WORD, (column % PER_WORD * 4) as u32)
    }

    /// The words that hold the `n` px starting `i` px into a packed row of `w`.
    fn span(&self, i: usize, n: usize, w: usize) -> Range<usize> {
        let (from, to) = (i / PER_WORD, (i + n).div_ceil(PER_WORD));
        if self.mirror_x {
            let all = w.div_ceil(PER_WORD);
            all - to..all - from
        } else {
            from..to
        }
    }

    /// Where the `w` px from (`x`, `y`) are in the packed levels of `area`, which holds them.
    /// Both are on the 4-px grid.
    pub fn words_at(&self, area: Rect, x: u16, y: u16, w: u16) -> Range<usize> {
        let row = usize::from(y - area.y) * area.words();
        let span = self.span(usize::from(x - area.x), w.into(), area.w.into());
        row + span.start..row + span.end
    }

    /// Where the pixel at (`x`, `y`) is in the packed levels of `area`.
    pub(crate) fn nibble_at(&self, area: Rect, x: u16, y: u16) -> (usize, u32) {
        let (word, shift) = self.nibble(usize::from(x - area.x), area.w.into());
        (usize::from(y - area.y) * area.words() + word, shift)
    }

    /// Four levels, left to right, as one word.
    fn word(&self, l: [u16; PER_WORD]) -> u16 {
        if self.mirror_x {
            l[0] << 12 | l[1] << 8 | l[2] << 4 | l[3]
        } else {
            l[0] | l[1] << 4 | l[2] << 8 | l[3] << 12
        }
    }

    /// A word of four pixels at `level`.
    pub(crate) fn flat(level: u8) -> u16 {
        u16::from(level) * 0x1111
    }

    /// Writes `level(i)` for each pixel `i` of `run` into `out`, a packed row of `w` px. Other
    /// pixels' nibbles stay.
    fn write(&self, out: &mut [u16], w: usize, run: Range<usize>, level: &impl Fn(usize) -> u16) {
        let mut i = run.start;
        while i < run.end {
            let end = ((i / PER_WORD + 1) * PER_WORD).min(run.end);
            let at = self.nibble(i, w).0;
            if end - i == PER_WORD {
                // A whole word is built from nothing, its pixels at fixed places.
                let mut word = 0;
                for j in 0..PER_WORD {
                    let place = if self.mirror_x { PER_WORD - 1 - j } else { j };
                    word |= level(i + j) << (4 * place);
                }
                out[at] = word;
            } else {
                for j in i..end {
                    put(out, self.nibble(j, w), level(j));
                }
            }
            i = end;
        }
    }

    /// Packs levels held one a byte, in rows of `w`: the form of `Frame::levels`.
    pub fn pack(&self, w: u16, levels: &[u8]) -> Vec<u16> {
        let (w, words) = (
            usize::from(w).max(1),
            usize::from(w).div_ceil(PER_WORD).max(1),
        );
        let mut packed = vec![Self::flat(self.levels - 1); levels.len() / w * words];
        for (row, out) in levels.chunks(w).zip(packed.chunks_mut(words)) {
            self.write(out, w, 0..w, &|i| row[i].into());
        }
        packed
    }

    /// The levels of one packed row of `w` px, left to right.
    fn levels_of(&self, row: &[u16], w: usize) -> impl Iterator<Item = u8> {
        let (mirror, n) = (self.mirror_x, row.len());
        let levels = (0..n).flat_map(move |k| {
            let word = row[if mirror { n - 1 - k } else { k }];
            let shift = move |j: u32| if mirror { 12 - 4 * j } else { 4 * j };
            (0..PER_WORD as u32).map(move |j| (word >> shift(j)) as u8 & 0xF)
        });
        levels.take(w)
    }

    /// One level a byte, left to right, from packed rows of `w` px.
    pub fn unpack(&self, w: u16, packed: &[u16]) -> Vec<u8> {
        let (w, words) = (usize::from(w), usize::from(w).div_ceil(PER_WORD).max(1));
        let rows = packed.chunks(words);
        rows.flat_map(|row| self.levels_of(row, w)).collect()
    }

    /// Reduces `line`, whose first pixel is at (`x0`, `y`), to levels in `out`, a packed row of
    /// as many pixels.
    ///
    /// The zones crossing the line are found once; between them a run of pixels is one pass
    /// through a table, four to a word, and a word of paper is written whole.
    pub fn reduce(&self, line: &[Grey], x0: u16, y: u16, zones: &Zones, out: &mut [u16]) {
        debug_assert!(out.len() >= line.len().div_ceil(PER_WORD));
        let top = u32::from(self.levels) - 1;
        let (first, end) = (u32::from(x0), u32::from(x0) + line.len() as u32);
        let crosses = |r: &&Rect| {
            r.y <= y && y < r.bottom() && u32::from(r.x) < end && first < u32::from(r.right())
        };
        let mut pos = first;
        while pos < end {
            let at = |r: &&Rect| u32::from(r.x) <= pos && pos < u32::from(r.right());
            let kind = if zones.cut.iter().filter(crosses).any(|r| at(&r)) {
                Zone::Cut
            } else if zones.pictures.iter().filter(crosses).any(|r| at(&r)) {
                Zone::Picture
            } else {
                Zone::Plain
            };
            // The next place a crossing zone starts or ends.
            let next = (zones.cut.iter().chain(zones.pictures))
                .filter(crosses)
                .flat_map(|r| [u32::from(r.x), u32::from(r.right())])
                .filter(|&e| e > pos)
                .fold(end, u32::min);
            let run = (pos - first) as usize..(next - first) as usize;
            // One pixel of the zone as a level.
            let level = |i: usize| {
                let grey = u32::from(line[i].0);
                let level = match kind {
                    Zone::Cut if grey >= 128 => top,
                    Zone::Cut => 0,
                    Zone::Picture if self.levels == 16 => {
                        let phase = (usize::from(x0) + i) & 3;
                        u32::from(DITHER[usize::from(y & 3)][phase][usize::from(line[i].0)])
                    }
                    Zone::Picture => {
                        let (whole, rem) = (grey * top / 255, grey * top % 255);
                        let cell = BAYER[usize::from(y & 3)][(usize::from(x0) + i) & 3];
                        let threshold = (u32::from(cell) * 2 + 1) * 255 / 32;
                        whole + u32::from(rem > threshold)
                    }
                    Zone::Plain => (grey * top + 127) / 255,
                };
                level as u16
            };
            match kind {
                // Words start at the line's first pixel: only a line on the 4-px grid has its
                // column phases at the words' places.
                Zone::Picture if self.levels == 16 && x0 & 3 == 0 => {
                    let tables = &DITHER_WORDS[usize::from(self.mirror_x)][usize::from(y & 3)];
                    self.picture(tables, line, out, run, &level)
                }
                Zone::Plain if self.levels == 16 => self.lookup(&LEVELS_16, line, out, run, &level),
                Zone::Cut if self.levels == 16 => self.lookup(&CUT_16, line, out, run, &level),
                _ => self.write(out, line.len(), run, &level),
            }
            pos = next;
        }
    }

    /// Writes the level `table` gives each grey of `run`: four pixels a word, and the pixels
    /// before and after the whole words through `single`, which gives the same levels.
    fn lookup(
        &self,
        table: &[u8; 256],
        line: &[Grey],
        out: &mut [u16],
        run: Range<usize>,
        single: &impl Fn(usize) -> u16,
    ) {
        let from = run.start.div_ceil(PER_WORD) * PER_WORD;
        let to = run.end / PER_WORD * PER_WORD;
        if from >= to {
            return self.write(out, line.len(), run, single);
        }
        self.write(out, line.len(), run.start..from, single);
        let words = &mut out[self.span(from, to - from, line.len())];
        let groups = line[from..to].as_chunks::<PER_WORD>().0;
        let level = |p: Grey| u16::from(table[usize::from(p.0)]);
        let put = |(group, word): (&[Grey; PER_WORD], &mut u16)| {
            let [a, b, c, d] = *group;
            // Four pixels of paper need no table: white is the top level in each.
            *word = if a.0 & b.0 & c.0 & d.0 == 255 {
                0xFFFF
            } else {
                self.word([level(a), level(b), level(c), level(d)])
            };
        };
        if self.mirror_x {
            groups.iter().zip(words.iter_mut().rev()).for_each(put);
        } else {
            groups.iter().zip(words).for_each(put);
        }
        self.write(out, line.len(), to..run.end, single);
    }
}

impl Panel {
    /// Writes the dithered levels of `run` four pixels a word, each from its place's table, and
    /// the pixels before and after the whole words through `single`, which gives the same levels.
    fn picture(
        &self,
        tables: &RowTables,
        line: &[Grey],
        out: &mut [u16],
        run: Range<usize>,
        single: &impl Fn(usize) -> u16,
    ) {
        let from = run.start.div_ceil(PER_WORD) * PER_WORD;
        let to = run.end / PER_WORD * PER_WORD;
        if from >= to {
            return self.write(out, line.len(), run, single);
        }
        self.write(out, line.len(), run.start..from, single);
        let words = &mut out[self.span(from, to - from, line.len())];
        let groups = line[from..to].as_chunks::<PER_WORD>().0;
        let put = |(group, word): (&[Grey; PER_WORD], &mut u16)| {
            *word = tables[0][usize::from(group[0].0)]
                | tables[1][usize::from(group[1].0)]
                | tables[2][usize::from(group[2].0)]
                | tables[3][usize::from(group[3].0)];
        };
        if self.mirror_x {
            groups.iter().zip(words.iter_mut().rev()).for_each(put);
        } else {
            groups.iter().zip(words).for_each(put);
        }
        self.write(out, line.len(), to..run.end, single);
    }
}

#[derive(Clone, Copy)]
enum Zone {
    Cut,
    Picture,
    Plain,
}

/// Each grey rounded to the nearest of 16 levels.
const LEVELS_16: [u8; 256] = {
    let mut t = [0; 256];
    let mut v = 0;
    while v < 256 {
        t[v] = ((v * 15 + 127) / 255) as u8;
        v += 1;
    }
    t
};

/// Each grey as black or white, the 16 levels' two ends: a cut zone's levels.
const CUT_16: [u8; 256] = {
    let mut t = [0; 256];
    let mut v = 128;
    while v < 256 {
        t[v] = 15;
        v += 1;
    }
    t
};

/// Each grey dithered to one of 16 levels, indexed `[y & 3][x & 3][grey]`.
const DITHER: [[[u8; 256]; 4]; 4] = {
    let mut t = [[[0; 256]; 4]; 4];
    let mut y = 0;
    while y < 4 {
        let mut x = 0;
        while x < 4 {
            let threshold = (BAYER[y][x] as u32 * 2 + 1) * 255 / 32;
            let mut v = 0;
            while v < 256 {
                let (whole, rem) = (v * 15 / 255, v * 15 % 255);
                t[y][x][v as usize] = (whole + (rem > threshold) as u32) as u8;
                v += 1;
            }
            x += 1;
        }
        y += 1;
    }
    t
};

/// One row phase's dither as words: `[place in the word][grey]` is the level, already in the
/// nibble of that place.
type RowTables = [[u16; 256]; PER_WORD];

/// `DITHER` as words, indexed `[mirror][y & 3]`: a pixel's level in its nibble, for the column
/// phase that its place in the word has when a line starts on the 4-px grid.
const DITHER_WORDS: [[RowTables; 4]; 2] = {
    let mut t = [[[[0; 256]; PER_WORD]; 4]; 2];
    let (mut m, mut y, mut j, mut v) = (0, 0, 0, 0);
    while m < 2 {
        while y < 4 {
            while j < PER_WORD {
                while v < 256 {
                    let shift = 4 * if m == 1 { PER_WORD - 1 - j } else { j };
                    t[m][y][j][v] = (DITHER[y][j][v] as u16) << shift;
                    v += 1;
                }
                v = 0;
                j += 1;
            }
            j = 0;
            y += 1;
        }
        y = 0;
        m += 1;
    }
    t
};

/// Sets the nibble at `shift` of word `word` of packed levels.
pub(crate) fn put(levels: &mut [u16], (word, shift): (usize, u32), level: u16) {
    levels[word] = levels[word] & !(0xF << shift) | level << shift;
}

/// The low bit of each nibble of `v` that is not zero.
fn nonzero(v: u16) -> u16 {
    (v | v >> 1 | v >> 2 | v >> 3) & 0x1111
}

/// The pixels of a packed word that changed and end neither black nor at the top level, one
/// bit for each: `changed` is the old word xor the new, `tops` a word of the top level.
pub(crate) fn ends_grey(changed: u16, new: u16, tops: u16) -> u16 {
    nonzero(changed) & nonzero(new) & nonzero(new ^ tops)
}

/// A whole screen of levels, packed four to a 16-bit word as the IT8951 takes them.
///
/// A row is `width / 4` words. A word's low nibble is the pixel at the lowest of its four
/// controller columns; on a mirrored panel those run right to left, so a row's words do
/// too, and the pixels in each. An area on the 4-px grid is whole words in every row, and
/// those words, row after row, are what a load of it sends.
pub struct Frame {
    pub panel: Panel,
    pub levels: Vec<u16>,
}

impl Frame {
    /// All white.
    pub fn new(panel: Panel) -> Self {
        panel.check();
        let n = panel.screen().words() * usize::from(panel.height);
        Self {
            panel,
            levels: vec![Panel::flat(panel.levels - 1); n],
        }
    }

    pub fn level(&self, x: u16, y: u16) -> u8 {
        let (word, shift) = self.panel.nibble_at(self.panel.screen(), x, y);
        (self.levels[word] >> shift) as u8 & 0xF
    }

    /// Sets every pixel of `area` to `level`.
    pub fn fill(&mut self, area: Rect, level: u8) {
        let (panel, screen) = (self.panel, self.panel.screen());
        for y in area.y..area.bottom() {
            for x in area.x..area.right() {
                put(
                    &mut self.levels,
                    panel.nibble_at(screen, x, y),
                    level.into(),
                );
            }
        }
    }

    /// The packed levels of row `y`.
    pub fn row(&self, y: u16) -> &[u16] {
        self.span(0, y, self.panel.width)
    }

    /// The words of the `w` px from (`x`, `y`), on the 4-px grid.
    pub fn span(&self, x: u16, y: u16, w: u16) -> &[u16] {
        &self.levels[self.panel.words_at(self.panel.screen(), x, y, w)]
    }

    pub fn span_mut(&mut self, x: u16, y: u16, w: u16) -> &mut [u16] {
        &mut self.levels[self.panel.words_at(self.panel.screen(), x, y, w)]
    }

    /// The packed levels of `area`, row by row.
    pub fn area(&self, area: Rect) -> Vec<u16> {
        let mut levels = Vec::with_capacity(area.words() * usize::from(area.h));
        for y in area.y..area.bottom() {
            levels.extend_from_slice(self.span(area.x, y, area.w));
        }
        levels
    }

    /// Every level of rows `ys`, row by row, left to right.
    fn each(&self, ys: Range<u16>) -> impl Iterator<Item = u8> {
        let w = usize::from(self.panel.width);
        ys.flat_map(move |y| self.panel.levels_of(self.row(y), w))
    }

    /// One level a byte, row by row.
    pub fn unpacked(&self) -> Vec<u8> {
        self.each(0..self.panel.height).collect()
    }

    /// FNV-1a (32-bit) over the levels of rows `ys`, a byte each, left to right: a word at a
    /// time, its four pixels in screen order.
    fn fnv1a(&self, ys: Range<u16>) -> u32 {
        let step = |h: u32, level: u16| (h ^ u32::from(level & 0xF)).wrapping_mul(FNV_PRIME);
        let mut h = FNV_START;
        for y in ys {
            let row = self.row(y);
            if self.panel.mirror_x {
                for &w in row.iter().rev() {
                    h = step(step(step(step(h, w >> 12), w >> 8), w >> 4), w);
                }
            } else {
                for &w in row {
                    h = step(step(step(step(h, w), w >> 4), w >> 8), w >> 12);
                }
            }
        }
        h
    }

    /// FNV-1a (32-bit) over every level, a byte each, row by row.
    pub fn hash(&self) -> u32 {
        self.fnv1a(0..self.panel.height)
    }

    /// The hash of each band of `rows` rows, top to bottom; the last band may be shorter.
    pub fn band_hashes(&self, rows: u16) -> Vec<u32> {
        let (rows, h) = (rows.max(1), self.panel.height);
        let bands = (0..h).step_by(rows.into());
        bands
            .map(|y| self.fnv1a(y..y.saturating_add(rows).min(h)))
            .collect()
    }

    /// Each level as a grey on 0-255.
    pub fn grey8(&self) -> Vec<u8> {
        let top = u32::from(self.panel.levels) - 1;
        self.each(0..self.panel.height)
            .map(|l| (u32::from(l) * 255 / top) as u8)
            .collect()
    }
}

const FNV_START: u32 = 0x811c_9dc5;
const FNV_PRIME: u32 = 0x0100_0193;

/// Three ways to dither a whole picture line, for the bench to compare. The line starts on the
/// 4-px grid and the words are in the mirrored order of `E1003`.
#[doc(hidden)]
pub mod variants {
    use super::{BAYER, DITHER_WORDS, Grey, PER_WORD, RowTables};

    /// `DITHER_WORDS` read from rodata in flash.
    pub fn flash(line: &[Grey], y: u16, out: &mut [u16]) {
        words(&DITHER_WORDS[1][usize::from(y & 3)], line, out);
    }

    /// The same tables in RAM, made once.
    pub struct Ram(Box<[RowTables; 4]>);

    impl Ram {
        pub fn new() -> Self {
            Self(Box::new(DITHER_WORDS[1]))
        }

        pub fn reduce(&self, line: &[Grey], y: u16, out: &mut [u16]) {
            words(&self.0[usize::from(y & 3)], line, out);
        }
    }

    impl Default for Ram {
        fn default() -> Self {
            Self::new()
        }
    }

    fn words(t: &RowTables, line: &[Grey], out: &mut [u16]) {
        let groups = line.as_chunks::<PER_WORD>().0;
        for (g, w) in groups.iter().zip(out.iter_mut().rev()) {
            *w = t[0][usize::from(g[0].0)]
                | t[1][usize::from(g[1].0)]
                | t[2][usize::from(g[2].0)]
                | t[3][usize::from(g[3].0)];
        }
    }

    /// `v / 17` for `v` in 0..=271, as `(15 v + 15) >> 8`.
    pub const fn div17(v: u32) -> u32 {
        (15 * v + 15) >> 8
    }

    /// What each phase adds before the divide: 16 less the cell's cut in whole 17ths of a level,
    /// in the lanes of a pair of pixels.
    const ADD: [[u32; 4]; 4] = {
        let mut t = [[0; 4]; 4];
        let (mut y, mut x) = (0, 0);
        while y < 4 {
            while x < 4 {
                let threshold = (BAYER[y][x] as u32 * 2 + 1) * 255 / 32;
                t[y][x] = 16 - threshold / 15;
                x += 1;
            }
            x = 0;
            y += 1;
        }
        t
    };

    /// Two pixels' levels at once, in 16-bit lanes: `(v + d) / 17`.
    #[inline(always)]
    fn pair(a: Grey, b: Grey, d0: u32, d1: u32) -> u32 {
        let x = u32::from(a.0) + d0 | (u32::from(b.0) + d1) << 16;
        (x * 15 + 0x000F_000F) >> 8 & 0x000F_000F
    }

    /// The arithmetic in place of tables: two pixels to a register.
    pub fn lanes(line: &[Grey], y: u16, out: &mut [u16]) {
        let d = &ADD[usize::from(y & 3)];
        let groups = line.as_chunks::<PER_WORD>().0;
        for (g, w) in groups.iter().zip(out.iter_mut().rev()) {
            // The mirrored word has the last pixel lowest: l3 | l1 << 8 | l2 << 16 | l0 << 24.
            let t = pair(g[3], g[2], d[3], d[2]) | pair(g[1], g[0], d[1], d[0]) << 8;
            *w = (t >> 12 | t) as u16;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// FNV-1a (32-bit) a byte at a time.
    fn fnv1a(bytes: impl Iterator<Item = u8>) -> u32 {
        bytes.fold(FNV_START, |h, b| (h ^ u32::from(b)).wrapping_mul(FNV_PRIME))
    }

    #[test]
    fn a_hash_follows_every_pixel() {
        // FNV-1a of "a" is a known vector.
        assert_eq!(fnv1a(b"a".iter().copied()), 0xe40c_292c);
        let mut frame = Frame::new(E1003);
        let white = frame.hash();
        // A level is hashed as a byte, whatever holds it.
        let n = usize::from(E1003.width) * usize::from(E1003.height);
        assert_eq!(white, fnv1a(std::iter::repeat_n(15, n)));
        let bands = frame.band_hashes(108);
        assert_eq!(bands.len(), 13);
        frame.fill(Rect::new(E1003.width - 1, E1003.height - 1, 1, 1), 0);
        assert_ne!(frame.hash(), white);
        assert_eq!(frame.hash(), fnv1a(frame.unpacked().into_iter()));
        let changed = frame.band_hashes(108);
        assert_eq!(changed[..12], bands[..12]);
        assert_ne!(changed[12], bands[12]);
        // The bytes are in screen order, mirrored or not.
        for panel in [E1003, UNMIRRORED] {
            let mut frame = Frame::new(panel);
            for x in 0..16 {
                frame.fill(Rect::new(41 + x, 7, 1, 1), x as u8);
            }
            let levels = frame.unpacked();
            assert_eq!(frame.hash(), fnv1a(levels.iter().copied()));
            let band = 108 * usize::from(panel.width);
            assert_eq!(
                frame.band_hashes(108)[0],
                fnv1a(levels[..band].iter().copied())
            );
        }
    }

    const UNMIRRORED: Panel = Panel {
        mirror_x: false,
        ..E1003
    };

    #[test]
    fn a_frame_is_packed_as_the_controller_takes_it() {
        let levels: Vec<u8> = (0..8).collect();
        // Four pixels a word, the first in the low nibble.
        assert_eq!(UNMIRRORED.pack(8, &levels), [0x3210, 0x7654]);
        // Mirrored, the controller's columns run right to left.
        assert_eq!(E1003.pack(8, &levels), [0x4567, 0x0123]);
        for panel in [UNMIRRORED, E1003] {
            let mut frame = Frame::new(panel);
            for x in 0..8 {
                frame.fill(Rect::new(16 + x, 5, 1, 1), x as u8);
            }
            let area = Rect::new(16, 5, 8, 1);
            assert_eq!(frame.area(area), panel.pack(8, &levels));
            assert_eq!(frame.span(16, 5, 8), frame.area(area));
            assert_eq!((frame.level(15, 5), frame.level(19, 5)), (15, 3));
            assert_eq!(panel.unpack(8, &frame.area(area)), levels);
            // The area's words are where the controller's own columns put them in the row.
            let first = if panel.mirror_x { (1872 - 24) / 4 } else { 4 };
            assert_eq!(frame.row(5)[first..first + 2], frame.area(area));
            assert_eq!(panel.words_at(Rect::new(8, 4, 32, 4), 16, 5, 8).len(), 2);
        }
    }

    #[test]
    fn packing_and_unpacking_are_inverses_at_any_width() {
        for panel in [UNMIRRORED, E1003] {
            for w in 1..=13u16 {
                let levels: Vec<u8> = (0..w * 3).map(|i| (i * 7 % 16) as u8).collect();
                let packed = panel.pack(w, &levels);
                assert_eq!(packed.len(), usize::from(w).div_ceil(4) * 3);
                assert_eq!(panel.unpack(w, &packed), levels, "{w} px");
            }
        }
    }

    #[test]
    fn a_changed_pixel_that_ends_grey_is_found_in_its_word() {
        let tops = Panel::flat(15);
        // Black, white and a grey that stays: no changed pixel ends grey.
        assert_eq!(ends_grey(0x0F70 ^ 0xF070, 0xF070, tops), 0);
        assert_eq!(ends_grey(0x0F70 ^ 0x0F80, 0x0F80, tops), 0x0010);
        assert_eq!(ends_grey(0xFFFF ^ 0x1E8F, 0x1E8F, tops), 0x1110);
        // On a panel of four levels the top is 3: from black, levels 1 and 2 are the greys.
        assert_eq!(ends_grey(0x3210, 0x3210, Panel::flat(3)), 0x0110);
    }

    /// The per-pixel `reduce` the line-wise one replaced.
    fn reduce_per_pixel(panel: &Panel, line: &[Grey], x0: u16, y: u16, zones: &Zones) -> Vec<u8> {
        let top = u32::from(panel.levels) - 1;
        line.iter()
            .enumerate()
            .map(|(i, px)| {
                let x = x0 + i as u16;
                let v = u32::from(px.0);
                let level: u32 = if zones.cut.iter().any(|r| r.contains(x, y)) {
                    if v >= 128 { top } else { 0 }
                } else if zones.pictures.iter().any(|r| r.contains(x, y)) {
                    let (whole, rem) = (v * top / 255, v * top % 255);
                    let cell = BAYER[usize::from(y & 3)][usize::from(x & 3)];
                    let threshold = (u32::from(cell) * 2 + 1) * 255 / 32;
                    whole + u32::from(rem > threshold)
                } else {
                    (v * top + 127) / 255
                };
                level as u8
            })
            .collect()
    }

    #[test]
    fn the_dither_table_equals_the_arithmetic() {
        for y in 0..4 {
            for x in 0..4 {
                for v in 0..=255u32 {
                    let (whole, rem) = (v * 15 / 255, v * 15 % 255);
                    let threshold = (u32::from(BAYER[y][x]) * 2 + 1) * 255 / 32;
                    let want = whole + u32::from(rem > threshold);
                    assert_eq!(u32::from(DITHER[y][x][v as usize]), want, "{y} {x} {v}");
                }
            }
        }
    }

    #[test]
    fn the_new_reduce_equals_the_old_everywhere() {
        let cut = [Rect::new(5, 3, 9, 9)];
        let picture = [Rect::new(2, 0, 8, 16)];
        let inside = [Rect::new(4, 2, 6, 5)];
        let layouts = [
            Zones::default(),
            Zones {
                cut: &cut,
                pictures: &[],
            },
            Zones {
                cut: &[],
                pictures: &picture,
            },
            Zones {
                cut: &cut,
                pictures: &picture,
            },
            Zones {
                cut: &[],
                pictures: &inside,
            },
            Zones {
                cut: &inside,
                pictures: &picture,
            },
        ];
        let ramp: Vec<Grey> = (0..=255u8).chain((0..=255).rev()).map(Grey).collect();
        for panel in [E1003, UNMIRRORED] {
            let mut out = vec![0; ramp.len() / 4];
            for zones in &layouts {
                for y in 0..16 {
                    for x0 in 0..16 {
                        for v in 0..=255u8 {
                            let line = [Grey(v); 24];
                            let mut got = [0; 6];
                            panel.reduce(&line, x0, y, zones, &mut got);
                            assert_eq!(
                                panel.unpack(24, &got),
                                reduce_per_pixel(&panel, &line, x0, y, zones)
                            );
                        }
                        panel.reduce(&ramp, x0, y, zones, &mut out);
                        assert_eq!(
                            panel.unpack(512, &out),
                            reduce_per_pixel(&panel, &ramp, x0, y, zones)
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn a_picture_word_equals_its_four_pixels_dithered_one_by_one() {
        // A picture zone from every start to every end within and across words, on both panels,
        // every row phase, every grey, and lines starting on and off the 4-px grid.
        for panel in [E1003, UNMIRRORED] {
            for (start, len) in (0..8).flat_map(|s| (1..14).map(move |l| (s, l))) {
                let rect = [Rect::new(start, 0, len, 16)];
                let zones = Zones {
                    cut: &[],
                    pictures: &rect,
                };
                for y in 0..4 {
                    for x0 in [0, 4, 8, 1, 3] {
                        for v in 0..=255u8 {
                            let line: Vec<Grey> =
                                (0..24).map(|i| Grey(v ^ (i * 37) as u8)).collect();
                            let mut got = [0; 6];
                            panel.reduce(&line, x0, y, &zones, &mut got);
                            let want: Vec<u8> = (0..24)
                                .map(|i| {
                                    let x = x0 + i;
                                    if x >= start && x < start + len {
                                        DITHER[usize::from(y)][usize::from(x & 3)]
                                            [usize::from(line[usize::from(i)].0)]
                                    } else {
                                        LEVELS_16[usize::from(line[usize::from(i)].0)]
                                    }
                                })
                                .collect();
                            assert_eq!(panel.unpack(24, &got), want, "{start} {len} {y} {x0} {v}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn division_by_17_as_a_multiply_is_exact_to_271() {
        for v in 0..=271 {
            assert_eq!(variants::div17(v), v / 17, "{v}");
        }
    }

    #[test]
    fn the_variants_agree_with_the_product() {
        let ramp: Vec<Grey> = (0..=255u8).chain((0..=255).rev()).map(Grey).collect();
        let picture = [Rect::new(0, 0, 512, 4)];
        let zones = Zones {
            cut: &[],
            pictures: &picture,
        };
        let ram = variants::Ram::new();
        for y in 0..4 {
            let mut want = vec![0; 128];
            E1003.reduce(&ramp, 0, y, &zones, &mut want);
            let (mut flash, mut lanes, mut in_ram) = (vec![0; 128], vec![0; 128], vec![0; 128]);
            variants::flash(&ramp, y, &mut flash);
            variants::lanes(&ramp, y, &mut lanes);
            ram.reduce(&ramp, y, &mut in_ram);
            assert_eq!((&flash, &lanes, &in_ram), (&want, &want, &want), "{y}");
        }
    }

    #[test]
    fn paper_and_ink_meet_anywhere_in_a_word() {
        // Runs of paper and of ink of every length up to nine, from every start.
        for panel in [E1003, UNMIRRORED] {
            for (paper, ink, x0) in (1..10).flat_map(|p| (1..10).map(move |i| (p, i, p + i))) {
                let line: Vec<Grey> = (0..61)
                    .map(|i| {
                        Grey(if i % (paper + ink) < paper {
                            255
                        } else {
                            90 + i as u8
                        })
                    })
                    .collect();
                let mut out = vec![0; 16];
                panel.reduce(&line, x0, 0, &Zones::default(), &mut out);
                assert_eq!(
                    panel.unpack(61, &out),
                    reduce_per_pixel(&panel, &line, x0, 0, &Zones::default())
                );
            }
        }
    }

    const PICTURE: Rect = Rect::new(0, 0, 16, 4);
    fn reduce(grey: &[u8], x0: u16, y: u16, zones: &Zones) -> Vec<u8> {
        let line: Vec<Grey> = grey.iter().map(|&g| Grey(g)).collect();
        let mut out = vec![0; line.len().div_ceil(4)];
        E1003.reduce(&line, x0, y, zones, &mut out);
        E1003.unpack(line.len() as u16, &out)
    }
    fn pictures(r: &[Rect]) -> Zones<'_> {
        Zones {
            pictures: r,
            cut: &[],
        }
    }

    #[test]
    fn greys_round_to_the_nearest_level() {
        assert_eq!(
            reduce(&[0, 8, 9, 127, 128, 246, 247, 255], 0, 0, &Zones::default()),
            [0, 0, 1, 7, 8, 14, 15, 15]
        );
    }

    #[test]
    fn rounding_is_the_same_at_every_position() {
        for v in 0..=255u8 {
            let first = reduce(&[v], 0, 0, &Zones::default())[0];
            assert!(
                (first as i32 * 17 - v as i32).abs() <= 8,
                "grey {v} became {first}"
            );
            for (x, y) in (0..4).flat_map(|x| (0..4).map(move |y| (x, y))) {
                assert_eq!(
                    reduce(&[v], x, y, &Zones::default()),
                    [first],
                    "grey {v} at ({x}, {y})"
                );
            }
        }
    }

    #[test]
    fn exact_levels_are_never_dithered() {
        for n in 0..16u8 {
            for y in 0..4 {
                assert_eq!(reduce(&[n * 17; 8], 0, y, &pictures(&[PICTURE])), [n; 8]);
            }
        }
    }

    #[test]
    fn dither_keeps_the_mean() {
        for v in 0..=255u8 {
            let sum: u32 = (0..4)
                .flat_map(|y| reduce(&[v; 4], 0, y, &pictures(&[PICTURE])))
                .map(u32::from)
                .sum();
            assert!((sum * 17 / 16).abs_diff(v as u32) <= 1, "grey {v}");
        }
    }

    #[test]
    fn dither_is_anchored_to_the_screen() {
        let z = [PICTURE];
        let whole = reduce(&[100; 16], 0, 1, &pictures(&z));
        let (a, b) = (
            reduce(&[100; 5], 0, 1, &pictures(&z)),
            reduce(&[100; 11], 5, 1, &pictures(&z)),
        );
        assert_eq!(whole, [a, b].concat());
    }

    #[test]
    fn a_picture_zone_ends_exactly_at_its_edge() {
        // Grey 110 lies between levels 6 and 7: rounded it is 6, dithered it alternates.
        assert_eq!(
            reduce(&[110; 8], 0, 0, &pictures(&[Rect::new(2, 0, 4, 1)])),
            [6, 6, 7, 6, 7, 6, 6, 6]
        );
    }

    #[test]
    fn a_cut_zone_is_black_or_white() {
        let cut = [Rect::new(0, 0, 4, 1)];
        assert_eq!(
            reduce(
                &[0, 127, 128, 255, 100, 200],
                0,
                0,
                &Zones {
                    pictures: &[],
                    cut: &cut
                }
            ),
            [0, 0, 15, 15, 6, 12]
        );
        assert_eq!(
            reduce(
                &[110; 4],
                0,
                0,
                &Zones {
                    pictures: &[PICTURE],
                    cut: &cut
                }
            ),
            [0; 4]
        );
    }

    #[test]
    fn an_aligned_rect_stays_on_the_screen() {
        assert_eq!(
            Rect::new(17, 3, 2, 4).aligned(&E1003),
            Rect::new(16, 3, 4, 4)
        );
        assert_eq!(
            Rect::new(1860, 1400, 40, 40).aligned(&E1003),
            Rect::new(1860, 1400, 12, 4)
        );
        assert_eq!(
            Rect::new(32, 0, 16, 1).aligned(&E1003),
            Rect::new(32, 0, 16, 1)
        );
        let (a, b) = (Rect::new(0, 0, 4, 4), Rect::new(3, 5, 4, 1));
        assert!(a.intersects(&Rect::new(3, 3, 4, 4)) && !a.intersects(&b));
        assert_eq!(a.union(&b), Rect::new(0, 0, 7, 6));
        assert_eq!(
            (a.overlap(&Rect::new(3, 3, 4, 4)), a.overlap(&b)),
            (Some(Rect::new(3, 3, 1, 1)), None)
        );
    }

    #[test]
    fn rects_know_their_edges() {
        let r = Rect::new(2, 3, 4, 5);
        assert_eq!((r.right(), r.bottom()), (6, 8));
        assert!(r.contains(2, 3) && r.contains(5, 7) && !r.contains(6, 3) && !r.contains(2, 8));
        assert!(r.holds(Rect::new(3, 4, 3, 4)) && !r.holds(Rect::new(3, 4, 4, 4)));
        assert_eq!(
            (E1003.screen(), E1003.levels),
            (Rect::new(0, 0, 1872, 1404), 16)
        );
    }

    #[test]
    fn a_frame_starts_white_and_gives_grey_bytes() {
        let small = Panel {
            width: 4,
            height: 2,
            levels: 16,
            ..E1003
        };
        let mut f = Frame::new(small);
        f.fill(Rect::new(2, 1, 1, 1), 7);
        assert_eq!(f.unpacked(), [15, 15, 15, 15, 15, 15, 7, 15]);
        assert_eq!((f.level(2, 1), f.level(1, 1), f.row(1).len()), (7, 15, 1));
        assert_eq!(f.area(Rect::new(0, 1, 4, 1)), f.row(1));
        assert_eq!(f.grey8(), [255, 255, 255, 255, 255, 255, 119, 255]);
    }

    #[test]
    #[should_panic(expected = "not whole words")]
    fn a_frame_needs_a_screen_of_whole_words() {
        Frame::new(Panel { width: 6, ..E1003 });
    }
}
