//! The temperature hill: hours of temperature as a black shape, after the woodblock prints. The
//! ink is wiped thin at the foot, a cut is carved at every ten degrees Celsius with hairlines of
//! grain between, and frozen hours are hollow. Rain is thin lines falling from a dark band along
//! the top and snow is flakes of ink: more for harder, darker for likelier.
//!
//! It is painted a row at a time and keeps no picture. No trigonometry and no powers, whose last
//! bit differs between platforms. A row's loops over its pixels multiply, add and compare only:
//! the device has no instruction to divide a float or take its root, and with them a hill took
//! 90 ms.

use protocol::TemperatureScale;
use protocol::weather::Sky;
use render::Grey;

/// The hill's box is this tall, sky and all.
pub const TALL: usize = 152;
/// The highest hour stands this far above the box's bottom edge.
const TOP: f32 = 114.0;
/// The ink thins to paper over this much at the foot, and the lowest hour stands at least this
/// far above the edge: a label's digits reach 13 px under their level, so the low's stays over
/// ink.
const FADE: usize = 29;
/// The outline of a frozen stretch.
const OUTLINE: usize = 3;
/// The sky's marks stop this far above the hill.
const CLEAR: f32 = 5.0;
/// The dark band the rain falls from.
const BAND: usize = 22;
/// By intensity: the share of the rain's lines drawn, the share of the sky they are as long as
/// at least and at most, and the share of the snow's flakes drawn.
const LINES: [f32; 3] = [0.28, 0.55, 1.0];
const LONG: [(f32, f32); 3] = [(0.22, 0.50), (0.45, 0.80), (0.75, 1.0)];
const FLAKES: [f32; 3] = [0.22, 0.48, 1.0];
/// Rain's lines are about this far apart, and each snowflake has a square of this side.
const LINE_PX: usize = 5;
const FLAKE_PX: usize = 8;
/// The fewest hours a frozen or a thawed stretch has. A shorter one is drawn as what surrounds
/// it: a sliver of hollow or of ink reads as a flaw.
const STRETCH_HOURS: usize = 2;
/// The grain's hairlines: each wavers this far either way, a knot in each day pushes it up to
/// this far, and it is drawn over stretches of this many columns, straight within one.
const WAVER: f32 = 1.6;
const PUSH: f32 = 9.0;
const STRETCH_PX: usize = 8;
/// The most hairlines: 300 degrees of them, five Celsius apart.
const HAIRS_MAX: usize = 64;
/// Degrees beyond these are drawn as these. No weather is, and a wild number from the wire
/// would make a scale of thousands of lines.
const COLDEST: i16 = -150;
const HOTTEST: i16 = 150;
const PAPER: u8 = 255;

/// Where a temperature is in the hill's box.
///
/// The lowest hour is put at the top of the wash and the highest at [`TOP`]; then the bottom
/// edge drops to the next line of five degrees Celsius, so the edge is a round temperature and
/// the lines count up from it. Hours less than five degrees apart are scaled as if they were
/// that far apart: a still day is a low hill, not a degree made a cliff.
#[derive(Clone, Copy, Debug)]
pub struct Scale {
    /// The temperature at the bottom edge, and the px of a degree: the box has `TOP` px of
    /// them up to the highest hour.
    edge: i32,
    degree_px: f32,
    /// Ten degrees Celsius in the house's unit, counted from `freezing`: where the cuts are.
    step: i32,
    freezing: i32,
}

impl Scale {
    /// The scale of hours from `low` to `high` in `unit`. Fahrenheit's degrees are five ninths
    /// of the other's.
    pub fn of(low: i16, high: i16, unit: TemperatureScale) -> Scale {
        let (low, high) = (i32::from(clamped(low)), i32::from(clamped(high)));
        let freezing = i32::from(unit.freezing());
        let step = match unit {
            TemperatureScale::Celsius => 10,
            TemperatureScale::Fahrenheit => 18,
        };
        let half = step / 2;
        let top = low + (high - low).max(half);
        let foot = FADE as f32;
        let edge = (low - freezing) as f32 - foot / (TOP - foot) * (top - low) as f32;
        let edge = freezing + (edge / half as f32).floor() as i32 * half;
        Scale {
            edge,
            degree_px: TOP / (top - edge) as f32,
            step,
            freezing,
        }
    }

