//! The touch latency experiment: six buttons, dark while held, each driven a different
//! way, so the approaches can be compared by feel on the panel.
//!
//! [`Bench`] decides what the display controller does next; the device and the desktop
//! model each provide a [`Controller`].

use std::collections::VecDeque;
use std::time::Duration;

use crate::{Pipeline, Rect, Update, Waveform};

pub struct Variant {
    pub title: &'static str,
    pub detail: &'static str,
    /// Both looks are drawn once; the next one waits in the controller's image memory.
    pub prepared: bool,
    /// Pressed, it shows the sixteen greys, drawn with the 16-grey waveform (GC16).
    /// Otherwise it turns black, drawn with the black-and-white one (DU).
    pub greys: bool,
    /// Uses the waveform table for a much warmer panel: shorter, but under-drives the ink.
    pub hot: bool,
    /// Redrawn properly once the screen has been left alone.
    pub tidy: bool,
}

pub const VARIANTS: [Variant; 6] = [
    Variant {
        title: "A  Plain",
        detail: "Drawn when you touch, then sent to the controller.",
        prepared: false,
        greys: false,
        hot: false,
        tidy: false,
    },
    Variant {
        title: "B  Ready",
        detail: "Waiting in the controller: a touch only starts the ink.",
        prepared: true,
        greys: false,
        hot: false,
        tidy: false,
    },
    Variant {
        title: "C  Fast ink",
        detail: "As B, with a shorter waveform. Redrawn properly 5 s after your last touch.",
        prepared: true,
        greys: false,
        hot: true,
        tidy: true,
    },
    Variant {
        title: "D  Fast, never tidied",
        detail: "As C, never redrawn: shows what the short waveform leaves behind.",
        prepared: true,
        greys: false,
        hot: true,
        tidy: false,
    },
    Variant {
        title: "E  Grey waveform",
        detail: "As B, but pressed shows all 16 greys, drawn with the grey waveform.",
        prepared: true,
        greys: true,
        hot: false,
        tidy: false,
    },
    Variant {
        title: "F  Fast grey",
        detail: "As E, with the shorter table, never redrawn: what it does to greys.",
        prepared: true,
        greys: true,
        hot: true,
        tidy: false,
    },
];

pub const NOTE: &str = "Each button changes while you hold it. Under it: its last press, timed \
from when the touch was reported. C, D and F use waveforms meant for a much warmer panel: \
shorter, but they under-drive the ink. C is redrawn properly, with one flash, 5 s after your \
last touch.";

/// The timing lines are redrawn once no one has touched the screen for this long.
pub const LINES_AFTER: Duration = Duration::from_secs(3);
/// Fast-ink buttons are redrawn properly once no one has touched the screen for this long.
pub const TIDY_AFTER: Duration = Duration::from_secs(5);

/// A button's box in layout px: x, y, width, height.
pub fn layout(i: usize) -> (f32, f32, f32, f32) {
    let (col, row) = ((i % 3) as f32, (i / 3) as f32);
    (40.0 + col * 250.0, 130.0 + row * 235.0, 220.0, 150.0)
}

/// The line of timings under a button, in layout px.
pub fn stats_layout(i: usize) -> (f32, f32, f32, f32) {
    let (x, y, w, h) = layout(i);
    (x, y + h + 8.0, w, 44.0)
}

/// A button's box in panel pixels.
pub fn button_rect(i: usize) -> Rect {
    let (x, y, w, h) = layout(i);
    Rect::from_layout(x, y, w, h)
}

/// Which button, if any, a touch at panel pixel (x, y) lands on. The touch controller
/// reports panel pixels as the screen is seen: no mirroring.
pub fn hit(x: usize, y: usize) -> Option<usize> {
    (0..VARIANTS.len()).find(|&i| button_rect(i).contains_point(x, y))
}

