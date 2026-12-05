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
    /// The press, and the release, use the waveform table for a much warmer panel:
    /// shorter, but it under-drives the ink.
    pub hot_press: bool,
    pub hot_release: bool,
    /// How many times each change is driven. GC16 drives every pixel, changed or not, so
    /// a second pass starts them all from the same level.
    pub passes: u8,
    /// Blanked to white first, with the black-and-white waveform, so the grey one starts
    /// every pixel from white.
    pub clear_first: bool,
}

impl Variant {
    fn hot(&self, look: Look) -> bool {
        match look {
            Look::Dark => self.hot_press,
            _ => self.hot_release,
        }
    }
}

pub const VARIANTS: [Variant; 6] = [
    Variant {
        title: "A  Plain",
        detail: "Drawn when you touch, then sent to the controller.",
        prepared: false,
        greys: false,
        hot_press: false,
        hot_release: false,
        passes: 1,
        clear_first: false,
    },
    Variant {
        title: "B  Ready",
        detail: "Waiting in the controller: a touch only starts the ink.",
        prepared: true,
        greys: false,
        hot_press: false,
        hot_release: false,
        passes: 1,
        clear_first: false,
    },
    Variant {
        title: "C  Fast press",
        detail: "As B, the press with a shorter waveform, the release driven fully.",
        prepared: true,
        greys: false,
        hot_press: true,
        hot_release: false,
        passes: 1,
        clear_first: false,
    },
    Variant {
        title: "D  Grey, twice",
        detail: "As E, then the grey waveform again over the same image: two flashes.",
        prepared: true,
        greys: true,
        hot_press: false,
        hot_release: false,
        passes: 2,
        clear_first: false,
    },
    Variant {
        title: "E  Grey waveform",
        detail: "As B, but pressed shows all 16 greys, drawn with the grey waveform.",
        prepared: true,
        greys: true,
        hot_press: false,
        hot_release: false,
        passes: 1,
        clear_first: false,
    },
    Variant {
        title: "F  Blank, then grey",
        detail: "As E, but first blanked to white with the black-and-white waveform.",
        prepared: true,
        greys: true,
        hot_press: false,
        hot_release: false,
        passes: 1,
        clear_first: true,
    },
];

pub const NOTE: &str = "Each button changes while you hold it. Under it: its last press, timed \
from when the touch was reported. C presses with a waveform meant for a much warmer panel, \
shorter but under-driven, and releases with the full one. D and F try to clear the ghost of \
the text that E leaves under its greys.";

