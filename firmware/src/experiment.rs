//! The touch latency experiment on the device: six buttons, dark while held, each driven
//! a different way (see `inkcore::experiment`), each showing the timings of its last press.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use anyhow::Result;
use esp_idf_svc::hal::delay::FreeRtos;

use inkcore::experiment::{button_rect, Bench, Controller, VARIANTS};
use inkcore::{DashState, Pipeline, Rect, HEIGHT, WIDTH};

use crate::it8951::{It8951, Mode};
use crate::{heap, ms, Report, Touch};

/// Fast ink is DU from the table the controller uses for a panel this warm: about 175 ms
/// instead of about 330 ms at 22 C, with less drive than the ink needs.
const FAST_CELSIUS: u16 = 45;
/// The touch controller reports every 10 ms; read it a little more often than that.
const POLL_EVERY: Duration = Duration::from_millis(4);

struct Device<'a, 'd, 't> {
    epd: &'a mut It8951<'d>,
    touch: &'a mut Touch<'t>,
    start: Instant,
    room: u16,
    /// Touch reports, with when they were read.
    inputs: VecDeque<(Duration, Report)>,
    last_poll: Instant,
}

fn poll(touch: &mut Touch, start: Instant, inputs: &mut VecDeque<(Duration, Report)>, last: &mut Instant) {
    if last.elapsed() < POLL_EVERY {
        return;
    }
    *last = Instant::now();
    match touch.poll() {
        Ok(Report::Nothing) => {}
        Ok(r) => inputs.push_back((start.elapsed(), r)),
        Err(e) => println!("touch read failed: {e}"),
    }
}

impl Device<'_, '_, '_> {
    fn poll(&mut self) {
        poll(self.touch, self.start, &mut self.inputs, &mut self.last_poll);
    }
}

impl Controller for Device<'_, '_, '_> {
    type Error = anyhow::Error;

    fn now(&self) -> Duration {
        self.start.elapsed()
    }

    fn busy(&mut self) -> bool {
        self.epd.busy()
    }

    /// Reads the touch controller between chunks, so a touch during a load is timed when
    /// it happened.
    fn load(&mut self, r: Rect, px: &[u8]) -> Result<()> {
        let (touch, inputs, last, start) = (&mut *self.touch, &mut self.inputs, &mut self.last_poll, self.start);
        self.epd
            .load_with(r.x as u16, r.y as u16, r.w as u16, r.h as u16, px, || poll(touch, start, inputs, last))
    }

    fn show(&mut self, r: Rect, grey: bool) -> Result<()> {
        let mode = if grey { Mode::Gc16 } else { Mode::Du };
        self.epd.start(r.x as u16, r.y as u16, r.w as u16, r.h as u16, mode)
    }

    fn fast_table(&mut self, on: bool) -> Result<()> {
        self.epd.set_temperature(if on { FAST_CELSIUS } else { self.room })?;
        self.epd.wait()
    }
}

pub fn run(epd: &mut It8951, touch: &mut Touch, room: u16) -> Result<()> {
    // The experiment page, drawn whole.
    let t = Instant::now();
    inkcore::init_platform();
    let mut state = DashState::new("10:42");
    state.page = 1;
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

    let t = Instant::now();
    let mut bench = Bench::new(pipe);
    println!("buttons' looks drawn in {:.0} ms", ms(t.elapsed()));
    heap("looks drawn");

    let start = Instant::now();
    let mut dev = Device { epd, touch, start, room, inputs: VecDeque::new(), last_poll: start };

    // Simulated presses first, through the same path as real ones: each button for 90 ms,
    // 2.5 s apart (a grey change takes about a second each way), then B held for 800 ms.
    // Real touches meanwhile are ignored.
    bench.simulated = true;
    let mut script: VecDeque<(Duration, Option<usize>)> = VecDeque::new();
    let at = |t: u64| Duration::from_millis(t);
    for i in 0..VARIANTS.len() {
        let t = 2000 + i as u64 * 2500;
        script.push_back((at(t), Some(i)));
        script.push_back((at(t + 90), None));
    }
    script.extend([(at(17500), Some(1)), (at(18300), None)]);

    let mut down = false;
    loop {
        let now = dev.now();
        if let Some(&(t, ev)) = script.front() {
            if now >= t {
                script.pop_front();
                match ev {
                    Some(i) => {
                        let r = button_rect(i);
                        bench.touch(r.x + r.w / 2, r.y + r.h / 2, now);
                    }
                    None => bench.lift(now),
                }
            }
        }
        dev.poll();
        while let Some((at, report)) = dev.inputs.pop_front() {
            if bench.simulated {
                continue;
            }
            match report {
                Report::Touching(x, y) if !down => {
                    down = true;
                    println!("touch at ({x}, {y})");
                    bench.touch(x as usize, y as usize, at);
                }
                Report::Lifted if down => {
                    down = false;
                    bench.lift(at);
                }
                _ => {}
            }
        }
        let did = bench.step(&mut dev)?;
        if bench.simulated && script.is_empty() && bench.settled() {
            bench.simulated = false;
            heap("after simulated presses");
            println!("ready: press the buttons");
        }
        if !did {
            FreeRtos::delay_ms(1);
        }
    }
}