/// What the experiment needs from the display controller.
pub trait Controller {
    type Error;
    /// Time since a fixed start.
    fn now(&self) -> Duration;
    /// Whether a waveform is still running. This controller takes no command until it
    /// ends.
    fn busy(&mut self) -> bool;
    /// Put pixels into the controller's image memory, not yet on the panel.
    fn load(&mut self, rect: Rect, pixels: &[u8]) -> Result<(), Self::Error>;
    /// Start driving `rect` of the panel to what the image memory holds, with the 16-grey
    /// waveform or the black-and-white one; return at once.
    fn show(&mut self, rect: Rect, grey: bool) -> Result<(), Self::Error>;
    /// Use the waveform table for fast ink, or the one for the panel's temperature.
    fn fast_table(&mut self, on: bool) -> Result<(), Self::Error>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Look {
    Light,
    Dark,
}

/// One press of a button. Times from [`Controller::now`].
#[derive(Clone, Debug, Default)]
struct Press {
    id: u32,
    touch: Duration,
    lift: Option<Duration>,
    /// When the ink started moving, and when the waveform ended.
    dark: Option<Duration>,
    dark_done: Option<Duration>,
    light: Option<Duration>,
    light_done: Option<Duration>,
    /// Pressed again before the last press had gone light.
    still_dark: bool,
    /// Time spent switching waveform tables on the way.
    switching: Duration,
}

enum Running {
    Press { button: usize, id: u32, look: Look },
    Tidy { button: usize, since: Duration },
    Other,
}

/// The experiment's state and what the controller should do next.
pub struct Bench {
    pub pipe: Pipeline,
    rects: Vec<Rect>,
    /// Prepared buttons' light and dark looks.
    looks: Vec<Option<[Vec<u8>; 2]>>,
    /// What the controller's image memory holds at each button.
    memory: Vec<Look>,
    /// What each button shows on the panel, or is being driven to.
    panel: Vec<Look>,
    presses: Vec<Option<Press>>,
    next_id: u32,
    held: Option<usize>,
    fast: bool,
    running: Option<Running>,
    untidy: Vec<bool>,
    lines: Vec<Option<String>>,
    queue: VecDeque<Update>,
    last_input: Duration,
    /// Timing lines say they come from simulated touches.
    pub simulated: bool,
}

impl Bench {
    /// Draw every prepared button's looks. The panel and the image memory must already
    /// show `pipe`'s current state, with every button light.
    pub fn new(mut pipe: Pipeline) -> Self {
        let n = VARIANTS.len();
        let rects: Vec<Rect> = (0..n).map(|i| button_rect(i).aligned()).collect();
        let looks = (0..n)
            .map(|i| {
                VARIANTS[i]
                    .prepared
                    .then(|| [draw(&mut pipe, i, false, rects[i]), draw(&mut pipe, i, true, rects[i])])
            })
            .collect();
        Bench {
            pipe,
            rects,
            looks,
            memory: vec![Look::Light; n],
            panel: vec![Look::Light; n],
            presses: vec![None; n],
            next_id: 0,
            held: None,
            fast: false,
            running: None,
            untidy: vec![false; n],
            lines: vec![None; n],
            queue: VecDeque::new(),
            last_input: Duration::ZERO,
            simulated: false,
        }
    }

    /// A finger came down at panel pixel (x, y).
    pub fn touch(&mut self, x: usize, y: usize, now: Duration) {
        self.last_input = now;
        let Some(i) = hit(x, y) else { return };
        self.next_id += 1;
        let mut p = Press { id: self.next_id, touch: now, ..Default::default() };
        if self.panel[i] == Look::Dark {
            p.still_dark = true;
            p.dark = Some(now);
            p.dark_done = Some(now);
        }
        self.presses[i] = Some(p);
        self.held = Some(i);
    }

    /// The finger lifted.
    pub fn lift(&mut self, now: Duration) {
        self.last_input = now;
        if let Some(i) = self.held.take() {
            if let Some(p) = &mut self.presses[i] {
                p.lift = Some(now);
            }
        }
    }

    /// Whether nothing is pending: no press under way, no line or tidy-up waiting.
    pub fn settled(&self) -> bool {
        self.held.is_none()
            && self.presses.iter().all(Option::is_none)
            && self.lines.iter().all(Option::is_none)
            && self.queue.is_empty()
            && !self.untidy.iter().any(|&u| u)
            && self.running.is_none()
            && !self.fast
            && (0..VARIANTS.len()).all(|i| self.looks[i].is_none() || self.memory[i] == Look::Dark)
    }

    /// A button's dark look, as the panel should show it while held.
    pub fn dark_look(&mut self, i: usize) -> Vec<u8> {
        self.pixels(i, Look::Dark)
    }

    pub fn rect(&self, i: usize) -> Rect {
        self.rects[i]
    }

    fn want(&self, i: usize) -> Look {
        match &self.presses[i] {
            // The press is shown even if the finger lifted before the ink could start.
            Some(p) if p.dark.is_none() || p.lift.is_none() => Look::Dark,
            _ => Look::Light,
        }
    }

    fn due(&self, i: usize) -> Duration {
        let Some(p) = &self.presses[i] else { return Duration::ZERO };
        match self.want(i) {
            Look::Dark => p.touch,
            Look::Light => p.lift.unwrap_or(p.touch),
        }
    }

    fn pixels(&mut self, i: usize, look: Look) -> Vec<u8> {
        match &self.looks[i] {
            Some(l) => l[(look == Look::Dark) as usize].clone(),
            None => draw(&mut self.pipe, i, look == Look::Dark, self.rects[i]),
        }
    }

