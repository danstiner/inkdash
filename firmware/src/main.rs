// The bench build leaves the gallery, the calibration and most of the device unused.
#![cfg_attr(feature = "bench", allow(dead_code))]

#[cfg(feature = "bench")]
mod alloc;
#[cfg(feature = "bench")]
mod bench;
mod board;
mod calibrate;
mod clock;
mod device;
mod heap;
mod io;
mod live;
#[cfg(not(feature = "bench"))]
mod net;
mod settings;
mod touch;

use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, sync_channel};
use std::time::{Duration, Instant};

use esp_idf_svc::hal::cpu::Core;
use esp_idf_svc::hal::delay::FreeRtos;
use esp_idf_svc::hal::i2c::I2cDriver;
use esp_idf_svc::hal::peripherals::Peripherals;
use esp_idf_svc::hal::task::thread::ThreadSpawnConfiguration;
use esp_idf_svc::log::EspLogger;
use esp_idf_svc::sys;
#[cfg(feature = "gallery")]
use render::Direction;
use render::{E1003, Event, PressTiming, Runner};
use slint::ComponentHandle;
#[cfg(feature = "gallery")]
use ui::Gallery;

use device::Device;

#[cfg(feature = "bench")]
#[global_allocator]
static ALLOCATOR: alloc::Counting = alloc::Counting;

// tungstenite traces the upgrade request, token included, at `trace`.
const _: () = assert!(log::STATIC_MAX_LEVEL as usize <= log::LevelFilter::Debug as usize);

/// Slint's layout and rendering want more stack than the main task has.
const SLINT_STACK: usize = 128 * 1024;

fn main() -> anyhow::Result<()> {
    sys::link_patches();
    EspLogger::initialize_default();
    #[cfg(not(feature = "bench"))]
    net::quiet_idf();
    // The sweep's threshold goes in before anything else allocates.
    #[cfg(feature = "sweep")]
    if let Err(e) = bench::begin_sweep() {
        log::error!("sweep: {e:?}");
    }

    log::info!(
        "inkDash firmware {}: ESP32-S3, PSRAM {} MB, running from {}",
        env!("CARGO_PKG_VERSION"),
        // SAFETY: esp_psram_get_size has no preconditions.
        unsafe { sys::esp_psram_get_size() } / (1024 * 1024),
        running_slot()
    );
    let (mut rails, panel, i2c, modem) = board::split(Peripherals::take()?)?;
    // The bench build leaves the radio off.
    #[cfg(feature = "bench")]
    let _ = &modem;
    // The UI thread owns the board and Slint for good: dropping the board would release the
    // panel's bus. It is alone on core 1, off the I/O thread's, because the touch channel
    // spins on contention. It sets up while this task cycles the rails, and waits for `up`.
    let (up, rails_up) = sync_channel(1);
    let (io, worker) = io::pair();
    let waker = io.waker();
    #[cfg(feature = "bench")]
    let _ = &waker;
    ThreadSpawnConfiguration {
        pin_to_core: Some(Core::Core1),
        ..Default::default()
    }
    .set()?;
    let ui = std::thread::Builder::new()
        .stack_size(SLINT_STACK)
        .spawn(move || {
            if let Err(e) = run(&io, panel, &rails_up) {
                log::error!("run: {e:?}");
            }
            idle()
        });
    // Threads made later are not pinned.
    ThreadSpawnConfiguration::default().set()?;
    ui?;
    log::info!("boot: UI thread spawned");
    rails.cycle()?;
    log::info!("boot: rails up");
    // A UI thread that has already stopped has no use for it.
    let _ = up.send(());
    match settings::load() {
        Ok(stored) => {
            log::info!("settings: {}", settings::describe(&stored));
            #[cfg(not(feature = "bench"))]
            start_net(stored, modem, waker);
        }
        Err(e) => log::error!("settings: {e:?}"),
    }
    let board::I2cSide { mut i2c, touch_int } = i2c.open()?;
    let Some(gt) = find_touch(&mut i2c) else {
        // The UI runs without touch; this task only keeps the bus.
        idle();
    };
    log::info!("boot: touch controller found");
    worker.run(i2c, gt, touch_int)
}

/// Starts Wi-Fi and the link when both groups of settings are there; otherwise stays offline.
#[cfg(not(feature = "bench"))]
fn start_net(
    stored: link::Stored,
    modem: esp_idf_svc::hal::modem::Modem<'static>,
    waker: io::Waker,
) {
    let (Some(wifi), Some(addon)) = (stored.wifi, stored.addon) else {
        log::info!("net: not set up; staying offline");
        return;
    };
    if let Err(e) = net::start(modem, wifi, addon, waker) {
        log::error!("net: {e:?}");
    }
}

