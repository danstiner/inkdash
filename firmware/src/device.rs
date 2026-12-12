//! The panel controller as a `render::Controller`, with the I/O thread's touch and temperature.

use std::time::{Duration, Instant};

use esp_idf_svc::hal::spi::SpiError;
use gt911::Report;
use it8951::{Area, CHUNK, Error, Mode, Rows};
use render::{E1003, Rect, Waveform};

use crate::board::{Board, Panel};
use crate::io::Io;
use crate::touch::Stamped;
use crate::wire::{self, Wire};

/// A reading older than this asks the I/O thread for a fresh one; this update still goes out
/// with the reading it has.
const TEMPERATURE_AGE: Duration = Duration::from_secs(60);
/// `settle` waits for this long without a touching report, for at most `SETTLE_LIMIT`.
const QUIET: Duration = Duration::from_millis(150);
/// A load of more pixels than this is logged.
const BIG: usize = 100_000;
/// Whether a running waveform's end has been taken into `shows`. `Untracked` is a waveform that
/// began before `record`, or that the recording had no room for: its line is `wait`'s to log.
#[derive(Clone, Copy, PartialEq)]
enum Noted {
    No,
    Kept,
    Untracked,
}

/// The most waveforms `record` keeps.
const SHOWS: usize = 8;
const SETTLE_LIMIT: Duration = Duration::from_secs(5);

pub use render::model::Read;

