//! The bench build: the shared cases, then the device's own, in lines scripts/bench.sh reads.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use anyhow::Context;
use esp_idf_svc::hal::cpu::Core;
use esp_idf_svc::hal::task::get_idle_task;
use esp_idf_svc::hal::task::watchdog::{TWDTConfig as Config, TWDTDriver};
#[cfg(feature = "sweep")]
use esp_idf_svc::nvs::{EspDefaultNvsPartition, EspNvs};
use esp_idf_svc::sys;
use render::{
    Controller, E1003, Event, Frame, Pipeline, Rect, Runner, Waveform, Zones, send, send_loaded,
};
use slint::{ComponentHandle, Model};
use ui::dashboard::Sample;
use ui::gallery::Gallery;

use crate::alloc;
use crate::board::Board;
use crate::device::Device;
use crate::heap;
use crate::io::Io;

/// Runs of each shared case, after one unmeasured.
const PURE_RUNS: u32 = 3;
/// Runs of each part of a load.
const LOAD_RUNS: u32 = 3;
/// Page turns: once round the gallery, then the first turn again, warm.
fn turn_count() -> usize {
    ui::gallery::views().len() + 1
}
/// The PSRAM thresholds the sweep tries, one to a boot, the one that ran out of internal RAM
/// in M2 last.
#[cfg(feature = "sweep")]
const THRESHOLDS: [usize; 5] = [0, 256, 1024, 4096, 16384];
/// The NVS key, in namespace `bench`, of the threshold the next boot tries.
#[cfg(feature = "sweep")]
const NEXT: &str = "sweep";
/// The NVS key, in namespace `bench`, of the run that index belongs to.
#[cfg(feature = "sweep")]
const RUN: &str = "run";
/// This run's id, set by scripts/bench.sh when it builds; 0 when the build was not.
#[cfg(feature = "sweep")]
const THIS_RUN: u64 = match option_env!("BENCH_RUN") {
    Some(s) => parse_run(s),
    None => 0,
};
/// The threshold this boot measures; unset when the cases run.
#[cfg(feature = "sweep")]
static THRESHOLD: std::sync::OnceLock<usize> = std::sync::OnceLock::new();

/// Reads a decimal run id; anything else is 0.
#[cfg(feature = "sweep")]
const fn parse_run(s: &str) -> u64 {
    let bytes = s.as_bytes();
    let mut n = 0u64;
    let mut i = 0;
    while i < bytes.len() {
        let d = bytes[i];
        if !d.is_ascii_digit() {
            return 0;
        }
        n = match n.checked_mul(10) {
            Some(m) => match m.checked_add((d - b'0') as u64) {
                Some(m) => m,
                None => return 0,
            },
            None => return 0,
        };
        i += 1;
    }
    n
}

/// Picks this boot's threshold and sets it, before anything else allocates: the index kept in
/// NVS is stepped first, so a boot that crashes is followed by the next threshold. An index
/// left by another run, or a missing or unreadable key, starts again at 0. After the last
/// threshold the keys go and the cases run with the threshold the firmware is built with. A
/// threshold's boot sets the run flag, so any reset in it leads to the next threshold.
#[cfg(feature = "sweep")]
pub fn begin_sweep() -> anyhow::Result<()> {
    // Opening NVS allocates a little before the threshold is set; that cannot be avoided,
    // because the index has to be read first.
    let nvs = EspNvs::new(EspDefaultNvsPartition::take()?, "bench", true)?;
    let same_run = nvs.get_u64(RUN).ok().flatten() == Some(THIS_RUN);
    let next = if same_run {
        nvs.get_u32(NEXT).ok().flatten().unwrap_or(0) as usize
    } else {
        0
    };
    let Some(&limit) = THRESHOLDS.get(next) else {
        nvs.remove(NEXT)?;
        nvs.remove(RUN)?;
        log::info!("sweep: every threshold has run; the cases follow");
        return Ok(());
    };
    if !same_run {
        nvs.set_u64(RUN, THIS_RUN)?;
    }
    nvs.set_u32(NEXT, next as u32 + 1)?;
    // SAFETY: the call only sets the size below which malloc prefers internal RAM.
    unsafe { sys::heap_caps_malloc_extmem_enable(limit) };
    let _ = THRESHOLD.set(limit);
    crate::bench_boot::sweep_began();
    log::info!("sweep [{limit}]: running");
    Ok(())
}

/// The clock the profile timers read: the microsecond timer, which is cheaper than `Instant`.
#[cfg(feature = "profile")]
static CLOCK: std::sync::OnceLock<esp_idf_svc::timer::EspTimerService<esp_idf_svc::timer::Task>> =
    std::sync::OnceLock::new();

