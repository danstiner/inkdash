//! The panel controller as a `render::Controller`, and the touch reads made while it loads.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use esp_idf_svc::hal::delay::Delay;
use gt911::Report;
use it8951::{Area, Mode};
use render::{E1003, Rect, Waveform};

use crate::board::Board;
use crate::touch::{self, Stamped, Touch};

/// A reading older than this is taken again before the next update.
const TEMPERATURE_AGE: Duration = Duration::from_secs(60);
/// `settle` waits for this long without a touching report, for at most `SETTLE_LIMIT`.
const QUIET: Duration = Duration::from_millis(150);
/// A load of more pixels than this is logged.
const BIG: usize = 100_000;
const SETTLE_LIMIT: Duration = Duration::from_secs(5);

/// A touch report for `Runner::report`: fingers, the first one's raw place, and when it was read.
pub type Read = (u8, Option<(u16, u16)>, Duration);

pub struct Device<'a> {
    board: &'a mut Board,
    touch: &'a mut Touch,
    start: Instant,
    /// Reports read during a load, which the runner takes after the step, in order.
    pub reads: VecDeque<Read>,
    /// The temperature declared for the real waveform tables.
    declared: u16,
    read_at: Instant,
    /// A waveform started by `show`: when, and what.
    running: Option<(Instant, &'static str, Rect)>,
}

impl<'a> Device<'a> {
    pub fn new(board: &'a mut Board, touch: &'a mut Touch, declared: u16) -> Self {
        Device {
            board,
            touch,
            start: Instant::now(),
            reads: VecDeque::new(),
            declared,
            read_at: Instant::now(),
            running: None,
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

    /// Waits until the screen has been quiet for `QUIET` (so a finger that began during the
    /// load is not read as a gesture), then drops the reports queued meanwhile.
    pub fn settle(&mut self) {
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
        self.reads.clear();
    }

    /// Waits up to `timeout` for a touch report.
    pub fn listen(&mut self, timeout: Duration) -> Result<Option<Read>, touch::TouchError> {
        let stamped = self.touch.next(&mut self.board.i2c, timeout)?;
        Ok(stamped.and_then(|s| read(self.start, s)))
    }

    /// Loads the area out of `levels`, packed as a frame's over `source`, which may be wider
    /// than the area; with `listen`, reads touch between the chunks.
    pub fn load_run(
        &mut self,
        area: Rect,
        source: Rect,
        levels: &[u16],
        listen: bool,
    ) -> anyhow::Result<()> {
        let Device {
            board,
            touch,
            reads,
            start,
            ..
        } = self;
        let Board { panel, i2c, .. } = &mut **board;
        let area = Area {
            x: area.x,
            y: area.y,
            w: area.w,
            h: area.h,
        };
        let source = Area {
            x: source.x,
            y: source.y,
            w: source.w,
            h: source.h,
        };
        if listen {
            panel.load_from(area, source, levels, || {
                if let Ok(Some(stamped)) = touch.try_next(i2c) {
                    reads.extend(read(*start, stamped));
                }
            })?;
        } else {
            panel.load_from(area, source, levels, || {})?;
        }
        Ok(())
    }

    /// Reads image memory back at the base clock; see `it8951::It8951::read_memory`.
    #[cfg(feature = "clock")]
    pub fn read_memory(&mut self, offset: u32, out: &mut [u16]) -> anyhow::Result<()> {
        Ok(self.board.panel.read_memory(offset, out)?)
    }

    /// Sets the clock of the next loads' pixels.
    #[cfg(feature = "clock")]
    pub fn set_load_clock(&mut self, hz: u32) -> anyhow::Result<()> {
        self.board.panel.bus().set_load_clock(hz)
    }

    /// Waits for the waveform and returns the line that says how long it ran, to be logged
    /// by the caller.
    pub fn wait_quiet(&mut self) -> anyhow::Result<Option<String>> {
        self.board.panel.wait()?;
        Ok(self.running.take().map(|(at, what, area)| {
            format!(
                "show [{what} {}x{}]: {} ms",
                area.w,
                area.h,
                at.elapsed().as_millis()
            )
        }))
    }
}

/// A stamped report as the runner takes it; `None` for no news.
fn read(start: Instant, (report, at): Stamped) -> Option<Read> {
    let at = at.saturating_duration_since(start);
    match report {
        Report::Nothing => None,
        Report::Lifted => Some((0, None, at)),
        Report::Touching { fingers, x, y } => Some((fingers, Some((x, y)), at)),
    }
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
        if let Some(line) = self.wait_quiet()? {
            log::info!("{line}");
        }
        Ok(())
    }

    /// Reads touch between the chunks, so a report is stamped when it was read.
    fn load(&mut self, area: Rect, levels: &[u16]) -> anyhow::Result<()> {
        let t = Instant::now();
        self.load_run(area, area, levels, true)?;
        // A control's look is small and must not wait on the log.
        if usize::from(area.w) * usize::from(area.h) > BIG {
            log::info!(
                "load [{},{} {}x{}]: {} ms",
                area.x,
                area.y,
                area.w,
                area.h,
                t.elapsed().as_millis()
            );
        }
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
        self.running = Some((Instant::now(), name, area));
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