pub struct Device<'a> {
    board: &'a mut Board,
    io: &'a Io,
    start: Instant,
    /// The temperature declared for the real waveform tables.
    declared: u16,
    /// A waveform started by `show`: when, and what.
    running: Option<(Instant, &'static str, Rect, Noted)>,
    /// The waveforms that finished while `recording`: name, area, milliseconds.
    shows: Vec<(&'static str, Rect, u128)>,
    recording: bool,
    /// A stream failed, so the controller may be mid-load: the next `wait`, `load`, `show` or
    /// `fast_table` fails once, as any failed command does, and the caller's recovery runs before anything is sent.
    stream_failed: bool,
}

impl<'a> Device<'a> {
    pub fn new(board: &'a mut Board, io: &'a Io, declared: u16) -> Self {
        Device {
            board,
            io,
            start: Instant::now(),
            declared,
            running: None,
            shows: Vec::with_capacity(SHOWS),
            recording: false,
            stream_failed: false,
        }
    }

    /// Starts or stops keeping the waveforms that finish, from none. One already running is
    /// not kept: it began before.
    pub fn record(&mut self, on: bool) {
        self.shows.clear();
        if let Some((_, _, _, noted @ Noted::No)) = &mut self.running {
            *noted = Noted::Untracked;
        }
        self.recording = on;
    }

    /// Keeps a waveform that has ended, while recording, and says whether it was kept.
    fn note(&mut self, what: &'static str, area: Rect, at: Instant) -> Noted {
        if self.recording && self.shows.len() < SHOWS {
            self.shows.push((what, area, at.elapsed().as_millis()));
            Noted::Kept
        } else {
            Noted::Untracked
        }
    }

    /// The waveforms kept, up to `SHOWS`.
    pub fn shows(&self) -> &[(&'static str, Rect, u128)] {
        &self.shows
    }

    /// Clears the whole panel to white with the INIT waveform.
    pub fn clear(&mut self) -> anyhow::Result<()> {
        log::info!("clear [INIT]: starts");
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

    /// Declares the I/O thread's latest reading, and asks for another once it is a minute old.
    pub fn refresh_temperature(&mut self) {
        let Some((c, at)) = self.io.celsius() else {
            return;
        };
        self.declared = declared(c);
        log::debug!(
            "temperature: {c:.1} C read {} s ago, {} C declared",
            at.elapsed().as_secs(),
            self.declared
        );
        if at.elapsed() >= TEMPERATURE_AGE {
            self.io.ask();
        }
    }

    /// Waits until the screen has been quiet for `QUIET` (so a finger that began during the
    /// load is not read as a gesture), then drops the reports queued meanwhile.
    pub fn settle(&mut self) {
        let start = Instant::now();
        let mut last = Instant::now();
        while last.elapsed() < QUIET && start.elapsed() < SETTLE_LIMIT {
            if let Some((Report::Touching { .. }, _)) =
                self.io.next(QUIET.saturating_sub(last.elapsed()))
            {
                last = Instant::now();
            }
        }
        while self.io.try_next().is_some() {}
    }

    /// Waits up to `timeout` for a touch report.
    pub fn listen(&mut self, timeout: Duration) -> Option<Read> {
        self.io.next(timeout).and_then(|s| read(self.start, s))
    }

    /// The oldest report the runner has not had, if any.
    pub fn next_read(&mut self) -> Option<Read> {
        while let Some(stamped) = self.io.try_next() {
            if let Some(r) = read(self.start, stamped) {
                return Some(r);
            }
        }
        None
    }

    /// Fails once after a failed stream, before the next command goes out: the controller may be
    /// mid-load, and the caller's recovery (a refresh) must run first.
    fn check_stream(&mut self) -> anyhow::Result<()> {
        if std::mem::take(&mut self.stream_failed) {
            anyhow::bail!("a stream failed and may have left the controller mid-load");
        }
        Ok(())
    }

    /// Loads the area out of `levels`, packed as a frame's over `source`.
    pub fn load_run(&mut self, area: Rect, source: Rect, levels: &[u16]) -> anyhow::Result<()> {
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
        self.board.panel.load_from(area, source, levels, || {})?;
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
    /// by the caller, with whether the waveform went to `shows`.
    pub fn wait_quiet(&mut self) -> anyhow::Result<Option<(String, bool)>> {
        self.board.panel.wait()?;
        Ok(self.running.take().map(|(at, what, area, noted)| {
            let noted = match noted {
                Noted::No => self.note(what, area, at),
                noted => noted,
            };
            let line = format!(
                "show [{what} {}x{}]: {} ms",
                area.w,
                area.h,
                at.elapsed().as_millis()
            );
            (line, noted == Noted::Kept)
        }))
    }
}

/// A turn's load while its rows are drawn: it begins with the first rows it is told are final,
/// and goes out in chunks as the rows to fill them come.
enum Feed {
    Idle,
    Open(Rows, Wire),
    Done,
    Failed,
}

impl Feed {
    /// Takes the frame's first `ready` rows, which are final, and sends what fills a chunk.
    /// With every row final, the load ends. A failure is logged and ends the stream, and `stream` then
    /// counts it as a failed step.
    fn rows(&mut self, panel: &mut Panel, frame: &[u16], ready: u16) {
        let mut state = std::mem::replace(self, Feed::Failed);
        if let Feed::Idle = state {
            let screen = area(E1003.screen());
            state = match Wire::new(panel.bus().queued_device()) {
                None => {
                    log::warn!("stream: no wire");
                    Feed::Failed
                }
                Some(wire) => match panel.begin_load(screen, screen, frame.len()) {
                    Ok(rows) => Feed::Open(rows, wire),
                    Err(e) => {
                        log::warn!("stream: the load did not begin: {e:?}");
                        Feed::Failed
                    }
                },
            };
        }
        if let Feed::Open(mut rows, mut wire) = state {
            state = match pump(&mut rows, &mut wire, frame, ready) {
                Ok(false) => Feed::Open(rows, wire),
                Ok(true) => {
                    drop(wire);
                    panel.finish_load(Ok(())).map_or_else(
                        |e| {
                            log::warn!("stream: the load did not end: {e:?}");
                            Feed::Failed
                        },
                        |()| Feed::Done,
                    )
                }
                Err(e) => {
                    log::warn!("stream: a chunk failed: {e:?}");
                    drop(wire);
                    panel.finish_load(Err(Error::Spi(e))).ok();
                    Feed::Failed
                }
            };
        }
        *self = state;
    }

    /// Ends a load the draw left unfinished.
    fn abandon(&mut self, panel: &mut Panel) {
        if matches!(self, Feed::Open(..)) {
            if let Feed::Open(_, wire) = std::mem::replace(self, Feed::Failed) {
                drop(wire);
            }
            panel.finish_load(Err(Error::Area)).ok();
        }
    }
}

/// Sends the chunks that `ready` rows fill, and with every row ready all there is: the load is
/// then done, and its last chunk has gone. Returns whether it is. Waits only for that, never
/// for a chunk it does not need to.
fn pump(rows: &mut Rows, wire: &mut Wire, frame: &[u16], ready: u16) -> Result<bool, SpiError> {
    let last = ready == E1003.height;
    loop {
        wire.poll()?;
        while wire.has_room() {
            let n = rows.available(ready);
            if n < CHUNK && !(last && n > 0) {
                break;
            }
            wire.send(|buf| rows.pack(frame, ready, buf))?;
        }
        if !last {
            return Ok(false);
        }
        if rows.is_done() && wire.is_idle() {
            return Ok(true);
        }
        wire.wait()?;
    }
}

fn area(r: Rect) -> Area {
    Area {
        x: r.x,
        y: r.y,
        w: r.w,
        h: r.h,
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

/// The whole degrees declared to the controller for a reading.
pub fn declared(celsius: f32) -> u16 {
    celsius.clamp(0.0, 50.0).round() as u16
}

impl render::Controller for Device<'_> {
    type Error = anyhow::Error;

    fn now(&self) -> Duration {
        self.start.elapsed()
    }

    fn busy(&mut self) -> bool {
        // An error looks busy, so no command goes out on a line that failed.
        let busy = self.board.panel.busy().unwrap_or_else(|e| {
            log::error!("panel: ready line: {e:?}");
            true
        });
        // The waveform ended by the time it was asked: as long as the loop's polling.
        if !busy && let Some((at, what, area, Noted::No)) = self.running {
            let noted = self.note(what, area, at);
            self.running = Some((at, what, area, noted));
        }
        busy
    }

    fn wait(&mut self) -> anyhow::Result<()> {
        self.check_stream()?;
        // A waveform in `shows` is logged by the caller, once, with the rest of its change.
        if let Some((line, false)) = self.wait_quiet()? {
            log::info!("{line}");
        }
        Ok(())
    }

    fn load(&mut self, area: Rect, source: Rect, words: &[u16]) -> anyhow::Result<()> {
        self.check_stream()?;
        let t = Instant::now();
        self.load_run(area, source, words)?;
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

    fn stream<R>(&mut self, draw: impl FnOnce(&mut dyn FnMut(&[u16], u16)) -> R) -> (R, bool) {
        if render::Controller::busy(self) || !wire::usable() {
            return (draw(&mut |_, _| {}), false);
        }
        let (panel, mut feed, mut began) = (&mut self.board.panel, Feed::Idle, None);
        let drawn = draw(&mut |frame, ready| {
            began.get_or_insert_with(Instant::now);
            feed.rows(panel, frame, ready);
        });
        feed.abandon(panel);
        let done = matches!(feed, Feed::Done);
        self.stream_failed |= matches!(feed, Feed::Failed);
        if let (true, Some(began)) = (done, began) {
            let screen = E1003.screen();
            log::info!(
                "stream [{},{} {}x{}]: {} ms from its first row",
                screen.x,
                screen.y,
                screen.w,
                screen.h,
                began.elapsed().as_millis()
            );
        }
        (drawn, done)
    }

    fn show(&mut self, area: Rect, waveform: Waveform) -> anyhow::Result<()> {
        self.check_stream()?;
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
        self.running = Some((Instant::now(), name, area, Noted::No));
        Ok(())
    }

    fn fast_table(&mut self, on: bool) -> anyhow::Result<()> {
        self.check_stream()?;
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