/// Looks for the touch controller, a few times: it may still be starting after the rail cycle.
fn find_touch(i2c: &mut I2cDriver<'static>) -> Option<gt911::Gt911> {
    let mut tries = 0;
    loop {
        match gt911::Gt911::find(i2c) {
            Ok(gt) => return Some(gt),
            Err(e) if tries < 5 => {
                tries += 1;
                log::debug!("touch: {e:?}; looking again");
                FreeRtos::delay_ms(20);
            }
            Err(e) => {
                log::error!("touch: {e:?}; running without touch");
                return None;
            }
        }
    }
}

/// How long a finger must already be down at start to ask for the calibration page.
const HELD_WINDOW: Duration = Duration::from_millis(300);
/// Reports in that window that make a finger (the controller sends one every 10 ms).
const HELD_REPORTS: u32 = 5;

fn run(io: &io::Io, panel: board::PanelParts, rails_up: &Receiver<()>) -> anyhow::Result<()> {
    heap::log("start");
    #[cfg(feature = "bench")]
    alloc::mark("start");
    install_fonts()?;
    #[cfg(feature = "bench")]
    alloc::mark("fonts");

    // The panel's pins are driven only once its rail is up.
    rails_up.recv()?;
    let mut board = panel.build()?;
    init_panel(&mut board);
    // The I/O thread's first reading is in long before the panel is up; if not, the fallback
    // stays and the refresh before a later update corrects it.
    let declared = match io.celsius() {
        Some((c, _)) => {
            let declared = device::declared(c);
            match board.panel.set_temperature(declared) {
                Ok(()) => log::info!("panel: {declared} C declared from the first reading"),
                Err(e) => log::error!("panel: {e:?}"),
            }
            declared
        }
        None => FALLBACK_C,
    };
    after_bring_up(board, io, declared)
}

/// The bench build runs its cases, then stays with the first page shown.
#[cfg(feature = "bench")]
fn after_bring_up(mut board: board::Board, io: &io::Io, declared: u16) -> ! {
    #[cfg(feature = "taps")]
    let result = bench::taps(&mut board, io, declared);
    #[cfg(not(feature = "taps"))]
    let result = bench::run(&mut board, io, declared);
    if let Err(e) = result {
        log::error!("bench: failed: {e:?}");
    }
    idle()
}

/// Calibrates when a finger is down at start, otherwise runs the UI.
#[cfg(not(feature = "bench"))]
fn after_bring_up(mut board: board::Board, io: &io::Io, declared: u16) -> ! {
    if finger_held(io) {
        log::info!("touch: a finger is down at start; calibrating");
        match calibrate::run(&mut board, io) {
            Ok(()) => log::info!("calibrate: done"),
            Err(e) => log::error!("calibrate: {e:?}"),
        }
        idle();
    }
    if let Err(e) = serve(&mut board, io, declared) {
        log::error!("ui: {e:?}");
    }
    idle()
}

/// Stays here with the board powered: dropping it would release the rails and the buses.
fn idle() -> ! {
    loop {
        FreeRtos::delay_ms(1000);
    }
}

/// Whether touch reports keep coming for `HELD_WINDOW`: a lone stale report is not a finger.
fn finger_held(io: &io::Io) -> bool {
    let start = Instant::now();
    let mut reports = 0;
    while let Some(left) = HELD_WINDOW.checked_sub(start.elapsed()) {
        if let Some((gt911::Report::Touching { .. }, _)) = io.next(left) {
            reports += 1;
        }
    }
    reports >= HELD_REPORTS
}

fn install_fonts() -> anyhow::Result<()> {
    let t = Instant::now();
    ui::fonts::install()?;
    let bytes: usize = ui::fonts::FILES.iter().map(|f| f.bytes.len()).sum();
    log::info!(
        "fonts: {} files, {bytes} bytes, installed in {} ms",
        ui::fonts::FILES.len(),
        t.elapsed().as_millis()
    );
    heap::log("fonts");
    Ok(())
}

/// Declared to the panel controller until a reading is in: it needs one before the first draw.
const FALLBACK_C: u16 = 20;