    /// How far down the box `degrees` is.
    pub fn level(&self, degrees: f32) -> f32 {
        TALL as f32 - (degrees - self.edge as f32) * self.degree_px
    }

    fn on_cut(&self, degrees: i32) -> bool {
        (degrees - self.freezing).rem_euclid(self.step) == 0
    }
}

fn clamped(degrees: i16) -> i16 {
    degrees.clamp(COLDEST, HOTTEST)
}

/// One of the rain's lines: where it ends, at `x` and `end` px down, how far it leans over the
/// box's height, where it starts, and its grey.
struct Line {
    x: f32,
    end: f32,
    lean: f32,
    top: f32,
    grey: u8,
}

/// One of the grain's hairlines: its level, the share of the knot's push it takes (down under
/// the knot, up over it), and where its waver starts.
struct Hair {
    level: f32,
    reach: f32,
    phase: f32,
}

/// A hill, shaped once from its hours and then painted row by row.
pub struct Hill {
    hour_px: usize,
    scale: Scale,
    /// What falls in each hour: [`Sky`] packed.
    sky: Vec<u8>,
    snows: bool,
    /// Each column's top, in px down the box.
    crest: Vec<f32>,
    /// Whether each column is of a frozen stretch, inside its outline.
    hollow: Vec<bool>,
    /// How dark the band is over each column at its top, of 200: none where no rain is.
    band: Vec<u8>,
    rain: Vec<Line>,
    hairs: Vec<Hair>,
    /// How far the knot pushes a hairline at each column of a day.
    push: Vec<f32>,
}

impl Hill {
    /// An empty hill with room for `hours`, each `hour_px` wide, so `set` allocates nothing.
    pub fn new(hours: usize, hour_px: usize) -> Hill {
        let width = hours * hour_px;
        Hill {
            hour_px,
            scale: Scale::of(0, 0, TemperatureScale::Celsius),
            sky: Vec::with_capacity(hours),
            snows: false,
            crest: Vec::with_capacity(width),
            hollow: Vec::with_capacity(width),
            band: Vec::with_capacity(width),
            rain: Vec::with_capacity(width / LINE_PX),
            hairs: Vec::with_capacity(HAIRS_MAX),
            push: Vec::with_capacity(24 * hour_px),
        }
    }

    /// Shapes the hill of `sky.len()` hours: `degrees` has their marks, one more than the
    /// hours, in `unit`.
    pub fn set(&mut self, degrees: &[i16], sky: &[u8], unit: TemperatureScale) {
        let hours = sky.len().min(degrees.len().saturating_sub(1));
        self.sky.clear();
        self.crest.clear();
        self.hollow.clear();
        self.band.clear();
        self.rain.clear();
        self.hairs.clear();
        self.push.clear();
        let hour_px = self.hour_px;
        if hours == 0 || hour_px == 0 {
            return;
        }
        self.sky.extend_from_slice(&sky[..hours]);
        let marks = &degrees[..=hours];
        let low = marks.iter().copied().min().unwrap_or(0);
        let high = marks.iter().copied().max().unwrap_or(0);
        self.scale = Scale::of(low, high, unit);
        // A curve through the hour marks (Catmull-Rom), so the crest has no corners.
        let at = |mark: isize| f32::from(clamped(marks[mark.clamp(0, hours as isize) as usize]));
        for x in 0..hours * hour_px {
            let hour = x as f32 / hour_px as f32;
            let i = (hour as isize).min(hours as isize - 1);
            let (p0, p1, p2, p3, t) = (at(i - 1), at(i), at(i + 1), at(i + 2), hour - i as f32);
            let degrees = 0.5
                * (2.0 * p1
                    + (p2 - p0) * t
                    + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t * t
                    + (3.0 * p1 - p0 - 3.0 * p2 + p3) * t * t * t);
            self.crest.push(self.scale.level(degrees));
            self.hollow.push(degrees <= f32::from(unit.freezing()));
        }
        self.outline();
        self.shape_sky();
        self.shape_grain(i32::from(clamped(high)));
    }

