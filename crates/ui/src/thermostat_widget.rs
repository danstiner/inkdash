//! The thermostat's card: its numbers for `ThermostatText`, its dial drawn as a picture, and
//! its taps. − and + change a set point by a degree: the card shows the change at once, and
//! asks the add-on for it as soon as no other request is out.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use protocol::{RequestKind, Setpoint, Temperature, TemperatureScale, Thermostat, ThermostatState};
use slint::{ComponentHandle, Image};
use zeno::{Fill, Mask, Point, Scratch, Verb};

use crate::{App, ThermostatPlacement, ThermostatText, icons};

/// A set point's number in `ThermostatText`.
fn number(which: Setpoint) -> i32 {
    match which {
        Setpoint::Heat => 1,
        Setpoint::Cool => 2,
    }
}

/// A set point's digits: whole degrees, or with its tenth.
fn digits(Temperature(tenths): Temperature) -> String {
    if tenths % 10 == 0 {
        return (tenths / 10).to_string();
    }
    let (sign, tenths) = (if tenths < 0 { "-" } else { "" }, tenths.unsigned_abs());
    format!("{sign}{}.{}", tenths / 10, tenths % 10)
}

/// How far round a dial from `low` to `high` a temperature is. Past an end of the scale it is
/// drawn at that end, with its own number.
fn turn((low, high): (Temperature, Temperature), tenths: i32) -> f32 {
    let (low, high) = (i32::from(low.0), i32::from(high.0));
    ((tenths - low) as f32 / (high - low) as f32).clamp(0.0, 1.0)
}

/// A tap on the card.
#[derive(Clone, Copy)]
enum Tap {
    /// − or +: a degree down or up.
    Step(i16),
    /// A set point's half of the card.
    Pick(Setpoint),
}

/// What the card's taps have made of it.
pub struct Shown {
    /// The tap since the last poll, and what the poll took of it for its `update`.
    tapped: Rc<Cell<Option<Tap>>>,
    asked: Option<Tap>,
    /// Of two set points, the one last tapped.
    chosen: Option<Setpoint>,
    /// The set point − and + change: the only one, or of two the chosen one.
    picked: Option<Setpoint>,
    /// The change the taps have come to, shown in the set point's place until the add-on has
    /// answered for it.
    wanted: Option<(Setpoint, Temperature)>,
    /// What the request that has not ended asked for.
    sent: Option<(Setpoint, Temperature)>,
    /// The dial's scale, as the card last kept had it.
    scale: (Temperature, Temperature),
    /// The set point picked and the change shown, as `apply` last gave them to the app.
    applied: (Option<Setpoint>, Option<(Setpoint, Temperature)>),
}

impl Shown {
    /// Listens to `app`'s card.
    pub fn new(app: &App) -> Self {
        let tapped = Rc::new(Cell::new(None));
        let text = app.global::<ThermostatText>();
        let heard = Rc::clone(&tapped);
        text.on_step(move |by| heard.set(Some(Tap::Step(by as i16))));
        let heard = Rc::clone(&tapped);
        text.on_pick(move |which| {
            let which = if which == 1 {
                Setpoint::Heat
            } else {
                Setpoint::Cool
            };
            heard.set(Some(Tap::Pick(which)));
        });
        Shown {
            tapped,
            asked: None,
            chosen: None,
            picked: None,
            wanted: None,
            sent: None,
            scale: (Temperature(0), Temperature(1)),
            applied: (None, None),
        }
    }

    /// Takes the tap since the last call for this poll's `update`, and says whether there was
    /// one. Every poll calls it, so a tap whose poll made no `update` is dropped by the next.
    pub fn asked(&mut self) -> bool {
        self.asked = self.tapped.take();
        self.asked.is_some()
    }