/// The timing lines are redrawn once no one has touched the screen for this long.
pub const LINES_AFTER: Duration = Duration::from_secs(3);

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
    /// The button's border only, on the way to another look.
    Blank,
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
    /// A step towards `look`; the last one finishes the change.
    Press { button: usize, id: u32, look: Look, last: bool },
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
    /// What each button shows on the panel, or is being driven to, and how many times
    /// that look has been driven.
    panel: Vec<Look>,
    driven: Vec<u8>,
    presses: Vec<Option<Press>>,
    next_id: u32,
    held: Option<usize>,
    fast: bool,
    /// The table to keep loaded between presses: the last pressed button's press table.
    idle_hot: bool,
    running: Option<Running>,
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
            driven: vec![u8::MAX; n],
            presses: vec![None; n],
            next_id: 0,
            held: None,
            fast: false,
            idle_hot: false,
            running: None,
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
        self.idle_hot = VARIANTS[i].hot_press;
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

    /// Whether nothing is pending: no press under way, no line waiting.
    pub fn settled(&self) -> bool {
        self.held.is_none()
            && self.presses.iter().all(Option::is_none)
            && self.lines.iter().all(Option::is_none)
            && self.queue.is_empty()
            && self.running.is_none()
            && self.fast == self.idle_hot
            && (0..VARIANTS.len()).all(|i| self.looks[i].is_none() || self.memory[i] == self.ready_look(i))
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
            // The press is shown in full even if the finger lifted before it was.
            Some(p) if p.dark_done.is_none() || p.lift.is_none() => Look::Dark,
            _ => Look::Light,
        }
    }

    fn due(&self, i: usize) -> Duration {
        let Some(p) = &self.presses[i] else { return Duration::ZERO };
        match self.want(i) {
            Look::Dark => p.touch,
            _ => p.lift.unwrap_or(p.touch),
        }
    }

    /// The look button `i` should be driven to next, if any.
    fn next_show(&self, i: usize) -> Option<Look> {
        let v = &VARIANTS[i];
        let want = self.want(i);
        if self.panel[i] == want {
            return (self.driven[i] < v.passes).then_some(want);
        }
        if v.clear_first && self.panel[i] != Look::Blank {
            return Some(Look::Blank);
        }
        Some(want)
    }

    /// What a prepared button should have waiting in image memory.
    fn ready_look(&self, i: usize) -> Look {
        match self.panel[i] {
            Look::Blank => self.want(i),
            _ if VARIANTS[i].clear_first => Look::Blank,
            Look::Light => Look::Dark,
            Look::Dark => Look::Light,
        }
    }

    fn pixels(&mut self, i: usize, look: Look) -> Vec<u8> {
        if look == Look::Blank {
            // The light look with everything inside the border made white.
            let (r, b) = (self.rects[i], button_rect(i));
            let mut px = self.pixels(i, Look::Light);
            const INSET: usize = 9;
            for y in b.y + INSET..b.bottom() - INSET {
                let row = (y - r.y) * r.w;
                px[row + b.x + INSET - r.x..row + b.right() - INSET - r.x].fill(15);
            }
            return px;
        }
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
        if let Some(i) = (0..n).filter(|&i| self.next_show(i).is_some()).min_by_key(|&i| order(i)) {
            let look = self.next_show(i).unwrap();
            let want = self.want(i);
            let v = &VARIANTS[i];
            if self.fast != v.hot(want) {
                c.fast_table(v.hot(want))?;
                self.fast = v.hot(want);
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
            c.show(self.rects[i], v.greys && look != Look::Blank)?;
            let at = c.now();
            if self.panel[i] == look {
                self.driven[i] = self.driven[i].saturating_add(1);
            } else {
                self.panel[i] = look;
                self.driven[i] = 1;
            }
            let last = look == want && self.driven[i] >= v.passes;
            if let Some(p) = &mut self.presses[i] {
                match want {
                    Look::Dark => p.dark.get_or_insert(at),
                    _ => p.light.get_or_insert(at),
                };
                self.running = Some(Running::Press { button: i, id: p.id, look: want, last });
            }
            return Ok(true);
        }

        // 2. Ready the held button's release: its table, then (below) its light look.
        if let Some(i) = self.held {
            if self.panel[i] == Look::Dark && self.fast != VARIANTS[i].hot(Look::Light) {
                c.fast_table(VARIANTS[i].hot(Look::Light))?;
                self.fast = VARIANTS[i].hot(Look::Light);
                return Ok(true);
            }
        }
        // Prepared buttons: the other look into image memory, the held button first.
        for i in self.held.into_iter().chain(0..n) {
            let ready = self.ready_look(i);
            if self.looks[i].is_some() && self.memory[i] != ready {
                let px = self.pixels(i, ready);
                c.load(self.rects[i], &px)?;
                self.memory[i] = ready;
                return Ok(true);
            }
        }

        // 3. Between presses: the timing lines once the screen has been left alone, with
        // the table for the real temperature; otherwise the press table of the last button
        // pressed, so pressing it again starts at once.
        if self.held.is_some() || self.presses.iter().any(Option::is_some) {
            return Ok(false);
        }
        let lines_due = now >= self.last_input + LINES_AFTER
            && (!self.queue.is_empty() || self.lines.iter().any(Option::is_some));
        let table = !lines_due && self.idle_hot;
        if self.fast != table {
            c.fast_table(table)?;
            self.fast = table;
            return Ok(true);
        }
        if !lines_due {
            return Ok(false);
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
        Ok(false)
    }

    fn finished(&mut self, r: Running, now: Duration) {
        match r {
            Running::Press { button: i, id, look, last } => {
                let Some(p) = &mut self.presses[i] else { return };
                if p.id != id || !last {
                    return;
                }
                match look {
                    Look::Dark => p.dark_done = Some(now),
                    _ => p.light_done = Some(now),
                }
                if p.light_done.is_some() {
                    let line = line(p);
                    let line = if self.simulated { format!("Simulated: {line}") } else { line };
                    println!("button {}: {line}", VARIANTS[i].title);
                    self.lines[i] = Some(line);
                    self.presses[i] = None;
                }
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