    /// Joins the short stretches to their neighbours, and leaves each frozen stretch its sides.
    fn outline(&mut self) {
        let (frozen, width) = (&mut self.hollow, self.crest.len());
        let stretch = |frozen: &[bool], from: usize| {
            (from..width)
                .find(|x| frozen[*x] != frozen[from])
                .unwrap_or(width)
        };
        // A stretch that is the whole hill has no neighbour to join.
        let mut from = 0;
        while from < width {
            let to = stretch(frozen, from);
            if to - from < STRETCH_HOURS * self.hour_px && (from > 0 || to < width) {
                let joined = !frozen[from];
                frozen[from..to].fill(joined);
                from = 0;
                continue;
            }
            from = to;
        }
        // A frozen stretch is ink at each end, the box's sides included.
        let mut from = 0;
        while from < width {
            let to = stretch(frozen, from);
            if frozen[from] {
                let side = OUTLINE.min(to - from);
                frozen[from..from + side].fill(false);
                frozen[to - side..to].fill(false);
            }
            from = to;
        }
    }

    /// The band over each column and the rain's lines.
    fn shape_sky(&mut self) {
        let width = self.width();
        let hours = self.sky.len() as isize;
        let sky = |hour: isize| Sky::unpack(self.sky[hour.clamp(0, hours - 1) as usize]);
        self.snows = self
            .sky
            .iter()
            .any(|hour| Sky::unpack(*hour).is_some_and(|sky| sky.snow));
        // As dark as rain is likely, eased between the middles of the hours.
        let chance = |hour: isize| {
            let rain = sky(hour).filter(|sky| !sky.snow);
            rain.map_or(0.0, |sky| f32::from(sky.shade + 1) / 10.0)
        };
        for x in 0..width {
            let hour = x as f32 / self.hour_px as f32 - 0.5;
            let (i, t) = (hour.floor() as isize, hour - hour.floor());
            let t = t * t * (3.0 - 2.0 * t);
            let dark = chance(i) * (1.0 - t) + chance(i + 1) * t;
            self.band.push((200.0 * dark) as u8);
        }
        // As the prints cut it: thin lines, unevenly spaced, at two slants, each ending the
        // same way above the hill and starting higher the harder it rains.
        for k in 0..(width / LINE_PX) as u32 {
            let x = (k as f32 + noise(k, 0)) * LINE_PX as f32;
            let Some(sky) = sky((x as usize / self.hour_px) as isize).filter(|sky| !sky.snow)
            else {
                continue;
            };
            let hard = usize::from(sky.intensity.clamp(1, 3)) - 1;
            if noise(k, 1) > LINES[hard] {
                continue;
            }
            let end = self.crest[x as usize] - CLEAR;
            let (least, most) = LONG[hard];
            self.rain.push(Line {
                x,
                end,
                lean: if noise(k, 2) < 0.6 { 9.0 } else { 16.0 },
                top: (end - end * (least + (most - least) * noise(k, 3))) * 0.4,
                grey: shade(sky),
            });
        }
    }

    /// Between the cuts, hairlines as the plank's grain would leave: they waver and bend round
    /// a knot in each day, so they are only about level. Five degrees Celsius apart when a cut
    /// shows in the hours, under `high`, and one when none does, so a day of few degrees still
    /// has a scale.
    fn shape_grain(&mut self, high: i32) {
        let scale = self.scale;
        let cut_shows = (scale.edge + 1..high).any(|degrees| scale.on_cut(degrees));
        // In tenths of a degree, as a whole number: one of two float constants picked by a
        // whole-number test does not compile for the device (LLVM's Xtensa back end cannot
        // select the load it turns that into).
        let gap = if cut_shows {
            scale.step * 5
        } else {
            scale.step
        };
        let day_px = 24 * self.hour_px;
        let (knot_x, knot_y) = (0.71 * day_px as f32, (TALL - FADE) as f32 - 14.0);
        for x in 0..day_px {
            let beside = x as f32 - knot_x;
            self.push.push(PUSH * 900.0 / (beside * beside + 900.0));
        }
        for n in 1..=HAIRS_MAX {
            let degrees = scale.edge as f32 + (gap * n as i32) as f32 / 10.0;
            let level = scale.level(degrees);
            if level <= 2.0 {
                break;
            }
            // A cut has the place of every other line.
            if cut_shows && scale.on_cut(degrees.round() as i32) {
                continue;
            }
            // How far the knot pushes a line falls away with the line's distance from it.
            let from_knot = (level - knot_y).abs() / 22.0;
            let reach = 1.0 / (1.0 + from_knot + from_knot * from_knot / 2.0);
            self.hairs.push(Hair {
                level,
                reach: if level > knot_y { reach } else { -reach },
                phase: degrees * 0.16,
            });
        }
    }

