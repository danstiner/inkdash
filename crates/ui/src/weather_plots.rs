//! The weather page's painter: the lines, dots and bars of its two plots, which Slint cannot draw a
//! line at a time. No trigonometry, whose last bit differs between platforms.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use render::{E1003, Grey, Painter};
use slint::ComponentHandle;

use crate::weather_page::{
    BAR_PX, BAR_RULES, BASE_Y, DAY_PX, DAYS, HOUR_PX, LEFT, Plots, RIGHT, SCALE_PX, SCALE_TOP,
    StepPx,
};
use crate::{App, View, WeatherPagePlacement};

/// Two pixels of the plots' place, in the grey Slint draws it in (screens/weather.slint), white on
/// the panel. Another pair has something over the plots, a number or a pop-up, and is left. One
/// pixel is not enough: the faintest edge of a letter can be of that grey too.
const PLACE: [Grey; 2] = [Grey(254); 2];
const PAPER: Grey = Grey(255);
/// The panel's lightest level but one.
const RULE_GREY: u8 = 13 * 17;
/// The freezing line's dashes and the gaps between them.
const DASH_PX: u16 = 8;
/// Half of the temperature line.
const LINE_HALF: f32 = 2.0;
const DOT_RADIUS: f32 = 8.0;
/// Half of a hollow dot's ring, which is centred on the radius.
const RING_HALF: f32 = 2.0;
/// The outline of a bar of snow.
const OUTLINE_PX: u16 = 4;
/// The panel level of the lightest shade of the wire's ten: each shade is a level darker, so
/// the darkest is two from black, which the base line and the texts are.
const LIGHTEST_LEVEL: u8 = 11;
/// The rows of a cut-off bar that are left paper, from its top: a break in it.
const BREAK: Range<u16> = 8..12;

/// The rows of the day columns' sides beside each plot. Under the second `WeatherPagePlacement`
/// has them go on.
const SIDES: [Range<u16>; 2] = [
    SCALE_TOP - 24..SCALE_TOP + SCALE_PX + 56,
    BASE_Y - BAR_PX..BASE_Y + 4,
];
const SIDE_PX: u16 = 2;

thread_local! {
    /// What this thread's app shows on its weather page.
    static PLOTS: RefCell<Option<Plots>> = const { RefCell::new(None) };
}

/// Has the painter paint `plots` from now on. Returns whether they differ from the last ones;
/// Slint draws their place again only when `WeatherPageText.repaint` changes.
pub(crate) fn hold(plots: &Plots) -> bool {
    PLOTS.with_borrow_mut(|held| {
        let changed = held.as_ref() != Some(plots);
        if changed {
            *held = Some(plots.clone());
        }
        changed
    })
}

/// Paints the plots held, where `app`'s weather page has their place.
pub(crate) fn painter(app: &App) -> Painter {
    let placement = app.global::<WeatherPagePlacement>();
    let top = placement.get_plots_y() as u16;
    let rows = top..top + placement.get_plots_height() as u16;
    let app = app.as_weak();
    let brush = Rc::new(RefCell::new(Brush::new()));
    Box::new(move || {
        if app.upgrade()?.get_view() != View::WeatherPage {
            return None;
        }
        let (rows, brush) = (rows.clone(), brush.clone());
        Some(Box::new(move |y, x, line| {
            if !rows.contains(&y) {
                return;
            }
            PLOTS.with_borrow(|plots| {
                if let Some(plots) = plots {
                    brush.borrow_mut().paint(plots, y, x, line);
                }
            });
        }))
    })
}

struct Brush {
    /// The plots' own line: paper between two of them.
    own: Vec<Grey>,
    /// The parts of it that are painted. Only they are compared with Slint's line: most lines are
    /// nearly empty, and a comparison is per pixel.
    parts: Vec<Range<usize>>,
}

impl Brush {
    fn new() -> Brush {
        Brush {
            own: vec![PAPER; usize::from(E1003.width)],
            parts: Vec::new(),
        }
    }