/// Initialises the panel controller and logs what it reports.
fn init_panel(board: &mut board::Board) {
    log::info!("boot: panel init starts");
    let t = Instant::now();
    match board.panel.init(1400, FALLBACK_C) {
        Ok(info) => log::info!(
            "panel: up in {} ms, {}x{}, firmware {}, waveform {}, {FALLBACK_C} C declared",
            t.elapsed().as_millis(),
            info.width,
            info.height,
            info.firmware.as_str(),
            info.waveform.as_str(),
        ),
        Err(e) => log::error!("panel: {e:?}"),
    }
    heap::log("panel up");
}

/// The page of the loop: the dashboard, which `live` fills from the add-on and the clock.
#[cfg(not(feature = "gallery"))]
#[derive(Clone, Copy, PartialEq)]
struct Page;

#[cfg(not(feature = "gallery"))]
impl Page {
    fn first() -> Page {
        Page
    }

    fn name(self) -> &'static str {
        "dashboard"
    }

    /// There is no other page to turn to.
    fn turn(&mut self, _: Event) -> bool {
        false
    }

    /// The app already shows the dashboard, empty until `live` has something to say.
    fn apply(self, _: &ui::App) {}
}

/// A page of the loop in the gallery build: one of the gallery's, or the touch-sizes page after the last of them.
#[cfg(feature = "gallery")]
#[derive(Clone, Copy, PartialEq)]
enum Page {
    Gallery(Gallery),
    TouchSizes,
}

#[cfg(feature = "gallery")]
impl Page {
    fn first() -> Page {
        Page::Gallery(Gallery::default())
    }

    fn name(self) -> &'static str {
        match self {
            Page::Gallery(g) => g.name(),
            Page::TouchSizes => "touch-sizes",
        }
    }

    fn next(&mut self) {
        *self = match *self {
            Page::Gallery(mut g) => {
                g.next();
                if g == Gallery::default() {
                    Page::TouchSizes
                } else {
                    Page::Gallery(g)
                }
            }
            Page::TouchSizes => Page::Gallery(Gallery::default()),
        };
    }

    fn previous(&mut self) {
        *self = match *self {
            Page::Gallery(mut g) if g != Gallery::default() => {
                g.previous();
                Page::Gallery(g)
            }
            Page::Gallery(_) => Page::TouchSizes,
            Page::TouchSizes => {
                let mut g = Gallery::default();
                g.previous();
                Page::Gallery(g)
            }
        };
    }

    /// Turns the page for two fingers or a swipe, as `Gallery::turn` does, with the
    /// touch-sizes page after the gallery's last. Returns whether it did.
    fn turn(&mut self, event: Event) -> bool {
        match event {
            Event::TwoFingers | Event::Swipe(Direction::Left) => self.next(),
            Event::Swipe(Direction::Right) => self.previous(),
            _ => return false,
        }
        true
    }

    fn apply(self, app: &ui::App) {
        match self {
            Page::Gallery(g) => g.apply(app),
            Page::TouchSizes => app.show_touch_sizes(),
        }
    }
}

/// Whether a page change is followed by a second GC16 to clear ghosts: `--features clear-ghost`.
const CLEAR_GHOST: bool = cfg!(feature = "clear-ghost");
/// Failed steps in a row that still send the whole screen again.
const REFRESHES: u32 = 3;
/// The presses the running median covers.
const RECENT: usize = 33;
/// How long to listen for touch while the runner still has work waiting for the panel.
const BRIEFLY: Duration = Duration::from_millis(3);

/// Logs what `clock_text` costs here on a sample state, the first time and then: it runs
/// on every tick.
fn time_clock_text(app: &ui::App) {
    let mut widest = ui::clock::Widest::new(app.measure_clock_digits());
    for call in ["first", "again"] {
        let t = Instant::now();
        let text = ui::dashboard::sample_clock_text(&mut widest);
        log::info!(
            "clock_text [sample, {call}]: {} us ({} widest {})",
            t.elapsed().as_micros(),
            text.time,
            text.widest
        );
    }
}

