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
    Controller, E1003, Frame, Pipeline, Rect, Runner, Waveform, Zones, send, send_loaded,
};
use slint::{ComponentHandle, Model};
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
/// threshold the keys go and the cases run with the threshold the firmware is built with.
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
        // The next boot takes the next threshold.
        esp_idf_svc::hal::delay::FreeRtos::delay_ms(200);
        esp_idf_svc::hal::reset::restart();
    }
    log::info!(
        "bench [setup]: {declared} C declared, {PURE_RUNS} runs of each pure case, {LOAD_RUNS} of each load"
    );
    // Made before the cases break up PSRAM, and reused by every clock and memory read: the one
    // buffer the clock tests hold, a band of words.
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
    let mut pipe = first_page();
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
    turns(&mut pipe, &mut dev, &zones)?;
    at_rest();
    stack("slint thread");
    #[cfg(feature = "clock")]
    clock_test(&mut dev, pipe.shown(), &mut band)?;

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

/// The UI and the frames it keeps, on the gallery's first page. They come after the shared
/// cases, which need the memory.
fn first_page() -> Pipeline<ui::App> {
    let first = Gallery::default();
    Pipeline::new(E1003, ui::INK_BLEED, move || {
        let app = ui::app();
        first.apply(&app);
        app.show().expect("the window shows");
        app
    })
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
/// first time on a new thread goes deeper than one drawn after the caches are warm.
const COLD_STACK: usize = 120 * 1024;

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
/// The area of the small memory reads.
const SMALL: Rect = Rect::new(100, 200, 400, 100);
#[cfg(feature = "clock")]
/// Longest runs of words the memory reads try in one burst; the last is the whole screen.
const BURSTS: [usize; 4] = [4096, 16_384, 65_536, usize::MAX];

#[cfg(feature = "clock")]
/// Fills `out` with a pattern: alternating nibbles, or noise from a fixed seed.
fn fill_pattern(name: &str, out: &mut [u16]) {
    if name == "nibbles" {
        out.fill(0xF0F0);
        return;
    }
    let mut x = 0x2545_F491u32 ^ out.len() as u32;
    for word in out {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        *word = (x >> 8) as u16;
    }
}

#[cfg(feature = "clock")]
/// Loads `area` from `band`, its own words, or, with none, from the shown page.
fn load_pattern(
    dev: &mut Device,
    area: Rect,
    shown: &Frame,
    band: Option<&[u16]>,
) -> anyhow::Result<()> {
    match band {
        Some(words) => dev.load_run(area, area, words),
        None => dev.load_run(area, E1003.screen(), &shown.levels),
    }
}

#[cfg(feature = "clock")]
/// A hash of the words of the area's rows, read back at the base clock.
fn read_back(dev: &mut Device, area: Rect) -> anyhow::Result<u64> {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    dev.read_area(area, |row| {
        for w in row {
            hash = (hash ^ u64::from(*w)).wrapping_mul(0x0000_0100_0000_01b3);
        }
        Ok(())
    })?;
    Ok(hash)
}

#[cfg(feature = "clock")]
/// Loads the area's words and reads its rows back.
fn load_and_read(
    dev: &mut Device,
    area: Rect,
    shown: &Frame,
    band: Option<&[u16]>,
) -> anyhow::Result<(u64, Duration)> {
    let t = Instant::now();
    load_pattern(dev, area, shown, band)?;
    let took = t.elapsed();
    Ok((read_back(dev, area)?, took))
}

#[cfg(feature = "clock")]
/// The clock steps, then the memory reads. Whatever happens, the read burst and the load clock
/// are put back.
fn clock_test(dev: &mut Device, shown: &Frame, band: &mut [u16]) -> anyhow::Result<()> {
    dev.set_read_burst(it8951::READ_BURST);
    let steps = clock_steps(dev, shown, band);
    let reads = memory_read_test(dev, shown, band);
    dev.set_read_burst(it8951::READ_BURST);
    let restored = dev.set_load_clock(crate::board::LOAD_HZ);
    steps.and(reads).and(restored)
}

#[cfg(feature = "clock")]
/// Loads the page over the whole screen and three patterns in the band at each clock the SPI
/// divider gives, whole screen and band by turns, and compares each read-back (at 10 MHz) with
/// the one taken after the same loads at 10 MHz. It holds for any layout of the memory.
fn clock_steps(dev: &mut Device, shown: &Frame, band: &mut [u16]) -> anyhow::Result<()> {
    let screen = E1003.screen();
    let names = ["nibbles", "page", "noise"];
    let mut reference = Vec::with_capacity(names.len());
    dev.set_load_clock(CLOCKS[0])?;
    let whole = load_and_read(dev, screen, shown, None)?.0;
    for name in names {
        let words = band_pattern(name, band);
        let b = load_and_read(dev, BAND, shown, words)?.0;
        log::info!("clock [ref {name}]: whole {whole:016x}, band {b:016x}");
        reference.push(b);
    }
    for hz in CLOCKS {
        dev.set_load_clock(hz)?;
        let (mut clean, mut loads) = (0, 0);
        let mut whole_ms = Vec::with_capacity(names.len() * CLOCK_LOADS as usize / 2);
        for (name, &want_band) in names.iter().zip(&reference) {
            let words = band_pattern(name, band);
            for i in 0..CLOCK_LOADS {
                let (area, words, want) = if i % 2 == 0 {
                    (screen, None, whole)
                } else {
                    (BAND, words, want_band)
                };
                loads += 1;
                match load_and_read(dev, area, shown, words) {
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
/// Fills the band's words with the pattern and returns them, or returns none for the page,
/// which loads from the shown frame.
fn band_pattern<'a>(name: &str, band: &'a mut [u16]) -> Option<&'a [u16]> {
    if name == "page" {
        return None;
    }
    fill_pattern(name, band);
    Some(band)
}

#[cfg(feature = "clock")]
/// The words a memory read is compared with: the rows of a load, regenerated from where they
/// came from.
enum Source<'a> {
    /// The words of `area` in a frame.
    Frame(&'a Frame, Rect),
    /// The words of `area`, one row after another.
    Words(&'a [u16], Rect),
}

#[cfg(feature = "clock")]
impl Source<'_> {
    fn area(&self) -> Rect {
        match self {
            Source::Frame(_, area) | Source::Words(_, area) => *area,
        }
    }

    /// The words of the area's row `r`, counted from its top.
    fn row(&self, r: u16) -> &[u16] {
        match self {
            Source::Frame(frame, a) => frame.span(a.x, a.y + r, a.w),
            Source::Words(words, a) => &words[usize::from(r) * a.words()..][..a.words()],
        }
    }
}

#[cfg(feature = "clock")]
/// What a read of loaded words might return instead of them, for a memory that is not four
/// bits a pixel in rows of the screen's width.
#[derive(Clone, Copy)]
enum Transform {
    Identity,
    ByteSwap,
    Nibbles,
    RowReversed,
    RowsReversed,
    PixelsReversed,
    RowBytesReversed,
}

#[cfg(feature = "clock")]
const TRANSFORMS: [(Transform, &str); 7] = [
    (Transform::Identity, "identity"),
    (Transform::ByteSwap, "byte-swap"),
    (Transform::Nibbles, "nibbles-reversed"),
    (Transform::RowReversed, "row-reversed"),
    (Transform::RowsReversed, "row-order-reversed"),
    (Transform::PixelsReversed, "row-and-nibbles-reversed"),
    (Transform::RowBytesReversed, "row-reversed-and-byte-swap"),
];

#[cfg(feature = "clock")]
impl Transform {
    /// The word the read of row `r`'s word `i` holds if the memory applies this to the load.
    fn word(self, source: &Source, r: u16, i: usize) -> u16 {
        let row = |r| source.row(r);
        let flip = |w: u16| w.rotate_left(8);
        let nibbles = |w: u16| (w & 0xF) << 12 | (w & 0xF0) << 4 | (w >> 4) & 0xF0 | w >> 12;
        let last = row(r).len() - 1;
        match self {
            Transform::Identity => row(r)[i],
            Transform::ByteSwap => flip(row(r)[i]),
            Transform::Nibbles => nibbles(row(r)[i]),
            Transform::RowReversed => row(r)[last - i],
            Transform::RowsReversed => row(source.area().h - 1 - r)[i],
            Transform::PixelsReversed => nibbles(row(r)[last - i]),
            Transform::RowBytesReversed => flip(row(r)[last - i]),
        }
    }
}

#[cfg(feature = "clock")]
/// Loads the page over the whole screen and noise in a small area at the base clock, then
/// reads each back with each burst length, saying whether the words equal the loaded ones and
/// how long it took. For each area it then says which transform of the loaded words the read
/// returns, and for the origin, whether the memory holds a byte a pixel. Memory that is not four
/// bits a pixel in rows of the screen's width shows as words that differ.
fn memory_read_test(dev: &mut Device, shown: &Frame, band: &mut [u16]) -> anyhow::Result<()> {
    heap::report_largest("before memory read");
    dev.set_load_clock(CLOCKS[0])?;
    let screen = E1003.screen();
    load_pattern(dev, screen, shown, None)?;
    read_cases(dev, "", &Source::Frame(shown, screen))?;
    let small = &mut band[..SMALL.words() * usize::from(SMALL.h)];
    fill_pattern("noise", small);
    dev.load_run(SMALL, SMALL, small)?;
    read_cases(dev, "small, ", &Source::Words(small, SMALL))?;
    byte_probe(dev, small)
}

#[cfg(feature = "clock")]
/// Reads the source's area with each burst length, then once more for each transform.
fn read_cases(dev: &mut Device, label: &str, source: &Source) -> anyhow::Result<()> {
    let area = source.area();
    let total = area.words() * usize::from(area.h);
    for burst in BURSTS {
        dev.set_read_burst(burst);
        let name = if burst == usize::MAX {
            "whole".to_string()
        } else {
            burst.to_string()
        };
        let (mut row, mut differ, mut first) = (0u16, 0usize, None);
        let (mut loaded, mut read) = ([0u16; 8], [0u16; 8]);
        let t = Instant::now();
        let result = dev.read_area(area, |words| {
            let want = source.row(row);
            for (i, (w, r)) in want.iter().zip(words).enumerate() {
                if w != r {
                    differ += 1;
                    if first.is_none() {
                        first = Some(usize::from(row) * want.len() + i);
                        let n = (want.len() - i).min(8);
                        loaded[..n].copy_from_slice(&want[i..][..n]);
                        read[..n].copy_from_slice(&words[i..][..n]);
                    }
                }
            }
            row += 1;
            Ok(())
        });
        let ms = t.elapsed().as_millis();
        match (result, first) {
            (Ok(()), None) => log::info!("memory read [{label}burst {name}]: equal, {ms} ms"),
            (Ok(()), Some(at)) => {
                log::info!(
                    "memory read [{label}burst {name}]: differs, {differ} of {total} words, \
                     first at {at}, {ms} ms"
                );
                if burst == BURSTS[0] {
                    log::info!(
                        "memory read [{label}first difference]: loaded {}, read {}",
                        hex(&loaded),
                        hex(&read)
                    );
                }
            }
            (Err(e), _) => log::info!("memory read [{label}burst {name}]: failed, {e:?}, {ms} ms"),
        }
    }
    dev.set_read_burst(it8951::READ_BURST);
    let mut equal = [0usize; TRANSFORMS.len()];
    let mut row = 0u16;
    dev.read_area(area, |words| {
        for (count, (transform, _)) in equal.iter_mut().zip(TRANSFORMS) {
            for (i, w) in words.iter().enumerate() {
                *count += usize::from(transform.word(source, row, i) == *w);
            }
        }
        row += 1;
        Ok(())
    })?;
    for (count, (_, name)) in equal.iter().zip(TRANSFORMS) {
        if *count == total {
            log::info!("memory read [{label}transform {name}]: equal");
        } else {
            log::info!(
                "memory read [{label}transform {name}]: differs, {} of {total} words",
                total - count
            );
        }
    }
    Ok(())
}

#[cfg(feature = "clock")]
fn hex(words: &[u16]) -> String {
    let words: Vec<String> = words.iter().map(|w| format!("{w:04x}")).collect();
    words.join(" ")
}

#[cfg(feature = "clock")]
/// Loads the noise at the screen's origin, reads twice the words of its first row as the screen
/// holds them, and says, for each way of taking a pixel from a byte, how many of the first
/// row's pixels it gives back as loaded.
fn byte_probe(dev: &mut Device, noise: &[u16]) -> anyhow::Result<()> {
    let origin = Rect::new(0, 0, SMALL.w, SMALL.h);
    dev.load_run(origin, origin, noise)?;
    let pixels = usize::from(origin.w);
    let mut stream = [0u16; 400 / 2];
    let mut at = 0;
    dev.read_area(Rect::new(0, 0, origin.w * 2, 1), |row| {
        stream[at..][..row.len()].copy_from_slice(row);
        at += row.len();
        Ok(())
    })?;
    let loaded = |q: usize| u8::try_from(noise[q / 4] >> (4 * (q % 4)) & 0xF).unwrap_or(0);
    for (order, high_first) in [("high byte first", true), ("low byte first", false)] {
        for (name, take) in [
            ("high nibble", (|b: u8| b >> 4) as fn(u8) -> u8),
            ("low nibble", |b| b & 0xF),
            ("a level of 17", |b| if b % 17 == 0 { b / 17 } else { 0x10 }),
        ] {
            let equal = (0..pixels)
                .filter(|&q| {
                    let word = stream[q / 2].to_be_bytes();
                    let byte = word[usize::from((q % 2 == 0) != high_first)];
                    take(byte) == loaded(q)
                })
                .count();
            if equal == pixels {
                log::info!("memory read [byte a pixel, {order}, {name}]: equal");
            } else {
                log::info!(
                    "memory read [byte a pixel, {order}, {name}]: differs, {} of {pixels} pixels",
                    pixels - equal
                );
            }
        }
    }
    Ok(())
}

/// A page change: from the call to `redraw` to the last wait. `draw` is `redraw`, with the load
/// that goes out while it draws (`streamed`), `load` is what loads came after it, and `show` the
/// rest: waveforms, waits and table switches.
fn turns(pipe: &mut Pipeline<ui::App>, dev: &mut Device, zones: &Zones) -> anyhow::Result<()> {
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
            let (updates, streamed) =
                timed.stream(|rows| pipe.redraw_with(|app| page.apply(app), zones, rows));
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
/// a release with the tap's change, on the first page with a control.
fn runner_phases(board: &mut Board, io: &Io, declared: u16) -> anyhow::Result<()> {
    let mut dev = Device::new(board, io, declared);
    dev.clear()?;
    let mut page = Gallery::default();
    let first = page;
    let make = move || {
        let app = ui::app();
        first.apply(&app);
        app.show().expect("the window shows");
        app
    };
    let mut runner = Runner::new(E1003, ui::INK_BLEED, make, ui::controls, ui::cuts, dev)?;
    runner.controller().settle();
    alloc::mark("first draw");

    let mut pressed = None;
    for turn in 0..ui::gallery::views().len() {
        page.next();
        alloc::reset();
        runner.redraw(|app| page.apply(app));
        settle(&mut runner)?;
        // The runner takes a page's looks inside the change, so the two are one phase.
        if turn == 0 {
            alloc::mark("page's looks");
        }
        if let Some(control) = ui::controls(runner.next()).first() {
            pressed = Some(control.tap);
            break;
        }
    }
    let Some(tap) = pressed else {
        log::warn!("allocs: no page has a control; no press measured");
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

    // A small change: one touch-sizes target flips, and Slint redraws that target alone.
    runner.change(|app| app.show_touch_sizes());
    settle(&mut runner)?;
    alloc::reset();
    runner.change(|app| app.get_lit().set_row_data(0, true));
    settle(&mut runner)?;
    alloc::mark("small change");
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
    let mut pipe = first_page();
    pipe.first(&zones);
    let first = t.elapsed();
    let mut page = Gallery::default();
    let mut rounds = [Vec::new(), Vec::new()];
    for round in &mut rounds {
        for _ in 0..ui::gallery::views().len() {
            page.next();
            let t = Instant::now();
            pipe.redraw(|app| page.apply(app), &zones);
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
