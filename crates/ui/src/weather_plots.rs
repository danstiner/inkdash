//! The weather page's painter: the lines, dots and bars of its two plots, which Slint cannot draw a
//! line at a time. No trigonometry, whose last bit differs between platforms.

use std::any::Any;
use std::cell::RefCell;
use std::ops::Range;

use render::{Grey, Painter};
use slint::{ComponentHandle, Model, ModelNotify, ModelTracker};

use crate::weather_page::{BAR_PX, BAR_RULES, BASE_Y, HOUR_PX, LEFT, Plots, RIGHT, StepPx};
use crate::{App, Size, Updating, View, WeatherPagePlacement, WeatherPageText};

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

/// The plots as the app holds them: a model without rows, so that telling Slint of a change
/// redraws the box that reads it.
#[derive(Default)]
pub(crate) struct Held {
    pub plots: RefCell<Option<Plots>>,
    pub notify: ModelNotify,
}

impl Model for Held {
    type Data = i32;

    fn row_count(&self) -> usize {
        0
    }

    fn row_data(&self, _: usize) -> Option<i32> {
        None
    }

    fn model_tracker(&self) -> &dyn ModelTracker {
        &self.notify
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// Paints the plots `app` holds while it shows the weather page. Whoever makes a surface that can
/// show the page sets it once.
pub fn painter(app: &App) -> Painter {
    let placement = app.global::<WeatherPagePlacement>();
    let top = placement.get_plots_y() as u16;
    let rows = top..top + placement.get_plots_height() as u16;
    let app = app.as_weak();
    Box::new(move |y, x, line| {
        if !rows.contains(&y) {
            return;
        }
        let Some(app) = app.upgrade() else { return };
        // The update pop-up is over the plots, and only its box is drawn from then on.
        if app.get_view() != View::WeatherPage || app.global::<Updating>().get_shown() {
            return;
        }
        let held = app.global::<WeatherPageText>().get_plots();
        let Some(held) = held.as_any().downcast_ref::<Held>() else {
            return;
        };
        if let Some(plots) = &*held.plots.borrow() {
            let covered = covered(&app, y);
            let at = |column: u16| usize::from(column.saturating_sub(x)).min(line.len());
            let (from, to) = (at(covered.start), at(covered.end));
            let (left, rest) = line.split_at_mut(from);
            if !left.is_empty() {
                paint_line(plots, y, x, left);
            }
            paint_line(plots, y, x + to as u16, &mut rest[to - from..]);
        }
    })
}

/// The columns of row `y` that the alerts' pop-up and its shadow are over: none while it is closed.
fn covered(app: &App, y: u16) -> Range<u16> {
    let lines = app.global::<WeatherPageText>().get_popup_lines();
    if lines == 0 {
        return 0..0;
    }
    let (placement, size) = (app.global::<WeatherPagePlacement>(), app.global::<Size>());
    let shadow = size.get_shadow() as u16;
    let left = placement.get_popup_x() as u16;
    let right = left + size.get_notice() as u16;
    let top = placement.invoke_popup_y(lines) as u16;
    let bottom = top + placement.invoke_popup_height(lines) as u16;
    if y < top || y >= bottom + shadow {
        return 0..0;
    }
    // The shadow is as large as the box, down and to the right of it.
    let from = if y < bottom { left } else { left + shadow };
    let to = if y < top + shadow {
        right
    } else {
        right + shadow
    };
    from..to
}

/// Paints the plots into row `y`, whose first pixel is column `x`. It only darkens, but for the
/// insides of the hollow dots and the bars of snow, which are paper.
fn paint_line(plots: &Plots, y: u16, x: u16, line: &mut [Grey]) {
    let mut row = Row { x, line };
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

/// A line of the screen from column `x`.
struct Row<'a> {
    x: u16,
    line: &'a mut [Grey],
}

impl Row<'_> {
    /// The line's pixels in the columns `from..to`.
    fn part(&mut self, from: u16, to: u16) -> &mut [Grey] {
        let at = |x: u16| usize::from(x.saturating_sub(self.x)).min(self.line.len());
        let (from, to) = (at(from), at(to));
        &mut self.line[from..to.max(from)]
    }

    fn bar(&mut self, bar: &StepPx, y: u16) {
        let level = bar.level * 17;
        let (left, right) = (bar.x, bar.x + bar.width);
        let edge = y < BASE_Y - bar.height + OUTLINE_PX || y >= BASE_Y - OUTLINE_PX;
        let whole = self.part(left, right);
        whole.iter_mut().for_each(|g| g.0 = g.0.min(level));
        if bar.snow && !edge {
            self.part(left + OUTLINE_PX, right - OUTLINE_PX)
                .fill(Grey(255));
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

    fn step(level: u8, snow: bool) -> Step {
        Step {
            hours: 1,
            // 62 px.
            height: 132,
            level,
            snow,
        }
    }

    #[test]
    fn a_part_of_a_line_is_painted_as_the_whole_is() {
        let plots = plots(&degrees(), &[step(4, true); 48]);
        let blank = || vec![Grey(255); usize::from(E1003.width)];
        let mut painted = 0;
        for y in 0..E1003.height {
            let mut whole = blank();
            paint_line(&plots, y, 0, &mut whole);
            painted += usize::from(whole != blank());
            for from in [100, 204, 516] {
                let mut part = vec![Grey(255); 300];
                paint_line(&plots, y, from, &mut part);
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
        let plots = plots(&[40, 40], &[step(4, false), step(5, true)]);
        // The levels of column `x` from a pixel over the bar down to the base line, as the panel
        // gets them.
        let column = |x: u16| -> Vec<u8> {
            (BASE_Y - 63..BASE_Y)
                .map(|y| {
                    let mut line = vec![Grey(255); usize::from(E1003.width)];
                    paint_line(&plots, y, 0, &mut line);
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
