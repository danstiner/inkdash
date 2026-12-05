//! The touch latency experiment on the device: six buttons, each updated a different
//! way (see `inkcore::experiment`), each showing the timings of its last tap.

use std::time::{Duration, Instant};

use anyhow::Result;
use esp_idf_svc::hal::delay::FreeRtos;

use inkcore::experiment::{button_rect, calibration_point, hit, Ink, Trigger, VARIANTS};
use inkcore::{DashState, Pipeline, Rect, Speculation, HEIGHT, WIDTH};

use crate::it8951::{It8951, Mode};
use crate::{heap, ms, send, Report, Touch};

/// Fast ink is DU from the table the controller uses for a panel this warm: about 175 ms
/// instead of about 330 ms at 22 C, with less drive than the ink needs.
const FAST_CELSIUS: u16 = 45;
/// Fast-ink buttons are redrawn properly this long after the last touch.
const CLEANUP_AFTER: Duration = Duration::from_secs(5);
/// How long a simulated tap holds the finger down.
const SIMULATED_PRESS: Duration = Duration::from_millis(90);

struct Experiment<'a, 'd> {
    epd: &'a mut It8951<'d>,
    pipe: Pipeline,
    room: u16,
    /// Temperature whose waveform table the controller has loaded.
    table: u16,
    /// Each prepared button's next state, already in the controller's image memory.
    specs: Vec<Option<Speculation>>,
    /// Whether a button's display command can be armed (finishing it early is harmless).
    armable: Vec<bool>,
    /// Fast-ink buttons not yet redrawn properly.
    dirty: Vec<usize>,
    last_touch: Instant,
    mirror: (bool, bool),
    /// The button under the finger, and how its touch went so far.
    pressed: Option<Pressed>,
    simulated: bool,
}

struct Pressed {
    button: usize,
    at: Instant,
    /// Time spent on the touch switching waveform tables.
    switched: Duration,
    /// For a touch-triggered button: when the ink started and the waveform ended.
    acted: Option<(Duration, Duration)>,
}

impl Experiment<'_, '_> {
    /// Load the waveform table for `celsius`, if it is not loaded already. Returns the
    /// time that took, including the controller digesting it.
    fn table(&mut self, celsius: u16) -> Result<Duration> {
        if self.table == celsius {
            return Ok(Duration::ZERO);
        }
        let t = Instant::now();
        self.epd.set_temperature(celsius)?;
        self.epd.wait()?;
        self.table = celsius;
        Ok(t.elapsed())
    }

    fn prepare(&mut self, i: usize) -> Result<()> {
        if !VARIANTS[i].prepared {
            return Ok(());
        }
        let spec = self.pipe.speculate_button(i);
        let r = spec.rect;
        self.epd.load(r.x as u16, r.y as u16, r.w as u16, r.h as u16, &spec.pixels)?;
        self.armable[i] = self.pipe.top_row_unchanged(&spec);
        self.specs[i] = Some(spec);
        Ok(())
    }

    fn map(&self, x: u16, y: u16) -> (usize, usize) {
        let (x, y) = (x as usize, y as usize);
        (
            if self.mirror.0 { WIDTH - 1 - x.min(WIDTH - 1) } else { x },
            if self.mirror.1 { HEIGHT - 1 - y.min(HEIGHT - 1) } else { y },
        )
    }

    fn calibrate(&mut self, x: u16, y: u16) -> Result<()> {
        let (cx, cy) = calibration_point();
        let (x, y) = (x as i64, y as i64);
        let near = |a: i64, b: usize| (a - b as i64).abs();
        self.mirror = (
            near(x, WIDTH - 1 - cx) < near(x, cx),
            near(y, HEIGHT - 1 - cy) < near(y, cy),
        );
        println!("calibration: touch at ({x}, {y}), mirror x {}, mirror y {}", self.mirror.0, self.mirror.1);
        let mut s = self.pipe.state.clone();
        s.calibrate = false;
        let ups = self.pipe.advance(s);
        self.table(self.room)?;
        send(self.epd, &ups)
    }

