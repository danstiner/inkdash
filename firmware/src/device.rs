//! The panel controller as a `render::Controller`, and the touch reads made while it loads.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use esp_idf_svc::hal::delay::Delay;
use gt911::Report;
use it8951::{Area, Mode};
use render::{E1003, Event, Gestures, Rect, Waveform};

use crate::board::Board;
use crate::touch::{Stamped, Touch};

/// A reading older than this is taken again before the next update.
const TEMPERATURE_AGE: Duration = Duration::from_secs(60);
/// A finger moves this far (px) and it is no longer a tap; this far along and it is a swipe.
const SLOP: u16 = 36;
const SWIPE: u16 = 144;
/// `settle` waits for this long without a touching report, for at most `SETTLE_LIMIT`.
const QUIET: Duration = Duration::from_millis(150);
const SETTLE_LIMIT: Duration = Duration::from_secs(5);

pub struct Device<'a> {
    board: &'a mut Board,
    touch: &'a mut Touch,
    start: Instant,
    gestures: Gestures,
    pub events: VecDeque<Event>,
    /// The temperature declared for the real waveform tables.
    declared: u16,
    read_at: Instant,
    /// A waveform started by `show`: when, and what.
    running: Option<(Instant, String)>,
    /// When the first waveform since `clear_marks` started and when the last one ended.
    pub marks: Marks,
    /// When the finger last went down and when it was last read touching.
    pub touched: Touched,
}

#[derive(Clone, Copy)]
pub struct Touched {
    pub down: Instant,
    pub last: Instant,
}

#[derive(Default, Clone, Copy)]
pub struct Marks {
    pub started: Option<Instant>,
    pub ended: Option<Instant>,
}

impl<'a> Device<'a> {
    pub fn new(board: &'a mut Board, touch: &'a mut Touch, declared: u16) -> Self {
        Device {
            board,
            touch,
            start: Instant::now(),
            gestures: Gestures::new(SLOP, SWIPE),
            events: VecDeque::new(),
            declared,
            read_at: Instant::now(),
            running: None,
            marks: Marks::default(),
            touched: Touched {
                down: Instant::now(),
                last: Instant::now(),
            },
        }
    }

    /// Clears the whole panel to white with the INIT waveform.
    pub fn clear(&mut self) -> anyhow::Result<()> {
        let t = Instant::now();
        let screen = E1003.screen();
        self.board.panel.start(
            Area {
                x: screen.x,
                y: screen.y,
                w: screen.w,
                h: screen.h,
            },
            Mode::Init,
        )?;
        self.board.panel.wait()?;
        log::info!("clear [INIT]: {} ms", t.elapsed().as_millis());
        Ok(())
    }

    /// Reads the temperature again when the last reading is over a minute old.
    pub fn refresh_temperature(&mut self) {
        if self.read_at.elapsed() < TEMPERATURE_AGE {
            return;
        }
        self.read_at = Instant::now();
        let mut delay = Delay::new_default();
        let mut result = sht4x::celsius(&mut self.board.i2c, &mut delay);
        for retry in 1..=2 {
            let Err(e) = &result else {
                break;
            };
            log::warn!("temperature: retry {retry}: {e:?}");
            delay.delay_ms(50);
            result = sht4x::celsius(&mut self.board.i2c, &mut delay);
        }
        match result {
            Ok(c) => {
                self.declared = c.clamp(0.0, 50.0).round() as u16;
                log::info!("temperature: {c:.1} C, {} C declared", self.declared);
            }
            Err(e) => log::error!("temperature: {e:?}; keeping {} C", self.declared),
        }
    }

    /// After a flash: forgets the touch in progress, waits until the screen has been quiet
    /// for `QUIET` (so a finger that began during the load is not read as a gesture), then
    /// drops the events queued meanwhile.
    pub fn settle(&mut self) {
        self.gestures = Gestures::new(SLOP, SWIPE);
        let start = Instant::now();
        let mut last = Instant::now();
        while last.elapsed() < QUIET && start.elapsed() < SETTLE_LIMIT {
            match self
                .touch
                .next(&mut self.board.i2c, QUIET.saturating_sub(last.elapsed()))
            {
                Ok(Some((Report::Touching { .. }, _))) => last = Instant::now(),
                Ok(_) => {}
                Err(_) => std::thread::sleep(Duration::from_millis(10)),
            }
        }
        self.events.clear();
    }