    /// Paints row `y`, whose first pixel is column `x`, where `line` is of `PLACE`. Its pixels
    /// are an even number: Slint's lines are on the panel's 4-px grid.
    fn paint(&mut self, plots: &Plots, y: u16, x: u16, line: &mut [Grey]) {
        let (own, parts) = (&mut self.own[..line.len()], &mut self.parts);
        paint_line(
            plots,
            y,
            Row {
                x,
                line: own,
                parts,
            },
        );
        for part in &self.parts {
            let pairs = part.start / 2..part.end.div_ceil(2);
            let own = &self.own.as_chunks().0[pairs.clone()];
            for (pair, own) in line.as_chunks_mut().0[pairs].iter_mut().zip(own) {
                if *pair == PLACE {
                    *pair = *own;
                }
            }
        }
        for part in self.parts.drain(..) {
            self.own[part].fill(PAPER);
        }
    }
}

/// Paints the plots' row `y`. It only darkens, but for the insides of the hollow dots and the bars
/// of snow, which are paper.
fn paint_line(plots: &Plots, y: u16, mut row: Row) {
    let x = row.x;
    if SIDES.iter().any(|rows| rows.contains(&y)) {
        for column in 0..=DAYS as u16 {
            let side = LEFT + column * DAY_PX - SIDE_PX / 2;
            row.part(side, side + SIDE_PX).fill(Grey(RULE_GREY));
        }
    }
    let on = |middle: u16| y + 1 == middle || y == middle;
    if y >= BASE_Y - BAR_PX {
        if BAR_RULES.into_iter().any(on) {
            let across = row.part(LEFT, RIGHT);
            across.iter_mut().for_each(|g| g.0 = g.0.min(RULE_GREY));
        }
        for bar in &plots.steps[..plots.step_count] {
            if (BASE_Y - bar.height..BASE_Y).contains(&y) {
                row.bar(bar, y);
            }
        }
        if on(BASE_Y + 1) {
            row.part(LEFT, RIGHT).fill(Grey(0));
        }
        return;
    }
    for rule in plots.rules().filter(|rule| on(rule.y)) {
        let across = row.part(LEFT, RIGHT);
        if rule.freezing {
            (x.max(LEFT)..)
                .zip(across)
                .filter(|(x, _)| ((x - LEFT) / DASH_PX).is_multiple_of(2))
                .for_each(|(_, g)| *g = Grey(0));
        } else {
            across.iter_mut().for_each(|g| g.0 = g.0.min(RULE_GREY));
        }
    }
    for hours in plots.degrees[..plots.hours].windows(2) {
        let ends = [hours[0], hours[1]].map(|(x, degrees)| (x, f32::from(plots.y(degrees))));
        row.segment(ends, f32::from(y));
    }
    for dot in plots.dots.iter().flatten() {
        let centre = (f32::from(dot.x), f32::from(plots.y(dot.degrees)));
        row.dot(centre, dot.high, f32::from(y));
    }
}

/// The plots' own line of the screen, from column `x`.
struct Row<'a> {
    x: u16,
    line: &'a mut [Grey],
    /// What `part` gave out.
    parts: &'a mut Vec<Range<usize>>,
}