    /// Do the next thing the controller should do, if it is free. Returns whether it did
    /// anything; the caller reads the touch controller between calls either way.
    pub fn step<C: Controller>(&mut self, c: &mut C) -> Result<bool, C::Error> {
        if c.busy() {
            return Ok(false);
        }
        let now = c.now();
        if let Some(r) = self.running.take() {
            self.finished(r, now);
        }
        let n = VARIANTS.len();

        // 1. A button whose look should change: presses before releases, since the first
        // sign of a new touch matters most; then the one waiting longest.
        let order = |i: usize| (self.want(i) == Look::Light, self.due(i));
        if let Some(i) = (0..n).filter(|&i| self.panel[i] != self.want(i)).min_by_key(|&i| order(i)) {
            let look = self.want(i);
            let v = &VARIANTS[i];
            if self.fast != v.hot {
                c.fast_table(v.hot)?;
                self.fast = v.hot;
                if let Some(p) = &mut self.presses[i] {
                    p.switching += c.now() - now;
                }
                return Ok(true);
            }
            if self.memory[i] != look {
                let px = self.pixels(i, look);
                c.load(self.rects[i], &px)?;
                self.memory[i] = look;
                return Ok(true);
            }
            c.show(self.rects[i], v.greys)?;
            let at = c.now();
            self.panel[i] = look;
            self.untidy[i] |= v.tidy;
            if let Some(p) = &mut self.presses[i] {
                match look {
                    Look::Dark => p.dark = Some(at),
                    Look::Light => p.light = Some(at),
                }
                self.running = Some(Running::Press { button: i, id: p.id, look });
            }
            return Ok(true);
        }

        // 2. Prepared buttons: the other look into image memory, the held button first.
        for i in self.held.into_iter().chain(0..n) {
            if self.looks[i].is_some() && self.memory[i] == self.panel[i] {
                let other = if self.panel[i] == Look::Dark { Look::Light } else { Look::Dark };
                let px = self.pixels(i, other);
                c.load(self.rects[i], &px)?;
                self.memory[i] = other;
                return Ok(true);
            }
        }

        // 3. Once the screen has been left alone: timing lines, then tidying up.
        if self.held.is_some() || self.presses.iter().any(Option::is_some) || now < self.last_input + LINES_AFTER {
            return Ok(false);
        }
        if self.fast {
            c.fast_table(false)?;
            self.fast = false;
            return Ok(true);
        }
        if let Some(u) = self.queue.pop_front() {
            c.load(u.rect, &u.pixels)?;
            // Several lines at once can come as one area spanning both rows of buttons; it
            // puts their light looks into image memory, so the dark ones are loaded again.
            for i in 0..n {
                if self.rects[i].intersects(&u.rect) {
                    self.memory[i] = Look::Light;
                }
            }
            c.show(u.rect, u.waveform == Waveform::Grey)?;
            self.running = Some(Running::Other);
            return Ok(true);
        }
        // One line at a time: together, their changed area would span the buttons.
        if let Some(i) = (0..n).find(|&i| self.lines[i].is_some()) {
            let mut s = self.pipe.state.clone();
            s.buttons[i].1 = self.lines[i].take().unwrap();
            let updates = self.pipe.advance(s);
            self.queue.extend(updates);
            return Ok(true);
        }
        if now >= self.last_input + TIDY_AFTER {
            if let Some(i) = (0..n).find(|&i| self.untidy[i]) {
                // The image memory may hold the dark look: put the light one back first.
                let px = self.pixels(i, Look::Light);
                c.load(self.rects[i], &px)?;
                self.memory[i] = Look::Light;
                c.show(self.rects[i], true)?;
                self.untidy[i] = false;
                self.running = Some(Running::Tidy { button: i, since: c.now() });
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn finished(&mut self, r: Running, now: Duration) {
        match r {
            Running::Press { button: i, id, look } => {
                let Some(p) = &mut self.presses[i] else { return };
                if p.id != id {
                    return;
                }
                match look {
                    Look::Dark => p.dark_done = Some(now),
                    Look::Light => p.light_done = Some(now),
                }
                if p.light_done.is_some() {
                    let line = line(p);
                    let line = if self.simulated { format!("Simulated: {line}") } else { line };
                    println!("button {}: {line}", VARIANTS[i].title);
                    self.lines[i] = Some(line);
                    self.presses[i] = None;
                }
            }
            Running::Tidy { button: i, since } => {
                println!("tidy-up: {} redrawn with GC16 in {:.0} ms", VARIANTS[i].title, ms(now - since));
            }
            Running::Other => {}
        }
    }
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1e3
}

fn line(p: &Press) -> String {
    let at = |t: Option<Duration>, from: Duration| ms(t.unwrap_or(from).saturating_sub(from));
    let lift = p.lift.unwrap_or(p.touch);
    let dark = if p.still_dark {
        "Still dark from the last press.".to_string()
    } else {
        format!("Dark {:.0} ms after the touch (done {:.0}).", at(p.dark, p.touch), at(p.dark_done, p.touch))
    };
    let mut s = format!(
        "{dark} Light {:.0} ms after the lift (done {:.0}).",
        at(p.light, lift),
        at(p.light_done, lift)
    );
    if !p.switching.is_zero() {
        s += &format!(" Includes {:.0} ms switching tables.", ms(p.switching));
    }
    s
}

/// Button `i`'s area as it looks light or dark, everything else as it is now.
fn draw(pipe: &mut Pipeline, i: usize, dark: bool, rect: Rect) -> Vec<u8> {
    let mut s = pipe.state.clone();
    s.buttons[i].0 = dark;
    pipe.render_as_if(&s, rect)
}