    pub fn width(&self) -> usize {
        self.crest.len()
    }

    /// Paints row `y` of the box into `row`, which is as wide as the hill.
    pub fn paint_row(&self, y: usize, row: &mut [Grey]) {
        let row = &mut row[..self.width()];
        row.fill(Grey(PAPER));
        if y >= TALL || row.is_empty() {
            return;
        }
        self.band(y, row);
        self.rain(y, row);
        self.snow(y, row);
        let under = y as f32 + 1.0;
        for (x, pixel) in row.iter_mut().enumerate() {
            let cover = under - self.crest[x];
            if cover > 0.0 && !(self.hollow[x] && self.inside(x, y)) {
                ink(pixel, cover, 0);
            }
        }
        self.cuts(y, row);
        self.grain(y, row);
        if y >= TALL - FADE {
            // The ink wiped thin toward the foot.
            let wiped = (y + FADE - TALL) as f32 / FADE as f32;
            let thin = level(255.0 * wiped * wiped.sqrt().sqrt());
            for pixel in row {
                pixel.0 = pixel.0.max(thin);
            }
        }
    }

    /// Whether the pixel is inside the hill by an outline: under the crest and over the edge.
    fn inside(&self, x: usize, y: usize) -> bool {
        y as f32 >= self.crest[x] + OUTLINE as f32 && y + OUTLINE < TALL
    }

    /// The band along the top, which the rain falls from: it thins down its height.
    fn band(&self, y: usize, row: &mut [Grey]) {
        if y >= BAND {
            return;
        }
        let thins = 1.0 - y as f32 / BAND as f32;
        let thins = thins * thins.sqrt();
        let clear = y as f32 + CLEAR;
        for (x, pixel) in row.iter_mut().enumerate() {
            if self.band[x] > 0 && clear < self.crest[x] {
                pixel.0 = pixel.0.min(level(255.0 - f32::from(self.band[x]) * thins));
            }
        }
    }

    fn rain(&self, y: usize, row: &mut [Grey]) {
        let at = y as f32;
        for line in &self.rain {
            if at < line.top || at + 1.0 > line.end {
                continue;
            }
            let middle = line.x + line.lean * (line.end - at) * (1.0 / TALL as f32);
            let from = if middle > 1.0 {
                (middle - 1.0) as usize
            } else {
                0
            };
            for x in from..((middle + 3.0) as usize).min(row.len()) {
                let cover = 1.25 - (x as f32 + 0.5 - middle).abs();
                if at + CLEAR < self.crest[x] + 1.0 {
                    ink(&mut row[x], cover, line.grey);
                }
            }
        }
    }

    /// Snow as flakes of ink, of uneven size: at most one in each square of the sky.
    fn snow(&self, y: usize, row: &mut [Grey]) {
        if !self.snows {
            return;
        }
        let (width, at) = (row.len(), y as f32 + 0.5);
        for square_y in y.saturating_sub(FLAKE_PX / 2) / FLAKE_PX..=(y + FLAKE_PX / 2) / FLAKE_PX {
            for square_x in 0..width / FLAKE_PX {
                let k = (square_y * 4096 + square_x) as u32;
                let dy = at - (square_y as f32 + noise(k, 5)) * FLAKE_PX as f32;
                // The flake's edge, half a pixel past its radius of 1.2 to 3.2.
                let edge = 1.7 + noise(k, 4) * 2.0;
                if dy.abs() > edge {
                    continue;
                }
                let cx = (square_x as f32 + noise(k, 6)) * FLAKE_PX as f32;
                let sky = Sky::unpack(self.sky[cx as usize / self.hour_px]);
                let Some(sky) = sky.filter(|sky| sky.snow) else {
                    continue;
                };
                let hard = usize::from(sky.intensity.clamp(1, 3)) - 1;
                if noise(k, 7) > FLAKES[hard] || at - dy > self.crest[cx as usize] - 8.0 {
                    continue;
                }
                let from = if cx > edge { (cx - edge) as usize } else { 0 };
                let to = ((cx + edge + 1.0) as usize).min(width);
                for (x, pixel) in row.iter_mut().enumerate().take(to).skip(from) {
                    let dx = x as f32 + 0.5 - cx;
                    // About the edge less the distance, without the root.
                    let cover = (edge * edge - dx * dx - dy * dy) * 0.5;
                    ink(pixel, cover, shade(sky));
                }
            }
        }
    }