impl Row<'_> {
    /// The line's pixels in the columns `from..to`, to paint.
    fn part(&mut self, from: u16, to: u16) -> &mut [Grey] {
        let at = |x: u16| usize::from(x.saturating_sub(self.x)).min(self.line.len());
        let (from, to) = (at(from), at(to));
        let part = from..to.max(from);
        if !part.is_empty() {
            self.parts.push(part.clone());
        }
        &mut self.line[part]
    }

    fn bar(&mut self, bar: &StepPx, y: u16) {
        let top = BASE_Y - bar.height;
        if bar.over && BREAK.contains(&(y - top)) {
            return;
        }
        let level = LIGHTEST_LEVEL.saturating_sub(bar.shade) * 17;
        let (left, right) = (bar.x, bar.x + bar.width);
        let edge = y < top + OUTLINE_PX || y >= BASE_Y - OUTLINE_PX;
        let whole = self.part(left, right);
        whole.iter_mut().for_each(|g| g.0 = g.0.min(level));
        if bar.snow && !edge {
            self.part(left + OUTLINE_PX, right - OUTLINE_PX).fill(PAPER);
        }
    }

    /// The temperature line between two hours.
    fn segment(&mut self, [(x0, y0), (x1, y1)]: [(u16, f32); 2], y: f32) {
        // The clocks went back: the hour is drawn over itself.
        if x1 <= x0 {
            return;
        }
        // The panel's processor divides and takes roots in software, so most rows are turned away
        // by a reach no line is over: two hours are at least `HOUR_PX` apart.
        let reach = LINE_HALF + (y1 - y0).abs() * (LINE_HALF / HOUR_PX as f32);
        if y + 1.0 <= y0.min(y1) - reach || y >= y0.max(y1) + reach {
            return;
        }
        let slope = (y1 - y0) / f32::from(x1 - x0);
        // How far the line reaches up and down where it leans.
        let half = LINE_HALF * (1.0 + slope * slope).sqrt();
        let first = x0.max(self.x);
        for (x, grey) in (first..).zip(self.part(x0, x1)) {
            let middle = y0 + slope * (f32::from(x - x0) + 0.5);
            let covered = (middle + half).min(y + 1.0) - (middle - half).max(y);
            darken(grey, covered);
        }
    }

    fn dot(&mut self, (cx, cy): (f32, f32), filled: bool, y: f32) {
        let outer = if filled {
            DOT_RADIUS
        } else {
            DOT_RADIUS + RING_HALF
        };
        let dy = y + 0.5 - cy;
        if dy.abs() > outer + 1.0 {
            return;
        }
        let (from, to) = ((cx - outer - 1.0) as u16, (cx + outer + 1.0) as u16);
        let first = from.max(self.x);
        for (x, grey) in (first..).zip(self.part(from, to)) {
            let dx = f32::from(x) + 0.5 - cx;
            let distance = (dx * dx + dy * dy).sqrt();
            darken(grey, outer + 0.5 - distance);
            if !filled {
                let paper = (DOT_RADIUS - RING_HALF + 0.5 - distance).clamp(0.0, 1.0);
                let light = f32::from(grey.0);
                grey.0 = (light + (255.0 - light) * paper + 0.5) as u8;
            }
        }
    }
}

/// Covers `covered` of a pixel in ink.
fn darken(grey: &mut Grey, covered: f32) {
    grey.0 = (f32::from(grey.0) * (1.0 - covered.clamp(0.0, 1.0)) + 0.5) as u8;
}

#[cfg(test)]
mod tests {
    use protocol::weather::page::Step;
    use render::{E1003, Zones};

    use super::*;
    use crate::weather_page::tests::plots;

    /// Falls, then climbs, steeply and not, over two days.
    fn degrees() -> Vec<i16> {
        (0..48).map(|i: i16| (i - 24).abs() * 2 + i % 3).collect()
    }

    fn step(shade: u8, snow: bool) -> Step {
        Step {
            hours: 1,
            // 62 px.
            height: 98,
            shade,
            snow,
        }
    }

    #[test]
    fn a_part_of_a_line_is_painted_as_the_whole_is() {
        let plots = plots(&degrees(), &[step(7, true); 48]);
        let blank = || vec![PLACE[0]; usize::from(E1003.width)];
        let mut brush = Brush::new();
        let mut painted = 0;
        for y in 0..E1003.height {
            let mut whole = blank();
            brush.paint(&plots, y, 0, &mut whole);
            painted += usize::from(whole != blank());
            for from in [100, 204, 516] {
                let mut part = vec![PLACE[0]; 300];
                brush.paint(&plots, y, from, &mut part);
                assert!(
                    part == whole[usize::from(from)..][..300],
                    "row {y} from {from}"
                );
            }
        }
        assert!(painted > 300);
    }

    #[test]
    fn a_bar_has_its_level_and_a_snow_bar_is_an_outline() {
        let plots = plots(&[40, 40], &[step(7, false), step(6, true)]);
        // The levels of column `x` from a pixel over the bar down to the base line, as the panel
        // gets them.
        let column = |x: u16| -> Vec<u8> {
            (BASE_Y - 63..BASE_Y)
                .map(|y| {
                    let mut line = vec![PLACE[0]; usize::from(E1003.width)];
                    Brush::new().paint(&plots, y, 0, &mut line);
                    let mut levels = vec![0; line.len() / 4];
                    E1003.reduce(&line, 0, y, &Zones::default(), &mut levels);
                    E1003.unpack(E1003.width, &levels)[usize::from(x)]
                })
                .collect()
        };
        let mut rain = vec![4; 63];
        rain[0] = 15;
        assert_eq!(column(LEFT + 7), rain);
        let mut snow = vec![15; 63];
        snow[1..5].fill(5);
        snow[59..].fill(5);
        assert_eq!(column(LEFT + HOUR_PX + 7), snow);
    }
}