/// Runs every case, then puts the gallery's first page back on the panel.
pub fn run(board: &mut Board, io: &Io, declared: u16) -> anyhow::Result<()> {
    let _watchdog = unwatch_idle_tasks(board)?;
    #[cfg(feature = "profile")]
    {
        let timer = esp_idf_svc::timer::EspTimerService::new()?;
        profile::set_clock(|| CLOCK.get().map_or(0, |t| t.now().as_nanos() as u64));
        let _ = CLOCK.set(timer);
    }
    #[cfg(feature = "sweep")]
    if let Some(&limit) = THRESHOLD.get() {
        if let Err(e) = sweep_draws(limit) {
            log::error!("sweep [{limit}]: failed: {e:?}");
        }
        // The next boot takes the next threshold: the run flag is set since the entry.
        esp_idf_svc::hal::delay::FreeRtos::delay_ms(200);
        crate::net::restart();
    }
    log::info!(
        "bench [setup]: {declared} C declared, {PURE_RUNS} runs of each pure case, {LOAD_RUNS} of each load"
    );
    // The clock test's one buffer, a band of words, made before the cases break up PSRAM.
    #[cfg(feature = "clock")]
    let mut band = vec![0u16; BAND.words() * usize::from(BAND.h)];
    heap::window();
    alloc::reset();
    pure_cases();
    alloc::mark("pure cases");
    // The threads of the cold draws exist only here, so this phase's heap line is logged as the
    // bench's own and does not count toward the budget's floors.
    draw_cases()?;
    alloc::log_allocs("draw cases");
    log::info!("{}", heap::phase_text("draw cases"));
    alloc::reset();
    // The runner's phases come first, so its first draw is the cold one.
    runner_phases(board, io, declared)?;
    alloc::reset();
    let zones = Zones::default();
    let (mut pipe, mut sample) = first_page();
    let mut dev = Device::new(board, io, declared);
    dev.clear()?;
    {
        let first = pipe.first(&zones);
        send(&mut dev, &first, pipe.shown())?;
    }
    log_hash(Gallery::default().name(), pipe.shown());
    alloc::mark("pipeline first draw");

    loads(&mut dev, pipe.shown())?;
    alloc::mark("loads");
    turns(&mut pipe, &mut sample, &mut dev)?;
    at_rest();
    stack("slint thread");
    #[cfg(feature = "clock")]
    clock_test(&mut dev, pipe.shown(), &mut band).inspect_err(|e| log::error!("failed: {e:?}"))?;

    {
        let first = pipe.first(&zones);
        send(&mut dev, &first, pipe.shown())?;
    }
    pipe.next().hide()?;
    drop(pipe);
    // Slint's cases come last: they leave the heap too broken up for another pipeline, and
    // each holds its own frames, so no pipeline may be alive while they run.
    alloc::reset();
    slint_cases();
    // These cases hold frames of their own, so this phase's heap line is logged as the
    // bench's own and does not count toward the budget's floors.
    alloc::log_allocs("slint cases");
    log::info!("{}", heap::phase_text("slint cases"));
    log::info!("done");
    Ok(())
}

/// The UI and the frames it keeps, on the gallery's first page, and the sample its dashboard
/// shows. They come after the shared cases, which need the memory.
fn first_page() -> (Pipeline<ui::App>, Sample) {
    let first = Gallery::default();
    let mut sample = None;
    let pipe = Pipeline::new(E1003, ui::INK_BLEED, || {
        let app = ui::app();
        first.apply_with(&app, sample.insert(Sample::new(&app)));
        app.show().expect("the window shows");
        app
    });
    pipe.set_painter(ui::weather_plots::painter(pipe.next()));
    (pipe, sample.expect("the first page was made"))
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
    heap::report("bench pure cases");
    let mut samples = Vec::new();
    cores("pure", || {
        bench::pure(PURE_RUNS, &mut |sample| samples.push(sample));
    });
    for sample in samples {
        log::info!("{sample}");
    }
}

/// The stack of a cold draw's thread, internal like the Slint thread's. The cold draws come
/// first, when internal RAM still has a block this big in one piece; a page drawn for the
/// first time on a new thread goes deeper than one drawn after the caches are warm. With the
/// 32 KB instruction cache and the network code linked in, internal RAM has no block much over
/// 76 KB here, and the deepest cold draw measured takes about 66 KB.
const COLD_STACK: usize = 72 * 1024;

/// The cold draws of every page, each on a thread of its own, and the warm ones, here on this
/// thread, which has the fonts. They come before the cases that break the heap up, because a
/// cold draw's thread needs a whole stack of internal RAM in one piece.
fn draw_cases() -> anyhow::Result<()> {
    heap::report("bench draw cases");
    let mut samples = Vec::new();
    let mut counts = Vec::new();
    let ran = cores("draws", || {
        bench::draws_of_pages(
            PURE_RUNS,
            COLD_STACK,
            || crate::fonts::install().map(drop),
            note_cold_stack,
            &mut |sample| samples.push(sample),
            &mut |line| counts.push(line),
        )
    });
    for sample in samples {
        log::info!("{sample}");
    }
    for line in counts {
        log::info!("{line}");
    }
    heap::report("draw cases done");
    let used = COLD_USED.load(Ordering::Relaxed);
    log::info!(
        "stack: cold draw thread, {COLD_STACK} bytes, worst high-water {used} bytes used, {} free",
        COLD_STACK.saturating_sub(used)
    );
    let waits = ran.context("a cold draw's thread did not spawn")?;
    log::info!("spawn retries: {waits} waits of 10 ms");
    Ok(())
}