/// Runs the UI on the runner: every control presses and a tap reaches the app. In the gallery
/// build, two fingers or a swipe turn the page.
fn serve(board: &mut board::Board, io: &io::Io, declared: u16) -> anyhow::Result<()> {
    let mut page = Page::first();
    let first = page;
    let mut dev = Device::new(board, io, declared);
    dev.clear()?;
    let t = Instant::now();
    let make = move || {
        let app = ui::app();
        time_clock_text(&app);
        first.apply(&app);
        #[cfg(feature = "gallery")]
        app.on_tapped(|name| log::info!("tap hit button {name}"));
        app.show().expect("the window shows");
        app
    };
    let before = 0;
    let mut runner = Runner::new(E1003, ui::INK_BLEED, make, ui::controls, ui::cuts, dev)?;
    log::info!(
        "page [start -> {}]: {} ms",
        page.name(),
        t.elapsed().as_millis()
    );
    runner.controller().settle();
    let mut live = live::Live::new(ui::clock::Widest::new(runner.next().measure_clock_digits()));
    let mut looks = Looks::default();
    looks.page(before, page.name());
    // Both are made here and never grow: `inks` is trimmed to `RECENT`, and the runner gives at
    // most `KEPT_TIMINGS` presses at a drain.
    let mut inks = VecDeque::with_capacity(RECENT);
    let mut unlogged = Vec::with_capacity(render::KEPT_TIMINGS);
    let mut dropped = 0;
    let mut failures = 0u32;

    loop {
        live.poll(&mut runner, io);
        let step = match runner.step() {
            Ok(step) => step,
            Err(e) => {
                // Back off on every failure, longer as they repeat, and send the whole
                // screen only for the first few.
                failures += 1;
                log::error!("step: {e:?} ({failures} in a row)");
                let before = runner.looks();
                if failures <= REFRESHES {
                    match runner.refresh() {
                        Err(e) => log::error!("refresh: {e:?}"),
                        Ok(()) if looks.waiting.is_none() => looks.page(before, "refresh"),
                        Ok(()) => {}
                    }
                } else if failures == REFRESHES + 1 {
                    log::error!("step: no more whole-screen refreshes until the panel settles");
                }
                listen(&mut runner, Duration::from_millis(100) * failures.min(10));
                continue;
            }
        };
        // Reports the I/O thread read meanwhile go in after the step, in order.
        while let Some((fingers, raw, at)) = runner.controller().next_read() {
            runner.report(fingers, raw, at);
        }
        if runner.dropped_events() != dropped {
            dropped = runner.dropped_events();
            log::warn!("touch: the UI is behind; {dropped} events dropped so far");
        }
        if runner.settled() {
            failures = 0;
            runner.drain_timings(&mut unlogged);
            // Logging holds up the UI thread, not the touch reads.
            for timing in unlogged.drain(..) {
                log_press(&timing, &mut inks);
            }
            looks.settled(&runner);
            live.settled(&mut runner);
        }
        if let Some(event) = step.event {
            #[cfg(feature = "gallery")]
            if let (Event::Tap((x, y)), Page::TouchSizes) = (event, page) {
                log_tap(x, y);
            }
            let from = page.name();
            if page.turn(event) {
                let t = Instant::now();
                let before = runner.looks();
                runner.controller().refresh_temperature();
                if CLEAR_GHOST {
                    runner.redraw_clearing(|app| page.apply(app));
                } else {
                    runner.redraw(|app| page.apply(app));
                }
                log::info!(
                    "page [{from} -> {}]: drawn {} ms{}",
                    page.name(),
                    t.elapsed().as_millis(),
                    if CLEAR_GHOST { ", clearing ghosts" } else { "" }
                );
                looks.page(before, page.name());
                #[cfg(feature = "gallery")]
                if page == Page::TouchSizes {
                    log::info!(
                        "touch-sizes: columns {:?} px, each with rows 1-5 then squares 1-3; \
                         press and release at one point; swipe or two fingers to leave",
                        ui::TOUCH_SIZES
                    );
                }
            }
        }
        if step.sent || step.event.is_some() {
            continue;
        }
        // Settled, the loop waits for a touch, a post or the clock's next visible change.
        let timeout = if runner.settled() {
            live.wait()
        } else {
            BRIEFLY
        };
        listen(&mut runner, timeout);
    }
}

/// Waits up to `timeout` for a touch report and gives it, or the time spent, to the runner.
fn listen(runner: &mut Runner<ui::App, Device>, timeout: Duration) {
    let t = Instant::now();
    match runner.controller().listen(timeout) {
        Some((fingers, raw, at)) => runner.report(fingers, raw, at),
        None => runner.quiet(t.elapsed()),
    }
}

/// What a page's looks cost: logged once the page has settled, with the heap for the page
/// with the most controls so far.
#[derive(Default)]
struct Looks {
    /// The page being waited for, and the looks taken before it.
    waiting: Option<(&'static str, usize, Instant)>,
    most: usize,
}

impl Looks {
    /// `before`: the runner's looks before the page's change.
    fn page(&mut self, before: usize, name: &'static str) {
        self.waiting = Some((name, before, Instant::now()));
    }