    /// The cuts, as a gouge leaves them: each swells from a point, wavers, and stops short of
    /// the hill's side. Paper through the ink, ink through a hollow.
    fn cuts(&self, y: usize, row: &mut [Grey]) {
        let scale = &self.scale;
        let first =
            scale.freezing + (scale.edge - scale.freezing).div_euclid(scale.step) * scale.step;
        for degrees in (first..).step_by(scale.step as usize) {
            let line = scale.level(degrees as f32) + 0.5;
            if line <= 2.5 {
                break;
            }
            let line = line as usize;
            let rows = line.saturating_sub(2)..(line + 5).min(TALL - OUTLINE);
            if line + 6 >= TALL || !rows.contains(&y) {
                continue;
            }
            let (middle, phase) = (line as f32 + 1.0, degrees as f32 * 0.16);
            let end = row.len().saturating_sub(OUTLINE);
            let mut x = OUTLINE;
            while x < end {
                if !self.inside(x, line) {
                    x += 1;
                    continue;
                }
                let from = x;
                while x < end && self.inside(x, line) {
                    x += 1;
                }
                let (left, right) = (from as f32 + 6.0, x as f32 - 7.0);
                for x in from + 6..x.saturating_sub(6) {
                    let at = x as f32;
                    // Three px thick, from a point over 40 px at each end.
                    let swell = lesser(at - left, right - at) * (1.0 / 40.0) + 0.15;
                    let thick = 3.0 * lesser(swell, 1.0);
                    let middle = middle + wave(at * (1.0 / 140.0) + phase) * 1.2;
                    let cover = thick * 0.5 + 0.5 - (y as f32 + 0.5 - middle).abs();
                    if self.hollow[x] {
                        ink(&mut row[x], cover, 0);
                    } else {
                        bare(&mut row[x], cover);
                    }
                }
            }
        }
    }

    fn grain(&self, y: usize, row: &mut [Grey]) {
        let at = y as f32 + 0.5;
        let (day_px, end) = (self.push.len(), row.len().saturating_sub(3));
        // Over the wash a line would be a scratch.
        let lowest = (TALL - FADE) as f32 - 4.0;
        for hair in &self.hairs {
            // The rows it can be in: its waver and its width either way, and the knot's push.
            let bend = PUSH * hair.reach;
            let (over, under) = if bend < 0.0 { (bend, 0.0) } else { (0.0, bend) };
            if at < hair.level + over - WAVER - 1.0 || at > hair.level + under + WAVER + 1.0 {
                continue;
            }
            let middle_at = |x: usize| {
                let waver = wave(x as f32 * (1.0 / 480.0) + hair.phase) * WAVER;
                hair.level + waver + self.push[x % day_px] * hair.reach
            };
            let (mut x, mut from) = (3, middle_at(3));
            while x < end {
                let to = middle_at(x + STRETCH_PX);
                // The knot bends a line at most 1.6 px over a stretch.
                if (at - from).abs() < 2.5 || (at - to).abs() < 2.5 {
                    let step = (to - from) * (1.0 / STRETCH_PX as f32);
                    let mut middle = from;
                    for x in x..(x + STRETCH_PX).min(end) {
                        let cover = 0.85 - (at - middle).abs();
                        if cover > 0.0
                            && middle >= self.crest[x] + 5.0
                            && middle < lowest
                            && !self.hollow[x]
                        {
                            bare(&mut row[x], cover);
                        }
                        middle += step;
                    }
                }
                (x, from) = (x + STRETCH_PX, to);
            }
        }
    }
}