/// The shared cases that need Slint, on this thread: a small change and a page's looks. The
/// count lines carry the work behind each case.
fn slint_cases() {
    heap::report("bench slint cases");
    let mut samples = Vec::new();
    let mut counts = Vec::new();
    cores("slint", || {
        bench::slint(PURE_RUNS, &mut |sample| samples.push(sample), &mut |line| {
            counts.push(line);
            heap_after_case();
        })
    });
    for sample in samples {
        log::info!("{sample}");
    }
    for line in counts {
        log::info!("{line}");
    }
    heap::report("slint cases done");
    stack("slint thread, after the slint cases");
}

/// The most of its stack any cold draw's thread has used.
static COLD_USED: AtomicUsize = AtomicUsize::new(0);

/// Runs at the end of a cold draw, on its thread: keeps the worst stack use.
fn note_cold_stack() {
    // SAFETY: a null handle asks for the calling task's own high-water mark.
    let free = unsafe { sys::uxTaskGetStackHighWaterMark(std::ptr::null_mut()) } as usize;
    COLD_USED.fetch_max(COLD_STACK.saturating_sub(free), Ordering::Relaxed);
}

/// The heap after a case's counts, and the largest block PSRAM could still give.
fn heap_after_case() {
    heap::report("slint case");
    // SAFETY: the call only reads allocator counters.
    let big = unsafe { sys::heap_caps_get_largest_free_block(sys::MALLOC_CAP_SPIRAM) };
    log::info!("heap [slint case]: largest psram block {big}");
}

/// A narrow look, as a checkbox's box is: every row is a few words, so the cost of starting a
/// row of a load, which reads from a frame a screen wide, shows most.
const NARROW: Rect = Rect::new(1240, 600, 32, 96);

/// The areas `loads` times: the whole screen, and the narrow look. The other sizes cost the
/// same per pixel as the whole screen.
const LOADS: [Rect; 2] = [Rect::new(0, 0, 1872, 1404), NARROW];

/// Times a load of each size in its parts, read straight out of the frame the panel shows.
///
/// `pack` is the bus that drops what it is sent; `wire` the real bus, as the firmware loads:
/// the I/O thread reads touch, so `touch` is 0. The CPU copies a chunk out of the packed
/// levels, then spins in the SPI driver until the bus has taken it, so the time in the driver
/// beyond the copy is `wire` less `pack`.
fn loads(dev: &mut Device, shown: &Frame) -> anyhow::Result<()> {
    for area in LOADS {
        let (levels, screen) = (&shown.levels, E1003.screen());
        let px = u64::from(area.w) * u64::from(area.h);
        let (mut chip, _) = bench::null_chip();
        let chip_area = it8951::Area {
            x: area.x,
            y: area.y,
            w: area.w,
            h: area.h,
        };
        let screen_area = it8951::Area {
            x: screen.x,
            y: screen.y,
            w: screen.w,
            h: screen.h,
        };
        let pack = bench::measure("pack", "px", px, LOAD_RUNS, || {
            chip.load_from(chip_area, screen_area, levels, || {})
                .expect("the null bus takes the load");
        });
        let look = area == NARROW;
        let wire = cores(&format!("load {}x{}", area.w, area.h), || {
            bench::measure(
                if look { "load/narrow" } else { "wire" },
                "px",
                px,
                LOAD_RUNS,
                || {
                    dev.load_run(area, screen, levels).expect("the panel loads");
                },
            )
        });
        if look {
            log::info!("{wire}");
        }
        let (pack, wire) = (pack.median_us, wire.median_us);
        log::info!(
            "load [{}x{}]: pack {} ms, wire {} ms (spi wait {} ms), touch 0 ms, \
             median of {LOAD_RUNS}",
            area.w,
            area.h,
            pack / 1000,
            wire / 1000,
            wire.saturating_sub(pack) / 1000,
        );
    }
    Ok(())
}

#[cfg(feature = "clock")]
/// The clocks the SPI divider gives from the 80 MHz source up to 40 MHz, in Hz, and the 10 MHz
/// base they are compared with.
const CLOCKS: [u32; 7] = [
    10_000_000, 11_428_571, 13_333_333, 16_000_000, 20_000_000, 26_666_667, 40_000_000,
];
#[cfg(feature = "clock")]
/// Loads of each pattern at each clock, whole screen and band by turns.
const CLOCK_LOADS: u32 = 20;
#[cfg(feature = "clock")]
const BAND: Rect = Rect::new(32, 540, 1808, 324);

