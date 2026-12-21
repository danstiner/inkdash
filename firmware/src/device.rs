//! The panel controller as a `render::Controller`, with the I/O thread's touch and temperature.

use std::time::{Duration, Instant};

use esp_idf_svc::hal::spi::SpiError;
use gt911::Report;
use it8951::{Area, CHUNK, Error, Mode, Rows};
use link::{NOTE_EVERY, Note, Retry, Streak};
use render::{E1003, Rect, Waveform};

use crate::board::{self, Board, Panel};
use crate::io::Io;
use crate::touch::Stamped;
use crate::wire::{self, Wire};

/// A reading older than this asks the I/O thread for a fresh one; this update still goes out
/// with the reading it has.
const TEMPERATURE_AGE: Duration = Duration::from_secs(60);
/// `settle` waits for this long without a touching report, for at most `SETTLE_LIMIT`.
const QUIET: Duration = Duration::from_millis(150);
const SETTLE_LIMIT: Duration = Duration::from_secs(5);

pub use render::model::Read;

/// A waveform that ended: its name, its area, the milliseconds since it began, and the
/// milliseconds of the load that went out for it, if one did. It displays as the line
/// `DU 112x146 at (440, 33): send 3 ms, draw 283 ms`.
#[derive(Clone, Copy)]
pub struct Shown {
    pub what: &'static str,
    pub area: Rect,
    pub ms: u128,
    pub sent: Option<u128>,
}

impl std::fmt::Display for Shown {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Rect { x, y, w, h } = self.area;
        write!(f, "{} {w}x{h} at ({x}, {y}): ", self.what)?;
        if let Some(sent) = self.sent {
            write!(f, "send {sent} ms, ")?;
        }
        write!(f, "draw {} ms", self.ms)
    }
}

/// Whether the controller can be sent anything.
#[derive(Clone, Copy)]
enum Supply {
    /// Powered and initialised.
    Up,
    /// Cut on purpose (`power_down`). Only `power_up` leaves it.
    #[expect(dead_code, reason = "nothing powers the controller down yet")]
    Off,
    /// A power-up failed: the controller may be on but is not initialised. The next command
    /// that needs it tries again once the schedule allows.
    Failed(Retry),
}

/// The error of the command that found the controller powered up again, after its power-up had
/// failed. The controller's memory is empty and the caller's picture of the panel is wrong, so
/// the caller does not count this as a failure of the panel and sends the whole screen
/// (`Runner::refresh`) before anything else. Raised by `ensure_up`, once per successful retried
/// power-up, for whichever command came first: every command that needs the controller goes
/// through it (`clear`, `read_area`, `wait`, `wait_quiet`, `load`, `load_look`, `show`,
/// `fast_table`, `check_stream`).
#[derive(Debug)]
pub struct PoweredUp;

impl std::fmt::Display for PoweredUp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the controller was powered up again and its memory is empty")
    }
}

impl std::error::Error for PoweredUp {}

pub struct Device<'a> {
    board: &'a mut Board,
    io: &'a Io,
    start: Instant,
    /// The temperature declared for the real waveform tables.
    declared: u16,
    /// A waveform started by `show`: when, and what.
    running: Option<(Instant, &'static str, Rect, Option<u128>)>,
    /// The last load of an update's area: carried into the line of the waveform that shows it.
    sent: Option<(Rect, u128)>,
    /// A stream failed, so the controller may be mid-load: the next `wait`, `load`, `show` or
    /// `fast_table` fails once, as any failed command does, and the caller's recovery runs before anything is sent.
    stream_failed: bool,
    /// The ready line's failures: `busy` is asked in a loop, and a broken line fails every time.
    ready_failing: Streak,
    /// While the controller is not `Up`, nothing is sent to it, every command that needs it
    /// fails, and it is never busy.
    supply: Supply,
}

impl<'a> Device<'a> {
    pub fn new(board: &'a mut Board, io: &'a Io, declared: u16) -> Self {
        Device {
            board,
            io,
            start: Instant::now(),
            declared,
            running: None,
            sent: None,
            stream_failed: false,
            ready_failing: Streak::new(NOTE_EVERY),
            supply: Supply::Up,
        }
    }

    /// Cuts the controller's and the panel's power. The panel keeps its image. Call it with
    /// nothing in flight, once the last update has been shown.
    ///
    /// The controller's pins are parked before the rails go, and the rails are cut even if
    /// parking failed. The first error is returned.
    #[expect(dead_code, reason = "nothing powers the controller down yet")]
    pub fn power_down(&mut self) -> anyhow::Result<()> {
        if let Some((_, what, area, _)) = self.running.take() {
            log::debug!("{what} on {area:?} was still running when the controller went down");
        }
        self.supply = Supply::Off;
        let parked = board::park(&mut self.board.panel);
        let cut = self.board.power.off();
        parked.and(cut)
    }