/// The panel's grey nearest `value`, which is from 0 to 255.
fn level(value: f32) -> u8 {
    ((value * (1.0 / 17.0) + 0.5) as u8).min(15) * 17
}

/// Ink of `grey` over the pixel, covering this share of it.
fn ink(pixel: &mut Grey, cover: f32, grey: u8) {
    if cover >= 1.0 {
        pixel.0 = pixel.0.min(grey);
    } else if cover > 0.0 {
        pixel.0 = pixel.0.min(level(255.0 - cover * f32::from(PAPER - grey)));
    }
}

/// The pixel cut back to paper, over this share of it.
fn bare(pixel: &mut Grey, cover: f32) {
    if cover >= 1.0 {
        pixel.0 = PAPER;
    } else if cover > 0.0 {
        pixel.0 = pixel.0.max(level(cover * 255.0));
    }
}

/// The grey of the wire's ten shades: the likeliest is two levels from black.
fn shade(sky: Sky) -> u8 {
    (11 - sky.shade.min(9)) * 17
}

/// A fixed scatter from 0 to 1: the `n`th number of mark `k`.
fn noise(k: u32, n: u32) -> f32 {
    let mut bits = (k.wrapping_mul(8) + n).wrapping_mul(0x9e37_79b1);
    bits ^= bits >> 15;
    bits = bits.wrapping_mul(0x85eb_ca77);
    bits ^= bits >> 13;
    (bits >> 8) as f32 / (1 << 24) as f32
}

/// A wave between -1 and 1 that repeats every 1, in parabolas. `at` is over -1000.
fn wave(at: f32) -> f32 {
    // A whole number of waves on, so the cast rounds down.
    let at = at + 1024.0;
    let at = 2.0 * (at - (at as i32) as f32) - 1.0;
    4.0 * at * (1.0 - at.abs())
}

/// The lesser of two numbers, by a compare: `f32::min` is a call on the device.
fn lesser(a: f32, b: f32) -> f32 {
    if a < b { a } else { b }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_edge_is_a_five_degree_line_with_room_for_the_wash_over_it() {
        use TemperatureScale::{Celsius as C, Fahrenheit as F};
        // (low, high, unit), then the edge and the low's px above it.
        for ((low, high, unit), edge, foot) in [
            // Fahrenheit's lines are nine apart from 32: 41, 50, 59, 68.
            ((58, 84, F), 41, 45),
            ((78, 104, F), 68, 32),
            // A still day is scaled as nine degrees.
            ((50, 50, F), 41, 57),
            ((14, 27, C), 5, 47),
            ((-3, 4, C), -10, 57),
        ] {
            let scale = Scale::of(low, high, unit);
            assert_eq!(scale.edge, edge, "{low} to {high}");
            let low_px = TALL as f32 - scale.level(f32::from(low));
            assert_eq!(low_px.round() as i32, foot, "{low} to {high}");
            assert!(low_px >= FADE as f32, "{low} to {high}");
        }
        // Wild numbers are the coldest and the hottest drawn: a scale of 405 degrees.
        assert_eq!(Scale::of(i16::MIN, i16::MAX, C).edge, -255);
    }

    #[test]
    fn a_short_frost_is_ink_and_a_long_one_is_hollow_inside_its_outline() {
        let mut hill = Hill::new(24, 10);
        let mut degrees = [40; 25];
        degrees[3] = 30;
        degrees[12..=18].fill(30);
        hill.set(&degrees, &[Sky::CLEAR; 24], TemperatureScale::Fahrenheit);
        let hollow: Vec<usize> = (0..hill.width()).filter(|x| hill.hollow[*x]).collect();
        // The dip at three is under two hours wide. The frost from noon is hollow but for its
        // sides.
        let (first, last) = (hollow[0], hollow[hollow.len() - 1]);
        assert!(
            (110..125).contains(&first) && (175..190).contains(&last),
            "{first} to {last}"
        );
        assert_eq!(hollow.len(), last - first + 1);
        assert!(!hill.hollow[first - 1] && hill.crest[first - 1] > hill.crest[0]);
    }
}