#[cfg(feature = "clock")]
/// The clock steps. Whatever happens, the load clock is put back.
fn clock_test(dev: &mut Device, shown: &Frame, band: &mut [u16]) -> anyhow::Result<()> {
    let steps = clock_steps(dev, shown, band);
    let restored = dev.set_load_clock(crate::board::LOAD_HZ);
    steps.and(restored)
}

#[cfg(feature = "clock")]
/// Loads three patterns at each clock the SPI divider gives, whole screen and band by turns,
/// and compares each read-back (at 10 MHz) with the one taken after the same load at 10 MHz.
fn clock_steps(dev: &mut Device, shown: &Frame, band: &mut [u16]) -> anyhow::Result<()> {
    let screen = E1003.screen();
    let names = ["nibbles", "page", "noise"];
    let mut reference = Vec::with_capacity(names.len());
    dev.set_load_clock(CLOCKS[0])?;
    for name in names {
        let whole = load_and_read(dev, name, screen, shown, band)?.0;
        let b = load_and_read(dev, name, BAND, shown, band)?.0;
        log::info!("clock [ref {name}]: whole {whole:016x}, band {b:016x}");
        reference.push((whole, b));
    }
    for hz in CLOCKS {
        dev.set_load_clock(hz)?;
        let (mut clean, mut loads) = (0, 0);
        let mut whole_ms = Vec::with_capacity(names.len() * CLOCK_LOADS as usize / 2);
        for (name, &(want_whole, want_band)) in names.iter().zip(&reference) {
            for i in 0..CLOCK_LOADS {
                let (area, want) = if i % 2 == 0 {
                    (screen, want_whole)
                } else {
                    (BAND, want_band)
                };
                loads += 1;
                match load_and_read(dev, name, area, shown, band) {
                    Ok((got, took)) => {
                        clean += u32::from(got == want);
                        if i % 2 == 0 {
                            whole_ms.push(took.as_millis());
                        }
                    }
                    Err(e) => log::warn!("clock [{hz}]: {e:?}"),
                }
            }
        }
        whole_ms.sort_unstable();
        log::info!(
            "clock [{:.1}]: {clean} of {loads} clean, load {} ms",
            f64::from(hz) / 1e6,
            whole_ms.get(whole_ms.len() / 2).copied().unwrap_or(0)
        );
    }
    Ok(())
}

#[cfg(feature = "clock")]
/// Loads the pattern into the area and reads its rows back: their hash, and how long the load
/// took.
fn load_and_read(
    dev: &mut Device,
    name: &str,
    area: Rect,
    shown: &Frame,
    band: &mut [u16],
) -> anyhow::Result<(u64, Duration)> {
    let took = load_pattern(dev, name, area, shown, band)?;
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    dev.read_area(area, |row| {
        for w in row {
            hash = (hash ^ u64::from(*w)).wrapping_mul(0x0000_0100_0000_01b3);
        }
        Ok(())
    })?;
    Ok((hash, took))
}

#[cfg(feature = "clock")]
/// Loads the pattern into the area and says how long the loads took. The page loads from the
/// shown frame. Any other pattern is made in `band` and loaded from it, in strips of as many
/// full rows as `band` holds.
fn load_pattern(
    dev: &mut Device,
    name: &str,
    area: Rect,
    shown: &Frame,
    band: &mut [u16],
) -> anyhow::Result<Duration> {
    if name == "page" {
        let t = Instant::now();
        dev.load_run(area, E1003.screen(), &shown.levels)?;
        return Ok(t.elapsed());
    }
    let mut took = Duration::ZERO;
    let rows = band.len() / area.words();
    for (part, y) in (area.y..area.bottom()).step_by(rows).enumerate() {
        let strip = Rect::new(area.x, y, area.w, (area.bottom() - y).min(rows as u16));
        let words = &mut band[..strip.words() * usize::from(strip.h)];
        fill_pattern(name, part as u32, words);
        let t = Instant::now();
        dev.load_run(strip, strip, words)?;
        took += t.elapsed();
    }
    Ok(took)
}

#[cfg(feature = "clock")]
/// Fills `out` with a pattern: alternating nibbles, or noise from a fixed seed. `part` numbers
/// the strips of one area, so their noise differs.
fn fill_pattern(name: &str, part: u32, out: &mut [u16]) {
    if name == "nibbles" {
        out.fill(0xF0F0);
        return;
    }
    let mut x = 0x2545_F491u32 ^ out.len() as u32 ^ part.wrapping_mul(0x9E37_79B9);
    for word in out {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        *word = (x >> 8) as u16;
    }
}