    /// The request of `kind` ended, `done` or not. A change that was done is the thermostat's
    /// by now, and one that failed is dropped with whatever was tapped after it: the card
    /// shows the thermostat's own again. Says whether a change was out.
    pub fn ended(&mut self, kind: RequestKind, done: bool) -> bool {
        let out = matches!(kind, RequestKind::SetThermostat { .. }) && self.sent.is_some();
        if out && (!done || self.wanted == self.sent) {
            self.wanted = None;
        }
        if out {
            self.sent = None;
        }
        out
    }

    /// Keeps `card` and serves the tap: a pick, or a degree down or up from what the card
    /// shows, to the next whole one. Then asks for the change with `request`, in `unit`,
    /// unless a change is out already: that one's end asks for what the taps have come to
    /// since. Returns whether the taps have made of the card what the app has not got: the
    /// thermostat's own changes are drawn with the next draw, within the minute.
    pub fn update(
        &mut self,
        card: Option<&Thermostat<'_>>,
        unit: TemperatureScale,
        request: &mut impl FnMut(RequestKind) -> bool,
    ) -> bool {
        let (heat, cool) = card.map_or((None, None), |c| (c.heat_setpoint, c.cool_setpoint));
        if let Some(card) = card {
            self.scale = (card.scale_low, card.scale_high);
        }
        let of = |which| match which {
            Setpoint::Heat => heat,
            Setpoint::Cool => cool,
        };
        let asked = self.asked.take();
        if let Some(Tap::Pick(which)) = asked {
            self.chosen = Some(which);
        }
        self.picked = match (heat, cool) {
            (Some(_), Some(_)) => self.chosen,
            (Some(_), None) => Some(Setpoint::Heat),
            (None, Some(_)) => Some(Setpoint::Cool),
            (None, None) => None,
        };
        // A set point the thermostat no longer has is not changed.
        self.wanted = self
            .wanted
            .filter(|w| self.sent.is_some() || of(w.0).is_some());
        if let (Some(Tap::Step(by)), Some(which)) = (asked, self.picked) {
            let shown = self.wanted.filter(|w| w.0 == which).map(|w| w.1);
            if let Some(Temperature(from)) = shown.or(of(which)) {
                let whole = match by > 0 {
                    true => from.div_euclid(10) + 1,
                    false => (from + 9).div_euclid(10) - 1,
                };
                self.wanted = Some((which, Temperature(whole * 10)));
            }
        }
        if let (None, Some((setpoint, temperature))) = (self.sent, self.wanted) {
            let change = RequestKind::SetThermostat {
                setpoint,
                temperature,
                unit,
            };
            if of(setpoint) == Some(temperature) {
                // Tapped back to where the thermostat is.
                self.wanted = None;
            } else if request(change) {
                self.sent = self.wanted;
            }
        }
        self.applied != (self.picked, self.wanted)
    }

    /// Gives `app` the set point picked and the change shown. `dashboard::show` gives it the
    /// card.
    pub fn apply(&mut self, app: &App) {
        self.applied = (self.picked, self.wanted);
        let text = app.global::<ThermostatText>();
        text.set_picked(self.picked.map_or(0, number));
        text.set_wanted(self.wanted.map_or(0, |w| number(w.0)));
        if let Some((_, to)) = self.wanted {
            text.set_wanted_digits(digits(to).into());
            text.set_wanted_turn(turn(self.scale, to.0.into()));
        }
    }
}

/// Gives the card what `card` holds. Slint draws again only what a changed value is in.
pub(crate) fn show(app: &App, card: &Thermostat<'_>) {
    let turn = |tenths: i32| turn((card.scale_low, card.scale_high), tenths);
    let text = app.global::<ThermostatText>();
    // The ink ends at the whole degree the number says, so it moves only when the number does.
    let room = card
        .temperature
        .map(|t| (i32::from(t.0) + 5).div_euclid(10));
    text.set_room(room.map(|r| r.to_string()).unwrap_or_default().into());
    text.set_room_turn(room.map_or(0.0, |r| turn(10 * r)));
    let digits = |point: Option<Temperature>| point.map(digits).unwrap_or_default();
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
