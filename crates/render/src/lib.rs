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

    /// Reduces `line`, whose first pixel is at (`x0`, `y`), to levels in `out`.
    ///
    /// The zones crossing the line are found once; between them a run of pixels is one pass
    /// through a table, and a run of paper is filled.
    pub fn reduce(&self, line: &[Grey], x0: u16, y: u16, zones: &Zones, out: &mut [u8]) {
        debug_assert!(out.len() >= line.len());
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
            let (from, to) = ((pos - first) as usize, (next - first) as usize);
            let (src, dst) = (&line[from..to], &mut out[from..to]);
            match kind {
                Zone::Cut => {
                    for (px, o) in src.iter().zip(dst) {
                        *o = if px.0 >= 128 { top as u8 } else { 0 };
                    }
                }
                Zone::Picture if self.levels == 16 => {
                    let row = &DITHER[usize::from(y & 3)];
                    for (i, (px, o)) in src.iter().zip(dst).enumerate() {
                        let phase = usize::from((pos as usize + i) as u8 & 3);
                        *o = row[phase][usize::from(px.0)];
                    }
                }
                Zone::Picture => {
                    let row = &BAYER[usize::from(y & 3)];
                    for (i, (px, o)) in src.iter().zip(dst).enumerate() {
                        let v = u32::from(px.0);
                        let (whole, rem) = (v * top / 255, v * top % 255);
                        let cell = row[usize::from((pos as usize + i) as u8 & 3)];
                        let threshold = (u32::from(cell) * 2 + 1) * 255 / 32;
                        *o = (whole + u32::from(rem > threshold)) as u8;
                    }
                }
                Zone::Plain => self.plain(src, dst),
            }
            pos = next;
        }
    }

    /// Rounds each grey to the nearest level.
    fn plain(&self, src: &[Grey], dst: &mut [u8]) {
        let top = self.levels - 1;
        if self.levels != 16 {
            for (px, o) in src.iter().zip(dst) {
                *o = ((u32::from(px.0) * u32::from(top) + 127) / 255) as u8;
            }
            return;
        }
        let (mut src, mut dst) = (src, dst);
        while !src.is_empty() {
            let paper = src.iter().take_while(|p| p.0 == 255).count();
            dst[..paper].fill(top);
            let ink = src[paper..].iter().take_while(|p| p.0 != 255).count();
            let end = paper + ink;
            for (px, o) in src[paper..end].iter().zip(&mut dst[paper..end]) {
                *o = LEVELS_16[usize::from(px.0)];
            }
            (src, dst) = (&src[end..], &mut dst[end..]);
        }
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

/// A whole screen of levels, row by row.
pub struct Frame {
    pub panel: Panel,
    pub levels: Vec<u8>,
}

impl Frame {
    /// All white.
    pub fn new(panel: Panel) -> Self {
        let n = usize::from(panel.width) * usize::from(panel.height);
        Self {
            panel,
            levels: vec![panel.levels - 1; n],
        }
    }

    pub fn row_mut(&mut self, y: u16) -> &mut [u8] {
        let w = usize::from(self.panel.width);
        let start = usize::from(y) * w;
        &mut self.levels[start..start + w]
    }

    /// The levels of `area`, row by row.
    pub fn area(&self, area: Rect) -> Vec<u8> {
        let (w, x, n) = (
            usize::from(self.panel.width),
            usize::from(area.x),
            usize::from(area.w),
        );
        let mut levels = Vec::with_capacity(n * usize::from(area.h));
        for y in usize::from(area.y)..usize::from(area.bottom()) {
            levels.extend_from_slice(&self.levels[y * w + x..][..n]);
        }
        levels
    }

    /// FNV-1a (32-bit) over every level, row by row.
    pub fn hash(&self) -> u32 {
        fnv1a(&self.levels)
    }

    /// The hash of each band of `rows` rows, top to bottom; the last band may be shorter.
    pub fn band_hashes(&self, rows: u16) -> Vec<u32> {
        let band = usize::from(rows.max(1)) * usize::from(self.panel.width);
        self.levels.chunks(band).map(fnv1a).collect()
    }

    /// Each level as a grey on 0-255.
    pub fn grey8(&self) -> Vec<u8> {
        let top = u32::from(self.panel.levels) - 1;
        self.levels
            .iter()
            .map(|&l| (u32::from(l) * 255 / top) as u8)
            .collect()
    }
}

fn fnv1a(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0x811c_9dc5, |h, &b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hash_follows_every_pixel() {
        // FNV-1a of "a" is a known vector.
        assert_eq!(fnv1a(b"a"), 0xe40c_292c);
        let mut frame = Frame::new(E1003);
        let white = frame.hash();
        let bands = frame.band_hashes(108);
        assert_eq!(bands.len(), 13);
        let last = usize::from(E1003.width) * usize::from(E1003.height) - 1;
        frame.levels[last] = 0;
        assert_ne!(frame.hash(), white);
        let changed = frame.band_hashes(108);
        assert_eq!(changed[..12], bands[..12]);
        assert_ne!(changed[12], bands[12]);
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
        let mut out = vec![0; ramp.len()];
        for zones in &layouts {
            for y in 0..16 {
                for x0 in 0..16 {
                    for v in 0..=255u8 {
                        let line = [Grey(v); 24];
                        let mut got = [0; 24];
                        E1003.reduce(&line, x0, y, zones, &mut got);
                        assert_eq!(got[..], reduce_per_pixel(&E1003, &line, x0, y, zones));
                    }
                    E1003.reduce(&ramp, x0, y, zones, &mut out);
                    assert_eq!(out, reduce_per_pixel(&E1003, &ramp, x0, y, zones));
                }
            }
        }
    }

    const PICTURE: Rect = Rect::new(0, 0, 16, 4);
    fn reduce(grey: &[u8], x0: u16, y: u16, zones: &Zones) -> Vec<u8> {
        let line: Vec<Grey> = grey.iter().map(|&g| Grey(g)).collect();
        let mut out = vec![0; line.len()];
        E1003.reduce(&line, x0, y, zones, &mut out);
        out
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
        let mut f = Frame::new(Panel {
            width: 3,
            height: 2,
            levels: 16,
            ..E1003
        });
        f.row_mut(1)[2] = 7;
        assert_eq!(f.levels, [15, 15, 15, 15, 15, 7]);
        assert_eq!(f.area(Rect::new(1, 0, 2, 2)), [15, 15, 15, 7]);
        assert_eq!(f.grey8(), [255, 255, 255, 255, 255, 119]);
    }
}