/// A page change: from the call to `redraw` to the last wait. `draw` is `redraw`, with the load
/// that goes out while it draws (`streamed`), `load` is what loads came after it, and `show` the
/// rest: waveforms, waits and table switches.
fn turns(
    pipe: &mut Pipeline<ui::App>,
    sample: &mut Sample,
    dev: &mut Device,
) -> anyhow::Result<()> {
    let mut page = Gallery::default();
    for turn in 0..turn_count() {
        let from = page.name();
        page.next();
        let walks = pipe.draws();
        let mut loaded = Duration::ZERO;
        let mut waits = Vec::new();
        alloc::reset();
        let (updates, streamed, draw, total) = cores(&format!("turn {}", page.name()), || {
            #[cfg(feature = "profile")]
            profile::start();
            let t = Instant::now();
            let mut timed = Timed {
                dev: &mut *dev,
                loaded: &mut loaded,
                waits: &mut waits,
            };
            // The page is drawn as the product draws a turn: its change first, then the cuts the
            // changed app asks for.
            page.apply_with(pipe.next(), sample);
            let cut = ui::cuts(pipe.next());
            let zones = Zones {
                pictures: &[],
                cut: &cut,
            };
            let (updates, streamed) = timed.stream(|rows| pipe.redraw_with(|_| {}, &zones, rows));
            let draw = t.elapsed();
            #[cfg(feature = "profile")]
            log_split(page.name(), draw, &profile::stop());
            for update in &updates {
                let loaded = streamed && update.area == E1003.screen();
                send_loaded(&mut timed, update, pipe.shown(), loaded)
                    .expect("the panel takes the update");
            }
            (updates, streamed, draw, t.elapsed())
        });
        // Each turn is a phase of its own, so the heap's lowest is each page's. The first turn of
        // the first round is the cold one, and the one that starts the second the warm one.
        let name = page.name();
        match turn {
            0 => alloc::mark("page turn, cold"),
            t if t == ui::gallery::views().len() => alloc::mark("page turn, warm"),
            _ => alloc::mark(&format!("page turn, {name}")),
        }
        for line in waits {
            log::info!("{line}");
        }
        log::info!(
            "turn [{from} -> {}]: draw {} ms, load {} ms, show {} ms, total {} ms \
             ({}{}, {} updates, {} walks)",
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
            if streamed { ", streamed" } else { "" },
            updates.len(),
            pipe.draws() - walks,
        );
        log_hash(page.name(), pipe.shown());
        dev.settle();
    }
    Ok(())
}

/// The parts of a turn's `advance`, in the form of the draws' split lines.
#[cfg(feature = "profile")]
fn log_split(page: &str, draw: Duration, parts: &profile::Report) {
    let names: Vec<String> = profile::PARTS
        .iter()
        .map(|&p| format!("{} {}", p.name(), parts.us(p)))
        .collect();
    log::info!(
        "bench [turn/{page} split]: total {} us: {}, other {} us, {} guards",
        draw.as_micros(),
        names.join(", "),
        (draw.as_micros() as u64).saturating_sub(parts.total_us()),
        parts.guards(),
    );
}