    /// Powers the controller and the panel the way the start does, and initialises the
    /// controller with the temperature as it was last declared. Returns how long it took. The
    /// controller has lost what was in its memory: the next draw sends the whole screen.
    ///
    /// On a failure the controller stays unusable and the error is returned; the next command
    /// that needs it tries again, after a backoff that grows to a minute (`ensure_up`).
    pub fn power_up(&mut self) -> anyhow::Result<Duration> {
        let t = Instant::now();
        if let Err(e) = self.try_power_up() {
            let now = Instant::now();
            let mut retry = match self.supply {
                Supply::Failed(retry) => retry,
                _ => Retry::new(now),
            };
            let wait = retry.failed(now);
            log::warn!(
                "controller power-up failed; next try in {} ms",
                wait.as_millis()
            );
            self.supply = Supply::Failed(retry);
            return Err(e);
        }
        Ok(t.elapsed())
    }

    /// After a failed power-up, tries again once the backoff has passed. Says whether the
    /// controller is up and initialised now, which is false while it waits to try again.
    #[expect(dead_code, reason = "nothing powers the controller down yet")]
    pub fn retry_power_up(&mut self) -> bool {
        match self.supply {
            Supply::Up => true,
            Supply::Off => false,
            Supply::Failed(retry) if retry.ready(Instant::now()) => match self.power_up() {
                Ok(took) => {
                    log::info!("controller powered up again, {} ms", took.as_millis());
                    true
                }
                Err(e) => {
                    log::error!("controller power-up failed: {e:?}");
                    false
                }
            },
            Supply::Failed(_) => false,
        }
    }

    fn try_power_up(&mut self) -> anyhow::Result<()> {
        // Parked before the rails are cut, so a retry never cycles them with chip select and
        // reset high or the ready pull-up on. Chip select and reset stay low until `init`, and
        // the pull-up waits for the rails, so that it does not feed the controller while it is
        // unpowered.
        board::park(&mut self.board.panel)?;
        self.board.power.cycle()?;
        board::unpark(&mut self.board.panel)?;
        let info = self.board.panel.init(board::VCOM_MV, self.declared)?;
        self.running = None;
        self.sent = None;
        self.stream_failed = false;
        self.supply = Supply::Up;
        log::debug!(
            "controller up: {}x{}, firmware {}, waveform {}",
            info.width,
            info.height,
            info.firmware.as_str(),
            info.waveform.as_str()
        );
        Ok(())
    }

    /// Fails unless the controller is initialised. After a failed power-up it tries again once
    /// the backoff has passed. When that works, the command that asked still fails, once, with
    /// `PoweredUp`: the caller's recovery, which sends the whole screen to the controller's
    /// empty memory and starts the waveform tables from the real one (the runner's `refresh`),
    /// must run before anything else is sent, and the next command finds the controller up
    /// with nothing left over. A failed power-up returns its own error, which is a hardware
    /// failure.
    fn ensure_up(&mut self) -> anyhow::Result<()> {
        match self.supply {
            Supply::Up => Ok(()),
            Supply::Off => anyhow::bail!("the controller is off"),
            Supply::Failed(retry) if retry.ready(Instant::now()) => {
                self.power_up()?;
                Err(PoweredUp.into())
            }
            Supply::Failed(_) => anyhow::bail!("the controller is not up; waiting to try again"),
        }
    }

    /// Takes the running waveform, as ended now. Once per waveform, so one line each.
    fn end(&mut self) -> Option<Shown> {
        let (at, what, area, sent) = self.running.take()?;
        Some(Shown {
            what,
            area,
            ms: at.elapsed().as_millis(),
            sent,
        })
    }

