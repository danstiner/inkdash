//! The bench build: the shared cases, then the device's own, in lines scripts/bench.sh reads.

use std::time::{Duration, Instant};

use anyhow::Context;
use esp_idf_svc::hal::cpu::Core;
use esp_idf_svc::hal::task::get_idle_task;
use esp_idf_svc::hal::task::watchdog::{TWDTConfig as Config, TWDTDriver};
use esp_idf_svc::sys;
use render::{Controller, E1003, Frame, Pipeline, Rect, Waveform, Zones, send};
use slint::ComponentHandle;
use ui::Gallery;

use crate::board::Board;
use crate::device::Device;
use crate::heap;
use crate::touch::Touch;

/// Runs of each shared case, after one unmeasured.
const PURE_RUNS: u32 = 5;
/// Runs of each part of a load.
const LOAD_RUNS: u32 = 3;
/// Times round the gallery.
const ROUNDS: usize = 2;

/// Runs every case, then puts the gallery's first page back on the panel.
pub fn run(board: &mut Board, touch: &mut Touch, declared: u16) -> anyhow::Result<()> {
    let _watchdog = unwatch_idle_tasks(board)?;
    log::info!(
        "bench [setup]: {declared} C declared, {PURE_RUNS} runs of each pure case, {LOAD_RUNS} of each load"
    );
    pure_cases();
    let zones = Zones::default();
    let first = Gallery::default();

    // The UI and the frames it keeps come after the shared cases, which need the memory.
    let mut pipe = Pipeline::new(E1003, ui::INK_BLEED, move || {
        let app = ui::app();
        first.apply(&app);
        app.show().expect("the window shows");
        app
    });
    let update = pipe.first(&zones);
    let mut dev = Device::new(board, touch, declared);
    dev.clear()?;
    send(&mut dev, &update)?;
    drop(update);
    log_hash(first.name(), pipe.shown());
    heap::log("bench device cases");

    loads(&mut dev, pipe.shown())?;
    turns(&mut pipe, &mut dev, &zones)?;
    at_rest();

    send(&mut dev, &pipe.first(&zones))?;
    log::info!("bench: done");
    Ok(())
}

/// The cases keep a core busy for seconds; a starved idle task would trip the task watchdog,
/// whose report is a long write to the log inside a timed run. The driver, kept for the run,
/// leaves the idle tasks off it.
fn unwatch_idle_tasks(board: &mut Board) -> anyhow::Result<TWDTDriver<'static>> {
    let twdt = board
        .twdt
        .take()
        .context("the watchdog was taken already")?;
    let config = Config {
        subscribed_idle_tasks: Default::default(),
        ..Default::default()
    };
    Ok(TWDTDriver::new(twdt, &config)?)
}

fn pure_cases() {
    heap::log("bench pure cases");
    let mut samples = Vec::new();
    cores("pure", || {
        bench::pure(PURE_RUNS, &mut |sample| samples.push(sample));
    });
    for sample in samples {
        log::info!("{sample}");
    }
}

/// The areas `loads` times: the whole screen, and the sizes M2's pictures and bands load.
const LOADS: [Rect; 3] = [
    Rect::new(0, 0, 1872, 1404),
    Rect::new(100, 300, 736, 828),
    Rect::new(32, 540, 1808, 324),
];

/// Times a load of each size in its parts, from the levels the panel shows.
///
/// `pack` is the bus that drops what it is sent; `wire` the real bus with nothing between
/// the chunks; `touch` the real bus with a touch read after each, as the firmware loads. The
/// CPU packs a chunk, then spins in the SPI driver until the bus has taken it, so the time
/// in the driver beyond packing is `wire` less `pack`.
fn loads(dev: &mut Device, shown: &Frame) -> anyhow::Result<()> {
    for area in LOADS {
        let levels = shown.area(area);
        let (mut chip, _) = bench::null_chip();
        let chip_area = it8951::Area {
            x: area.x,
            y: area.y,
            w: area.w,
            h: area.h,
        };
        let pack = bench::measure("pack", "px", levels.len() as u64, LOAD_RUNS, || {
            chip.load(chip_area, &levels, || {})
                .expect("the null bus takes the load");
        });
        let wire = cores(&format!("load {}x{}", area.w, area.h), || {
            bench::measure("wire", "px", levels.len() as u64, LOAD_RUNS, || {
                dev.load_run(area, &levels, false).expect("the panel loads");
            })
        });
        let touch = bench::measure("touch", "px", levels.len() as u64, LOAD_RUNS, || {
            dev.load_run(area, &levels, true).expect("the panel loads");
        });
        let (pack, wire, touch) = (pack.median_us, wire.median_us, touch.median_us);
        log::info!(
            "load [{}x{}]: pack {} ms, wire {} ms (spi wait {} ms), touch {} ms, \
             median of {LOAD_RUNS}",
            area.w,
            area.h,
            pack / 1000,
            wire / 1000,
            wire.saturating_sub(pack) / 1000,
            touch / 1000,
        );
    }
    Ok(())
}