    fn press(&mut self, x: usize, y: usize, at: Instant) -> Result<()> {
        let Some(i) = hit(x, y) else { return Ok(()) };
        let v = &VARIANTS[i];
        let switched = self.table(if v.ink == Ink::Fast { FAST_CELSIUS } else { self.room })?;
        self.last_touch = Instant::now();
        self.pressed = Some(Pressed { button: i, at, switched, acted: None });
        match v.trigger {
            Trigger::Touch => {
                let acted = self.act(i, at, false)?;
                self.pressed.as_mut().unwrap().acted = Some(acted);
            }
            Trigger::Lift => {
                if v.prepared && self.armable[i] {
                    let r = button_rect(i).aligned();
                    self.epd.arm(r.x as u16, r.y as u16, r.w as u16)?;
                }
            }
        }
        Ok(())
    }

    fn lift(&mut self, at: Instant) -> Result<()> {
        let Some(p) = self.pressed.take() else { return Ok(()) };
        let i = p.button;
        self.last_touch = Instant::now();
        let held = at - p.at;
        let line = match (VARIANTS[i].trigger, p.acted) {
            (Trigger::Touch, Some((started, done))) => format!(
                "Ink moved {:.0} ms after the touch, done {:.0} ms.{}",
                ms(started), ms(done), switch_note(p.switched)
            ),
            _ => {
                let armed = self.epd.is_armed();
                let (started, done) = self.act(i, at, armed)?;
                format!(
                    "Ink moved {:.0} ms after the lift, done {:.0} ms ({:.0} ms after the touch).{}",
                    ms(started), ms(done), ms(held + done), switch_note(p.switched)
                )
            }
        };
        let line = if self.simulated { format!("Simulated: {line}") } else { line };
        println!("button {}: {line}", VARIANTS[i].title);
        // The timings under the button, at the real temperature, then the next state.
        self.table(self.room)?;
        let mut s = self.pipe.state.clone();
        s.buttons[i].1 = line;
        let ups = self.pipe.advance(s);
        send(self.epd, &ups)?;
        self.prepare(i)?;
        if VARIANTS[i].ink == Ink::Fast && !self.dirty.contains(&i) {
            self.dirty.push(i);
        }
        Ok(())
    }

    /// Toggle button `i` the way its variant does. Returns when the ink started moving and
    /// when the waveform ended, both from `at`.
    fn act(&mut self, i: usize, at: Instant, armed: bool) -> Result<(Duration, Duration)> {
        let v = &VARIANTS[i];
        let mode = if v.ink == Ink::Grey { Mode::Gc16 } else { Mode::Du };
        if let Some(spec) = self.specs[i].take() {
            let r = spec.rect;
            if armed {
                self.epd.fire(r.h as u16, mode)?;
            } else {
                self.epd.start(r.x as u16, r.y as u16, r.w as u16, r.h as u16, mode)?;
            }
            let started = at.elapsed();
            // Slint catches up while the panel is busy.
            let rest = self.pipe.confirm(&spec);
            self.epd.wait()?;
            let done = at.elapsed();
            if !rest.is_empty() {
                println!("  speculation missed: {} more update(s)", rest.len());
                send(self.epd, &rest)?;
            }
            Ok((started, done))
        } else {
            // Plain: draw now, then load and drive.
            let mut s = self.pipe.state.clone();
            s.buttons[i].0 = !s.buttons[i].0;
            let ups = self.pipe.advance(s);
            let mut started = None;
            for u in &ups {
                let r = u.rect;
                self.epd.load(r.x as u16, r.y as u16, r.w as u16, r.h as u16, &u.pixels)?;
                self.epd.start(r.x as u16, r.y as u16, r.w as u16, r.h as u16, mode)?;
                started.get_or_insert(at.elapsed());
                self.epd.wait()?;
            }
            Ok((started.unwrap_or_default(), at.elapsed()))
        }
    }

    /// Once the screen has been left alone: redraw fast-ink buttons properly. The image
    /// memory holds their next state, so put the current pixels back first.
    fn idle(&mut self) -> Result<()> {
        if self.dirty.is_empty() || self.pressed.is_some() || self.last_touch.elapsed() < CLEANUP_AFTER {
            return Ok(());
        }
        self.table(self.room)?;
        for i in std::mem::take(&mut self.dirty) {
            let r: Rect = button_rect(i).aligned();
            let now = self.pipe.render_current(r);
            let t = Instant::now();
            self.epd.load(r.x as u16, r.y as u16, r.w as u16, r.h as u16, &now)?;
            self.epd.start(r.x as u16, r.y as u16, r.w as u16, r.h as u16, Mode::Gc16)?;
            self.epd.wait()?;
            println!("clean-up: {} redrawn with GC16 in {:.0} ms", VARIANTS[i].title, ms(t.elapsed()));
            if let Some(spec) = &self.specs[i] {
                let r = spec.rect;
                self.epd.load(r.x as u16, r.y as u16, r.w as u16, r.h as u16, &spec.pixels)?;
            }
        }
        Ok(())
    }
}