/// How busy the cores are with nothing to do.
fn at_rest() {
    cores("rest", || std::thread::sleep(Duration::from_millis(500)));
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
        let shown = self.dev.wait_quiet()?;
        self.waits.extend(
            shown.map(|s| format!("show [{} {}x{}]: {} ms", s.what, s.area.w, s.area.h, s.ms)),
        );
        Ok(())
    }

    fn load(&mut self, area: Rect, source: Rect, words: &[u16]) -> anyhow::Result<()> {
        let t = Instant::now();
        let loaded = self.dev.load_run(area, source, words);
        *self.loaded += t.elapsed();
        loaded
    }

    fn stream<R>(&mut self, draw: impl FnOnce(&mut dyn FnMut(&[u16], u16)) -> R) -> (R, bool) {
        self.dev.stream(draw)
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

/// How long the press has to ink before the release.
const PRESSED: Duration = Duration::from_secs(2);
/// How long a runner may take to settle.
const SETTLE_STEPS: u32 = 10_000;

/// Steps the runner until the panel shows the component with every control prepared.
fn settle(runner: &mut Runner<ui::App, Device>) -> anyhow::Result<()> {
    for _ in 0..SETTLE_STEPS {
        let step = runner.step()?;
        if runner.settled() {
            return Ok(());
        }
        if !step.sent {
            runner.controller().wait()?;
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    anyhow::bail!("the runner did not settle")
}

/// Steps the runner for `span` and returns how many steps sent a command to the panel: a press
/// is not settled until it lifts, so it cannot wait for that.
fn drive(runner: &mut Runner<ui::App, Device>, span: Duration) -> anyhow::Result<u32> {
    let start = Instant::now();
    let mut sent = 0;
    while start.elapsed() < span {
        let step = runner.step()?;
        sent += u32::from(step.sent);
        if !step.sent {
            runner.controller().wait()?;
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    Ok(sent)
}

/// Steps the runner as the product loop does, with no wait for a waveform's end, until `done`
/// says so of it and of the event its last step gave.
fn steps(
    runner: &mut Runner<ui::App, Device>,
    mut done: impl FnMut(&mut Runner<ui::App, Device>, Option<Event>) -> bool,
) -> anyhow::Result<()> {
    let mut event = None;
    for _ in 0..SETTLE_STEPS {
        if done(runner, event) {
            return Ok(());
        }
        let step = runner.step()?;
        event = step.event;
        if !step.sent {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    anyhow::bail!("the runner did not get there")
}

/// How long the finger of `open_recipe` is down: a tap lifts while its press still inks, and a
/// hold once its release is ready.
const TOUCHES: [(&str, Duration); 2] = [
    ("tap", Duration::from_millis(100)),
    ("hold", Duration::from_millis(400)),
];
/// Opens with each touch.
const OPENS: usize = 3;

/// A touch on a cookbook row that opens the recipe, as the product loop does it: the page is
/// drawn whole when the tap comes out of `step`. Logs the time from the lift to the page's ink.
fn open_recipe(runner: &mut Runner<ui::App, Device>) -> anyhow::Result<()> {
    use ui::View;
    let screen = E1003.screen();
    for (name, held) in TOUCHES {
        let mut inks = Vec::with_capacity(OPENS);
        for _ in 0..OPENS {
            runner.redraw(|app| ui::gallery::show(app, View::CookbookPage));
            settle(runner)?;
            // A row of the list: the frame's buttons come first, the pager's last.
            let controls = ui::controls(runner.next());
            let row = controls.get(controls.len() / 2).context("no row")?.tap;
            let at = raw_for((row.x + row.w / 2, row.y + row.h / 2));
            let now = runner.controller().now();
            runner.report(1, Some(at), now);
            let down = Instant::now();
            steps(runner, |_, _| down.elapsed() >= held)?;
            let now = runner.controller().now();
            runner.report(0, None, now);
            let lifted = Instant::now();
            steps(runner, |_, event| matches!(event, Some(Event::Tap(_))))?;
            runner.redraw(|app| ui::gallery::show(app, View::RecipePage));
            let mut ink = None;
            steps(runner, |runner, _| {
                ink = runner.controller().started(screen);
                ink.is_some()
            })?;
            let ink = ink.context("no ink")?;
            inks.push(ink.saturating_duration_since(lifted).as_micros() as u64);
            settle(runner)?;
        }
        inks.sort_unstable();
        log::info!(
            "bench [open/{name}]: {} us best, {} us median of {OPENS}",
            inks[0],
            inks[OPENS / 2]
        );
    }
    Ok(())
}

/// Writes of the largest frame to the cache, each with a press that arrives as a sector goes
/// in.
const CACHE_RUNS: u32 = 3;
/// The sectors written before the press arrives.
const PRESS_AFTER: u32 = 2;

/// Writes a frame of `RESPONSE_DATA_BYTES` to the flash cache, a sector a step while the
/// runner is idle as the product loop does, and presses at `tap` as one of the first sectors
/// goes in. Logs how long the press took to ink, and how long a sector step took.
fn cache_press(runner: &mut Runner<ui::App, Device>, tap: (u16, u16)) -> anyhow::Result<()> {
    use protocol::cooking::RecipeId;
    use ui::cooking::Page;
    use ui::cooking_pages::Held;

    use crate::live::RESPONSE_DATA_BYTES;

    let Some(mut store) = crate::flash_cache::Store::open() else {
        log::warn!("bench [cache]: no cache opened; not measured");
        return Ok(());
    };
    // An id no recipe has.
    let page = Page::Recipe(RecipeId([0xFF; 16]));
    let frame: Vec<u8> = (0..RESPONSE_DATA_BYTES).map(|i| (i % 251) as u8).collect();
    let (mut inks, mut sectors) = (Vec::new(), Vec::new());
    for run in 0..CACHE_RUNS {
        // An `etag` the cache does not hold: the last boot left the last run's.
        let etag = run + 1;
        let mut sector = || {
            let t = Instant::now();
            let frame = &frame[..];
            let wrote = store.keep([Held { page, etag, frame }].into_iter());
            if wrote {
                sectors.push(t.elapsed().as_micros() as u64);
            }
            wrote
        };
        for _ in 0..PRESS_AFTER {
            anyhow::ensure!(sector(), "the write ended before the press");
        }
        // The press arrives as a sector goes in: it is stamped before the step.
        let at = runner.controller().now();
        anyhow::ensure!(sector(), "the write ended before the press");
        runner.report(1, Some(raw_for(tap)), at);
        drive_idle(runner, PRESSED, &mut sector)?;
        let now = runner.controller().now();
        runner.report(0, None, now);
        while !drive_idle(runner, Duration::from_millis(50), &mut sector)? {}
        let timings = runner.timings();
        let press = timings.first().context("the press left no timing")?;
        inks.push(press.ink.saturating_sub(press.touch).as_micros() as u64);
        let mut back = Vec::with_capacity(RESPONSE_DATA_BYTES);
        store.load(page, &mut back);
        anyhow::ensure!(back == frame, "the frame did not read back");
    }
    for (name, mut us) in [("press_ink", inks), ("sector_step", sectors)] {
        us.sort_unstable();
        log::info!(
            "bench [cache/{name}]: {} us best, {} us median of {} (slowest {} us)",
            us[0],
            us[us.len() / 2],
            us.len(),
            us[us.len() - 1]
        );
    }
    Ok(())
}

/// Like `drive`, with the product loop's idle rule: `work` runs each time the runner is
/// settled with no touch down, until it says it has none left. Says whether the span ended
/// that way, with the runner idle and nothing left to do.
fn drive_idle(
    runner: &mut Runner<ui::App, Device>,
    span: Duration,
    mut work: impl FnMut() -> bool,
) -> anyhow::Result<bool> {
    let start = Instant::now();
    let mut done = false;
    while start.elapsed() < span {
        let step = runner.step()?;
        done = runner.settled() && !runner.touching() && !work();
        if done || !step.sent {
            runner.controller().wait()?;
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    Ok(done)
}

/// The raw touch report that lands on screen pixel `(x, y)`: the inverse of `to_screen`.
fn raw_for((x, y): (u16, u16)) -> (u16, u16) {
    let map = E1003.touch;
    let x = if map.mirror_x { E1003.width - 1 - x } else { x };
    let y = if map.mirror_y {
        E1003.height - 1 - y
    } else {
        y
    };
    if map.swap { (y, x) } else { (x, y) }
}

/// The product loop's own work, on the runner: a page change with its looks, then a press and
/// a release with the tap's change, on the controls page's first control.
fn runner_phases(board: &mut Board, io: &Io, declared: u16) -> anyhow::Result<()> {
    let mut dev = Device::new(board, io, declared);
    dev.clear()?;
    let mut page = Gallery::default();
    let first = page;
    let mut sample = None;
    let make = || {
        let app = ui::app();
        first.apply_with(&app, sample.insert(Sample::new(&app)));
        app.show().expect("the window shows");
        app
    };
    let mut runner = Runner::new(E1003, ui::INK_BLEED, make, ui::controls, ui::cuts, dev)?;
    runner.set_painter(ui::weather_plots::painter(runner.next()));
    let mut sample = sample.expect("the first page was made");
    runner.controller().settle();
    alloc::mark("first draw");

    let mut pressed = None;
    for turn in 0..ui::gallery::views().len() {
        page.next();
        alloc::reset();
        runner.redraw(|app| page.apply_with(app, &mut sample));
        settle(&mut runner)?;
        // The runner takes a page's looks in the steps after the change, so the two are one phase.
        if turn == 0 {
            alloc::mark("page's looks");
        }
        if page.view() != ui::View::Controls {
            continue;
        }
        if let Some(control) = ui::controls(runner.next()).first() {
            pressed = Some(control.tap);
            break;
        }
    }
    let Some(tap) = pressed else {
        log::warn!("allocs: the controls page has no control; no press measured");
        runner.next().hide()?;
        return Ok(());
    };
    let at = (tap.x + tap.w / 2, tap.y + tap.h / 2);
    alloc::reset();
    let now = runner.controller().now();
    runner.report(1, Some(raw_for(at)), now);
    anyhow::ensure!(
        drive(&mut runner, PRESSED)? > 0,
        "the press sent nothing to the panel"
    );
    alloc::mark("press");
    let now = runner.controller().now();
    runner.report(0, None, now);
    settle(&mut runner)?;
    anyhow::ensure!(
        !runner.timings().is_empty(),
        "the release left no press timing"
    );
    alloc::mark("release and tap");
    cache_press(&mut runner, at)?;
    // Its buffers are the bench's own: logged as the draw cases are, out of the floors.
    alloc::log_allocs("cache");
    log::info!("{}", heap::phase_text("cache"));
    alloc::reset();

    // A small change: one touch-sizes target flips, and Slint redraws that target alone.
    runner.change(|app| app.show_touch_sizes());
    settle(&mut runner)?;
    alloc::reset();
    runner.change(|app| app.get_lit().set_row_data(0, true));
    settle(&mut runner)?;
    alloc::mark("small change");
    open_recipe(&mut runner)?;
    alloc::mark("a recipe opened");
    // A shown component lives until its window is hidden.
    runner.next().hide()?;
    Ok(())
}

/// Draws every gallery page, cold then warm, on this boot's threshold, and says how long it
/// took and how low internal RAM and PSRAM went meanwhile.
#[cfg(feature = "sweep")]
fn sweep_draws(limit: usize) -> anyhow::Result<()> {
    let zones = Zones::default();
    heap::phase(&format!("sweep {limit} start"));
    let t = Instant::now();
    let (mut pipe, mut sample) = first_page();
    pipe.first(&zones);
    let first = t.elapsed();
    // The first frame drew, so the pack did no harm: its crash guard comes down now, as in the
    // product, or a threshold that ends in a restart would leave it up and every later boot
    // would refuse the pack.
    crate::ota::first_frame();
    let mut page = Gallery::default();
    let mut rounds = [Vec::new(), Vec::new()];
    for round in &mut rounds {
        for _ in 0..ui::gallery::views().len() {
            page.next();
            let t = Instant::now();
            pipe.redraw(|app| page.apply_with(app, &mut sample), &zones);
            round.push((page.name(), t.elapsed().as_millis()));
            // The idle tasks feed the watchdog only when this thread lets them run.
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    let total = |round: &Vec<(&str, u128)>| round.iter().map(|p| p.1).sum::<u128>();
    let pages: Vec<String> = rounds[0]
        .iter()
        .zip(&rounds[1])
        .map(|(cold, warm)| format!("{} {}/{}", cold.0, cold.1, warm.1))
        .collect();
    let (internal, psram) = heap::lowest();
    log::info!(
        "sweep [{limit}]: all {} pages: first draw {} ms, cold {} ms, warm {} ms, \
         internal lowest during the draws {internal}, psram lowest during the draws {psram}; \
         cold/warm ms by page: {}",
        ui::gallery::views().len(),
        first.as_millis(),
        total(&rounds[0]),
        total(&rounds[1]),
        pages.join(", ")
    );
    stack("slint thread");
    pipe.next().hide()?;
    Ok(())
}

/// Where this thread's stack is, by an address on it, and the most of it used so far.
fn stack(whose: &str) {
    let marker = 0u8;
    let at = std::ptr::from_ref(&marker) as usize;
    // SAFETY: a null handle asks for the calling task's own high-water mark.
    let free = unsafe { sys::uxTaskGetStackHighWaterMark(std::ptr::null_mut()) } as usize;
    log::info!(
        "stack: {whose}, {} bytes in {} (at {at:#x}), high-water {} bytes used, {free} free",
        crate::SLINT_STACK,
        if alloc::in_psram(at) {
            "psram"
        } else {
            "internal"
        },
        crate::SLINT_STACK.saturating_sub(free),
    );
}

/// A gap this long between touching reports ends a touch whose lift was lost.
#[cfg(feature = "taps")]
const LIFT_AFTER: Duration = Duration::from_millis(100);
#[cfg(feature = "taps")]
const TAPS_FOR: Duration = Duration::from_secs(30);

/// Loads the whole screen over and over while the user taps, and counts the touches: a touch
/// begins with a touching report after a lift, or after `LIFT_AFTER` of none.
#[cfg(feature = "taps")]
pub fn taps(board: &mut Board, io: &Io, declared: u16) -> anyhow::Result<()> {
    let _watchdog = unwatch_idle_tasks(board)?;
    let mut dev = Device::new(board, io, declared);
    dev.clear()?;
    let screen = E1003.screen();
    let frame = Frame::new(E1003);
    while io.try_next().is_some() {}
    log::info!(
        "taps: now tap the screen ten times, a second or so apart, then hold a finger down \
         for about three seconds"
    );
    let (mut reports, mut touches, mut loads) = (0u32, 0u32, 0u32);
    let mut last: Option<Instant> = None;
    let start = Instant::now();
    while start.elapsed() < TAPS_FOR {
        dev.load_run(screen, screen, &frame.levels)?;
        loads += 1;
        while let Some((report, at)) = io.try_next() {
            reports += 1;
            // Logged here: a slow console would delay the I/O thread's reads. About 4 KB a second.
            let us = at.saturating_duration_since(start).as_micros();
            let (ms, sub) = (us / 1000, us % 1000);
            match report {
                gt911::Report::Touching { fingers, x, y } => {
                    log::info!("taps: {ms}.{sub:03} T{fingers} {x} {y}");
                    if last.is_none_or(|l| at.saturating_duration_since(l) > LIFT_AFTER) {
                        touches += 1;
                        let ms = at.saturating_duration_since(start).as_millis();
                        log::info!("taps: touch {touches} begins at {ms} ms");
                    }
                    last = Some(at);
                }
                _ => {
                    log::info!("taps: {ms}.{sub:03} lift");
                    last = None;
                }
            }
        }
    }
    log::info!("taps: {touches} touches, {reports} reports, {loads} loads");
    let (deepest, dropped, longest_us) = io.stats();
    log::info!(
        "taps: queue deepest {deepest} of {}, {dropped} dropped; longest wake to end of read \
         {longest_us} us",
        crate::io::QUEUE
    );
    log::info!("done");
    Ok(())
}