/// A page change: from the call to `advance` to the last wait. `draw` is `advance`, `load` is
/// the loads and `show` the rest: waveforms, waits and table switches.
fn turns(pipe: &mut Pipeline<ui::App>, dev: &mut Device, zones: &Zones) -> anyhow::Result<()> {
    let mut page = Gallery::default();
    for _ in 0..ROUNDS * ui::views().len() {
        let from = page.name();
        page.next();
        let walks = pipe.draws();
        let mut loaded = Duration::ZERO;
        let mut waits = Vec::new();
        let (updates, draw, total) = cores(&format!("turn {}", page.name()), || {
            let t = Instant::now();
            let updates = pipe.advance(|app| page.apply(app), zones);
            let draw = t.elapsed();
            let mut timed = Timed {
                dev: &mut *dev,
                loaded: &mut loaded,
                waits: &mut waits,
            };
            for update in &updates {
                send(&mut timed, update).expect("the panel takes the update");
            }
            (updates, draw, t.elapsed())
        });
        for line in waits {
            log::info!("{line}");
        }
        log::info!(
            "turn [{from} -> {}]: draw {} ms, load {} ms, show {} ms, total {} ms \
             ({}, {} updates, {} walks)",
            page.name(),
            draw.as_millis(),
            loaded.as_millis(),
            (total - draw - loaded).as_millis(),
            total.as_millis(),
            if updates.iter().any(|u| u.area == E1003.screen()) {
                "whole"
            } else {
                "diff"
            },
            updates.len(),
            pipe.draws() - walks,
        );
        log_hash(page.name(), pipe.shown());
        dev.settle();
    }
    Ok(())
}

/// How busy the cores are with nothing to do.
fn at_rest() {
    cores("rest", || std::thread::sleep(Duration::from_secs(2)));
}

/// The pixel hash of the frame shown, in the form `desktop hashes` prints, and its bands.
fn log_hash(name: &str, frame: &Frame) {
    log::info!("hash [{name}]: {:08x}", frame.hash());
    let bands: Vec<String> = frame
        .band_hashes(108)
        .iter()
        .map(|h| format!("{h:08x}"))
        .collect();
    log::info!("bands [{name}]: {}", bands.join(" "));
}

/// A controller that adds up the time its loads take and keeps its log lines for after the turn.
struct Timed<'a, 'b> {
    dev: &'a mut Device<'b>,
    loaded: &'a mut Duration,
    waits: &'a mut Vec<String>,
}

impl Controller for Timed<'_, '_> {
    type Error = anyhow::Error;

    fn now(&self) -> Duration {
        self.dev.now()
    }

    fn busy(&mut self) -> bool {
        self.dev.busy()
    }

    fn wait(&mut self) -> anyhow::Result<()> {
        self.waits.extend(self.dev.wait_quiet()?);
        Ok(())
    }

    fn load(&mut self, area: Rect, levels: &[u8]) -> anyhow::Result<()> {
        let t = Instant::now();
        let loaded = self.dev.load_run(area, levels, true);
        *self.loaded += t.elapsed();
        loaded
    }

    fn show(&mut self, area: Rect, waveform: Waveform) -> anyhow::Result<()> {
        self.dev.show(area, waveform)
    }

    fn fast_table(&mut self, on: bool) -> anyhow::Result<()> {
        self.dev.fast_table(on)
    }
}

/// Runs `f` and logs how busy each core was meanwhile: the time it did not run its idle task,
/// from FreeRTOS's run-time statistics.
fn cores<R>(phase: &str, f: impl FnOnce() -> R) -> R {
    let before = idle_times();
    let out = f();
    let after = idle_times();
    match (before, after) {
        (Some(a), Some(b)) => {
            let span = b.total.wrapping_sub(a.total).max(1);
            let busy = |i: usize| {
                100u64.saturating_sub(
                    u64::from(b.idle[i].wrapping_sub(a.idle[i])) * 100 / u64::from(span),
                )
            };
            log::info!(
                "cores [{phase}]: core0 {} % busy, core1 {} % busy, over {} ms",
                busy(0),
                busy(1),
                span / 1000
            );
        }
        _ => log::warn!("cores [{phase}]: no idle task found"),
    }
    out
}

struct IdleTimes {
    /// Microseconds each core's idle task has run.
    idle: [u32; 2],
    /// The run-time counter, in microseconds.
    total: u32,
}

fn idle_times() -> Option<IdleTimes> {
    // SAFETY: uxTaskGetNumberOfTasks only reads a counter.
    let room = unsafe { sys::uxTaskGetNumberOfTasks() } as usize + 8;
    // SAFETY: TaskStatus_t is plain data, valid when zeroed.
    let mut tasks: Vec<sys::TaskStatus_t> = vec![unsafe { std::mem::zeroed() }; room];
    let mut total = 0;
    // SAFETY: `tasks` has room for `room` entries, which it fills.
    let found =
        unsafe { sys::uxTaskGetSystemState(tasks.as_mut_ptr(), room as _, &mut total) } as usize;
    let mut idle = [None; 2];
    for task in &tasks[..found] {
        for (slot, core) in idle.iter_mut().zip([Core::Core0, Core::Core1]) {
            if task.xHandle == get_idle_task(core) {
                *slot = Some(task.ulRunTimeCounter);
            }
        }
    }
    Some(IdleTimes {
        idle: [idle[0]?, idle[1]?],
        total,
    })
}