fn switch_note(switched: Duration) -> String {
    if switched.is_zero() {
        String::new()
    } else {
        format!(" Includes {:.0} ms switching waveform tables.", ms(switched))
    }
}

pub fn run(epd: &mut It8951, touch: &mut Touch, room: u16) -> Result<()> {
    // The experiment page, drawn whole.
    let t = Instant::now();
    inkcore::init_platform();
    let mut state = DashState::new("10:42");
    state.page = 1;
    state.calibrate = true;
    let pipe = Pipeline::new(state);
    let (_, busy) = epd.display(0, 0, crate::it8951::WIDTH, crate::it8951::HEIGHT, Mode::Init)?;
    let crisp = pipe.shown.crisp_zones();
    const BAND: usize = 108;
    for y in (0..HEIGHT).step_by(BAND) {
        let rect = Rect { x: 0, y, w: WIDTH, h: BAND.min(HEIGHT - y) };
        let px = pipe.shown.render_rect(rect, &crisp);
        epd.load(0, y as u16, rect.w as u16, rect.h as u16, &px)?;
    }
    epd.display(0, 0, crate::it8951::WIDTH, crate::it8951::HEIGHT, Mode::Gc16)?;
    println!("experiment page shown in {:.0} ms (clear {:.0} ms)", ms(t.elapsed()), ms(busy));

    let n = VARIANTS.len();
    let mut ex = Experiment {
        epd,
        pipe,
        room,
        table: room,
        specs: (0..n).map(|_| None).collect(),
        armable: vec![false; n],
        dirty: Vec::new(),
        last_touch: Instant::now(),
        mirror: (false, false),
        pressed: None,
        simulated: true,
    };
    let t = Instant::now();
    for i in 0..n {
        ex.prepare(i)?;
    }
    println!(
        "prepared buttons in {:.0} ms; armable: {:?}",
        ms(t.elapsed()),
        (0..n).filter(|&i| ex.armable[i]).map(|i| VARIANTS[i].title).collect::<Vec<_>>()
    );
    heap("prepared");

    // Simulated taps: each starts with a real touch-controller read (no finger, so it
    // reports nothing), then carries on as if it had reported the centre of the button.
    ex.calibrate(calibration_point().0 as u16, calibration_point().1 as u16)?;
    for _round in 0..2 {
        for i in 0..n {
            FreeRtos::delay_ms(600);
            let r = button_rect(i);
            let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
            let at = Instant::now();
            let _ = touch.poll();
            ex.press(x, y, at)?;
            let held = at.elapsed();
            if held < SIMULATED_PRESS {
                FreeRtos::delay_ms(ms(SIMULATED_PRESS - held) as u32);
            }
            let at = Instant::now();
            let _ = touch.poll();
            ex.lift(at)?;
        }
    }
    ex.last_touch = Instant::now() - CLEANUP_AFTER;
    ex.idle()?;
    heap("after simulated taps");

    // Back to the calibration square for real touches; the simulated timings stay on
    // screen, marked as such, until each button is tapped.
    ex.simulated = false;
    let mut s = ex.pipe.state.clone();
    s.calibrate = true;
    let ups = ex.pipe.advance(s);
    send(ex.epd, &ups)?;
    println!("ready: touch the black square, then the buttons");

    let mut calibrated = false;
    let mut down = false;
    loop {
        match touch.poll() {
            Ok(Report::Touching(x, y)) if !down => {
                let at = Instant::now();
                down = true;
                if !calibrated {
                    ex.calibrate(x, y)?;
                    calibrated = true;
                } else {
                    let (px, py) = ex.map(x, y);
                    println!("touch at ({x}, {y}) -> ({px}, {py})");
                    ex.press(px, py, at)?;
                }
            }
            Ok(Report::Lifted) if down => {
                down = false;
                ex.lift(Instant::now())?;
            }
            Ok(_) => {}
            Err(e) => println!("touch read failed: {e}"),
        }
        ex.idle()?;
        FreeRtos::delay_ms(1);
    }
}