    fn settled(&mut self, runner: &Runner<ui::App, Device>) {
        let Some((name, before, at)) = self.waiting.take() else {
            return;
        };
        let taken = runner.looks() - before;
        log::info!(
            "looks [{name}]: {taken} prepared, settled after {} ms",
            at.elapsed().as_millis()
        );
        // A control with no look shows no press: say why, once for the page.
        let (overlapping, blank) = runner.bare();
        if overlapping > 0 {
            log::warn!(
                "looks [{name}]: {overlapping} control(s) overlap one placed before and show no press"
            );
        }
        if blank > 0 {
            log::warn!(
                "looks [{name}]: {blank} control(s) redraw nothing when pressed and show no press"
            );
        }
        heap::log("page drawn");
        if taken > self.most {
            self.most = taken;
            heap::log("looks ready");
        }
    }
}

/// A press's time spent switching tables, or nothing when it spent none: written straight to the
/// log, with no `String`.
struct Switching(Duration);

impl std::fmt::Display for Switching {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        if self.0.is_zero() {
            Ok(())
        } else {
            write!(f, ", switching {} ms", self.0.as_millis())
        }
    }
}

/// Logs one press, with times from the touch report, and the median `ink` so far.
fn log_press(t: &PressTiming, inks: &mut VecDeque<Duration>) {
    let ms = |later: Duration, earlier: Duration| later.saturating_sub(earlier).as_millis();
    if inks.len() == RECENT {
        inks.pop_front();
    }
    inks.push_back(t.ink.saturating_sub(t.touch));
    let mut sorted = [Duration::ZERO; RECENT];
    let sorted = &mut sorted[..inks.len()];
    sorted
        .iter_mut()
        .zip(inks.iter())
        .for_each(|(s, i)| *s = *i);
    sorted.sort();
    log::info!(
        "press [{}]: ink {} ms, shown {} ms, held {} ms, release ink {} ms, released {} ms{}{} \
         (median ink {} ms over the last {})",
        t.control,
        ms(t.ink, t.touch),
        ms(t.shown, t.touch),
        ms(t.lift, t.touch),
        ms(t.release_ink, t.lift),
        ms(t.released, t.lift),
        Switching(t.switching),
        if t.tapped { ", tapped" } else { ", cancelled" },
        sorted[sorted.len() / 2].as_millis(),
        sorted.len()
    );
}

/// Logs what a tap at (x, y) hit on the touch-sizes page, or how far it missed.
#[cfg(feature = "gallery")]
fn log_tap(x: u16, y: u16) {
    let count = ui::TOUCH_SIZES.len() * ui::TARGETS_PER_COLUMN;
    let mut nearest = (u32::MAX, 0);
    for i in 0..count {
        let (tx, ty, w, h) = ui::target_rect(i);
        let dx = i32::from(tx.saturating_sub(x).max(x.saturating_sub(tx + w - 1)));
        let dy = i32::from(ty.saturating_sub(y).max(y.saturating_sub(ty + h - 1)));
        let d2 = (dx * dx + dy * dy) as u32;
        if d2 < nearest.0 {
            nearest = (d2, i);
        }
    }
    let i = nearest.1;
    let size = ui::TOUCH_SIZES[i / ui::TARGETS_PER_COLUMN];
    let k = i % ui::TARGETS_PER_COLUMN;
    let (kind, n) = if k < 5 {
        ("row", k + 1)
    } else {
        ("square", k - 4)
    };
    if nearest.0 == 0 {
        log::info!("tap ({x}, {y}): {size} {kind} {n}");
    } else {
        let d = f64::from(nearest.0).sqrt().round();
        log::info!("tap ({x}, {y}): nothing, {d} px from {size} {kind} {n}");
    }
}

/// The label of the OTA slot this image runs from.
fn running_slot() -> String {
    // SAFETY: esp_ota_get_running_partition returns a pointer into ESP-IDF's static
    // partition table, or null; null is handled below.
    let partition = unsafe { sys::esp_ota_get_running_partition() };
    if partition.is_null() {
        return "unknown".to_string();
    }
    // SAFETY: partition is non-null and points to a static entry; label is a fixed
    // 17-byte array and the read stays within it.
    let label = unsafe { &(*partition).label };
    let bytes: Vec<u8> = label.iter().take_while(|&&c| c != 0).copied().collect();
    String::from_utf8_lossy(&bytes).into_owned()
}