    /// Reads touch once and turns what it finds into events, for the loop between pages.
    pub fn poll(&mut self, timeout: Duration) {
        if let Ok(Some(stamped)) = self.touch.next(&mut self.board.i2c, timeout) {
            feed(
                &mut self.gestures,
                &mut self.events,
                &mut self.touched,
                self.start,
                stamped,
            );
        }
        if let Some(event) = self.gestures.quiet(self.start.elapsed()) {
            self.events.push_back(event);
        }
    }

    fn end_run(&mut self) {
        if let Some((at, what)) = self.running.take() {
            self.marks.ended = Some(Instant::now());
            log::info!("show [{what}]: {} ms", at.elapsed().as_millis());
        }
    }
}

/// A report in screen px to the recogniser; a finger off the screen counts as quiet.
fn feed(
    gestures: &mut Gestures,
    events: &mut VecDeque<Event>,
    touched: &mut Touched,
    start: Instant,
    (report, at): Stamped,
) {
    let now = at.saturating_duration_since(start);
    let event = match report {
        Report::Nothing => None,
        Report::Lifted => gestures.report(0, None, now),
        Report::Touching { fingers, x, y } => {
            gestures.report(fingers, E1003.touch.to_screen(&E1003, (x, y)), now)
        }
    };
    if matches!(report, Report::Touching { .. }) {
        touched.last = at;
    }
    if matches!(event, Some(Event::Down(_))) {
        touched.down = at;
    }
    events.extend(event);
}

impl render::Controller for Device<'_> {
    type Error = anyhow::Error;

    fn now(&self) -> Duration {
        self.start.elapsed()
    }

    fn busy(&mut self) -> bool {
        // An error looks busy, so no command goes out on a line that failed.
        self.board.panel.busy().unwrap_or_else(|e| {
            log::error!("panel: ready line: {e:?}");
            true
        })
    }

    fn wait(&mut self) -> anyhow::Result<()> {
        self.board.panel.wait()?;
        self.end_run();
        Ok(())
    }

    /// Reads touch between the chunks, so a report is stamped when it was read.
    fn load(&mut self, area: Rect, levels: &[u8]) -> anyhow::Result<()> {
        let t = Instant::now();
        let Device {
            board,
            touch,
            gestures,
            events,
            touched,
            start,
            ..
        } = self;
        let Board { panel, i2c, .. } = &mut **board;
        let area_ = Area {
            x: area.x,
            y: area.y,
            w: area.w,
            h: area.h,
        };
        panel.load(area_, levels, || {
            if let Ok(Some(stamped)) = touch.try_next(i2c) {
                feed(gestures, events, touched, *start, stamped);
            }
        })?;
        log::info!(
            "load [{},{} {}x{}]: {} ms",
            area.x,
            area.y,
            area.w,
            area.h,
            t.elapsed().as_millis()
        );
        Ok(())
    }

    fn show(&mut self, area: Rect, waveform: Waveform) -> anyhow::Result<()> {
        let (mode, name) = match waveform {
            Waveform::Du => (Mode::Du, "DU"),
            Waveform::Gc16 => (Mode::Gc16, "GC16"),
        };
        self.board.panel.start(
            Area {
                x: area.x,
                y: area.y,
                w: area.w,
                h: area.h,
            },
            mode,
        )?;
        let now = Instant::now();
        self.marks.started.get_or_insert(now);
        self.running = Some((now, format!("{name} {}x{}", area.w, area.h)));
        Ok(())
    }

    fn fast_table(&mut self, on: bool) -> anyhow::Result<()> {
        let celsius = if on {
            E1003.fast_celsius
        } else {
            self.declared
        };
        self.board.panel.set_temperature(celsius)?;
        self.board.panel.wait()?;
        Ok(())
    }
}
