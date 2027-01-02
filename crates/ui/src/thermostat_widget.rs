//! The thermostat's card: its numbers for `ThermostatText`, and its dial drawn as a picture.

use std::cell::RefCell;

use protocol::{Temperature, Thermostat, ThermostatState};
use slint::{ComponentHandle, Image};
use zeno::{Fill, Mask, Point, Scratch, Verb};

use crate::{App, ThermostatPlacement, ThermostatText, icons};

/// Gives the card what `card` holds. Slint draws again only what a changed value is in.
pub(crate) fn show(app: &App, card: &Thermostat<'_>) {
    let (low, high) = (i32::from(card.scale_low.0), i32::from(card.scale_high.0));
    // Past an end of the scale a temperature is drawn at that end, with its own number.
    let turn = |tenths: i32| ((tenths - low) as f32 / (high - low) as f32).clamp(0.0, 1.0);
    let text = app.global::<ThermostatText>();
    // The ink ends at the whole degree the number says, so it moves only when the number does.
    let room = card
        .temperature
        .map(|t| (i32::from(t.0) + 5).div_euclid(10));
    text.set_room(room.map(|r| r.to_string()).unwrap_or_default().into());
    text.set_room_turn(room.map_or(0.0, |r| turn(10 * r)));
    let digits = |point: Option<Temperature>| match point {
        None => String::new(),
        Some(Temperature(tenths)) if tenths % 10 == 0 => (tenths / 10).to_string(),
        Some(Temperature(tenths)) => {
            let (sign, tenths) = (if tenths < 0 { "-" } else { "" }, tenths.unsigned_abs());
            format!("{sign}{}.{}", tenths / 10, tenths % 10)
        }
    };
    let at = |point: Option<Temperature>| point.map_or(0.0, |t| turn(t.0.into()));
    text.set_heat(digits(card.heat_setpoint).into());
    text.set_heat_turn(at(card.heat_setpoint));
    text.set_cool(digits(card.cool_setpoint).into());
    text.set_cool_turn(at(card.cool_setpoint));
    let state = match card.state {
        ThermostatState::Heating => "flame",
        ThermostatState::Cooling => "snowflake",
        ThermostatState::Idle => "",
    };
    text.set_state(state.into());
}

/// Answers the app's `ThermostatText.dial`.
pub(crate) fn install(app: &App) {
    let place = app.global::<ThermostatPlacement>();
    let dial = Dial {
        radius: place.get_radius(),
        band: place.get_band(),
        line: place.get_line(),
        bar_out: place.get_bar_out(),
        bar_width: place.get_bar_width(),
        gap: place.get_gap(),
        reach: place.get_reach(),
        foot: place.get_foot(),
    };
    let scratch = RefCell::new(Scratch::new());
    app.global::<ThermostatText>()
        .on_dial(move |room, heat, cool| dial.image(room, [heat, cool], &mut scratch.borrow_mut()));
}

/// The dial's sizes in px, as `ThermostatPlacement` has them.
struct Dial {
    radius: f32,
    band: f32,
    line: f32,
    bar_out: f32,
    bar_width: f32,
    gap: f32,
    reach: f32,
    foot: f32,
}

/// The outline of what the dial inks, its parts all wound the same way.
#[derive(Default)]
struct Outline {
    points: Vec<Point>,
    verbs: Vec<Verb>,
}

impl Outline {
    fn close(&mut self, corners: impl Iterator<Item = Point>) {
        let before = self.points.len();
        self.points.extend(corners);
        self.verbs.push(Verb::MoveTo);
        let lines = self.points.len() - before - 1;
        self.verbs.extend(std::iter::repeat_n(Verb::LineTo, lines));
        self.verbs.push(Verb::Close);
    }
}

impl Dial {
    /// The arc inked from its left foot to `room` of its half turn and a line from there on,
    /// with a bar across it at each of `bars` that is not negative. A bar in the ink has paper
    /// either side of it.
    fn image(&self, room: f32, bars: [f32; 2], scratch: &mut Scratch) -> Image {
        let centre = self.radius + self.reach;
        let (wide, tall) = (2.0 * centre, centre + self.foot);
        let at = |turn: f32, r: f32| {
            let (x, y) = unit(turn);
            Point::new(centre + x * r, centre + y * r)
        };
        let mut outline = Outline::default();
        let mut ring = |from: f32, to: f32, inner: f32| {
            if from >= to {
                return;
            }
            // A corner every three degrees is within a twentieth of a px of the arc.
            let steps = ((to - from) * 60.0).ceil() as usize;
            let turn = |step: usize| from + (to - from) * step as f32 / steps as f32;
            let outer = (0..=steps).map(|step| at(turn(step), self.radius));
            let back = (0..=steps).rev().map(|step| at(turn(step), inner));
            outline.close(outer.chain(back));
        };
        let gap = self.gap / (std::f32::consts::PI * self.radius);
        let mut inked = 0.0;
        let mut crossing = bars.map(|bar| (0.0..room).contains(&bar).then_some(bar));
        crossing.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        for bar in crossing.into_iter().flatten() {
            ring(inked, bar - gap, self.radius - self.band);
            inked = bar + gap;
        }
        ring(inked, room, self.radius - self.band);
        ring(room, 1.0, self.radius - self.line);
        for bar in bars.into_iter().filter(|bar| *bar >= 0.0) {
            let (x, y) = unit(bar);
            let half = self.bar_width / 2.0;
            // Across the bar, towards the right foot.
            let side = |p: Point, way: f32| Point::new(p.x - way * y * half, p.y + way * x * half);
            let (inner, outer) = (
                at(bar, self.radius - self.band),
                at(bar, self.radius + self.bar_out),
            );
            let corners = [
                side(outer, -1.0),
                side(outer, 1.0),
                side(inner, 1.0),
                side(inner, -1.0),
            ];
            outline.close(corners.into_iter());
        }
        let (wide, tall) = (wide as u32, tall as u32);
        let mut coverage = vec![0u8; (wide * tall) as usize];
        Mask::with_scratch((&outline.points[..], &outline.verbs[..]), scratch)
            .style(Fill::NonZero)
            .size(wide, tall)
            .render_into(&mut coverage, None);
        icons::ink(&coverage, wide, tall)
    }
}

/// The way from the dial's centre to its arc at `turn` of its half turn, from 0 at the left
/// foot over the top to 1 at the right. Not with the platform's sine and cosine, whose last
/// bit differs between platforms: a golden is the same on all of them.
fn unit(turn: f32) -> (f32, f32) {
    let right = turn > 0.5;
    let a = std::f32::consts::PI * if right { 1.0 - turn } else { turn };
    let aa = a * a;
    let sin = a * (1.0 - aa / 6.0 * (1.0 - aa / 20.0 * (1.0 - aa / 42.0 * (1.0 - aa / 72.0))));
    let cos = 1.0 - aa / 2.0 * (1.0 - aa / 12.0 * (1.0 - aa / 30.0 * (1.0 - aa / 56.0)));
    (if right { cos } else { -cos }, -sin)
}