    /// Clears the whole panel to white with the INIT waveform.
    pub fn clear(&mut self) -> anyhow::Result<()> {
        self.ensure_up()?;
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
        log::debug!(
            "INIT {}x{} at ({}, {}): draw {} ms",
            screen.w,
            screen.h,
            screen.x,
            screen.y,
            t.elapsed().as_millis()
        );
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

    /// Fails while the controller is not up, and once after a failed stream, before the next
    /// command goes out: the controller may be mid-load, and the caller's recovery (a refresh)
    /// must run first.
    fn check_stream(&mut self) -> anyhow::Result<()> {
        self.ensure_up()?;
        if std::mem::take(&mut self.stream_failed) {
            anyhow::bail!("a stream failed and may have left the controller mid-load");
        }
        Ok(())
    }

    /// Loads the area out of `levels`, packed as a frame's over `source`. Fails while the
    /// controller is not up (`ensure_up`); the callers that stream first have checked already.
    pub fn load_run(&mut self, area: Rect, source: Rect, levels: &[u16]) -> anyhow::Result<()> {
        self.ensure_up()?;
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

    /// Reads the area of the image memory back, a row at a time; see `it8951::It8951::read_area`.
    #[cfg(feature = "clock")]
    pub fn read_area(
        &mut self,
        area: Rect,
        row: impl FnMut(&[u16]) -> anyhow::Result<()>,
    ) -> anyhow::Result<()> {
        self.ensure_up()?;
        let read = self.board.panel.read_area(self::area(area), row);
        read.map_err(|e| match e {
            it8951::ReadError::Driver(e) => e.into(),
            it8951::ReadError::Row(e) => e,
        })
    }

    /// Sets the clock of the next loads' pixels.
    #[cfg(feature = "clock")]
    pub fn set_load_clock(&mut self, hz: u32) -> anyhow::Result<()> {
        self.board.panel.bus().set_load_clock(hz)
    }

    /// Waits for the waveform and returns it, to be logged by the caller.
    pub fn wait_quiet(&mut self) -> anyhow::Result<Option<Shown>> {
        self.ensure_up()?;
        self.board.panel.wait()?;
        Ok(self.end())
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

    /// Not busy while the controller is not up, because nothing runs on it: that is no proof
    /// that an update shown before it went down has finished (see `render::Controller::busy`).
    fn busy(&mut self) -> bool {
        if !matches!(self.supply, Supply::Up) {
            return false;
        }
        // An error looks busy, so no command goes out on a line that failed.
        let busy = match self.board.panel.busy() {
            Ok(busy) => {
                if let Some(n) = self.ready_failing.recovered() {
                    log::info!("ready line: working again after {n} failures");
                }
                busy
            }
            Err(e) => {
                match self.ready_failing.failed(Instant::now()) {
                    Some(Note::First) => log::error!("ready line: {e:?}"),
                    Some(still) => {
                        log::error!("ready line: still failing, {still}");
                    }
                    None => {}
                }
                true
            }
        };
        // The waveform ended by the time it was asked, so its time is an upper bound: it
        // includes the loop's polling slack.
        if !busy && let Some(shown) = self.end() {
            log::debug!("{shown}");
        }
        busy
    }

    fn wait(&mut self) -> anyhow::Result<()> {
        self.check_stream()?;
        if let Some(shown) = self.wait_quiet()? {
            log::debug!("{shown}");
        }
        Ok(())
    }

    /// An update's load: no line of its own, its time goes into the line of the waveform that
    /// shows the area next (nothing comes between the scheduler's load and its shows).
    fn load(&mut self, area: Rect, source: Rect, words: &[u16]) -> anyhow::Result<()> {
        self.check_stream()?;
        let t = Instant::now();
        self.load_run(area, source, words)?;
        self.sent = Some((area, t.elapsed().as_millis()));
        Ok(())
    }

    /// A control's look, loaded ahead of its press or release or for it: a waveform comes
    /// later, if at all, so the load has its line.
    fn load_look(&mut self, area: Rect, source: Rect, words: &[u16]) -> anyhow::Result<()> {
        self.check_stream()?;
        let t = Instant::now();
        self.load_run(area, source, words)?;
        let Rect { x, y, w, h } = area;
        log::debug!(
            "preload look {w}x{h} at ({x}, {y}): send {} ms",
            t.elapsed().as_millis()
        );
        Ok(())
    }

    fn stream<R>(&mut self, draw: impl FnOnce(&mut dyn FnMut(&[u16], u16)) -> R) -> (R, bool) {
        if render::Controller::busy(self) || !matches!(self.supply, Supply::Up) || !wire::usable() {
            return (draw(&mut |_, _| {}), false);
        }
        let (panel, mut feed) = (&mut self.board.panel, Feed::Idle);
        let drawn = draw(&mut |frame, ready| {
            feed.rows(panel, frame, ready);
        });
        feed.abandon(panel);
        let done = matches!(feed, Feed::Done);
        self.stream_failed |= matches!(feed, Feed::Failed);
        (drawn, done)
    }

    fn show(&mut self, area: Rect, waveform: Waveform) -> anyhow::Result<()> {
        self.check_stream()?;
        debug_assert!(self.running.is_none(), "a waveform is still running");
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
        let sent = self
            .sent
            .take()
            .filter(|(a, _)| *a == area)
            .map(|(_, ms)| ms);
        self.running = Some((Instant::now(), name, area, sent));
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
