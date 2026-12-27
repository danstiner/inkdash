// The bench build leaves the gallery, the calibration and most of the device unused; the
// gallery build leaves the add-on's side of the dashboard unused.
#![cfg_attr(
    any(feature = "bench", feature = "gallery", feature = "count-allocs"),
    allow(dead_code)
)]

#[cfg(any(feature = "bench", feature = "count-allocs"))]
mod alloc;
mod app_desc;
#[cfg(feature = "bench")]
mod bench;
#[cfg(feature = "bench")]
mod bench_boot;
mod board;
mod calibrate;
mod clock;
mod device;
#[cfg_attr(
    all(feature = "gallery", not(feature = "bench")),
    expect(dead_code, reason = "the gallery keeps nothing in flash")
)]
mod flash_cache;
mod flash_check;
mod fonts;
mod gauge;
mod heap;
mod io;
mod kept_log;
mod live;
mod locale;
mod logger;
mod net;
mod ota;
#[cfg(feature = "gallery")]
#[path = "pages/gallery.rs"]
mod pages;
#[cfg(not(feature = "gallery"))]
#[path = "pages/dashboard.rs"]
mod pages;
mod polled_tcp_stream;
mod rtc;
mod settings;
mod sleep;
mod touch;
mod update_boot;
mod wire;

use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, sync_channel};
use std::time::{Duration, Instant};

use esp_idf_svc::hal::cpu::Core;
use esp_idf_svc::hal::delay::FreeRtos;
use esp_idf_svc::hal::i2c::{I2cDriver, I2cError};
use esp_idf_svc::hal::peripherals::Peripherals;
use esp_idf_svc::hal::task::thread::ThreadSpawnConfiguration;
use esp_idf_svc::sys;
use link::{NOTE_EVERY, Note, Streak};
use render::{E1003, PressTiming, Runner};
use slint::ComponentHandle;

use device::Device;

#[cfg(any(feature = "bench", feature = "count-allocs"))]
#[global_allocator]
static ALLOCATOR: alloc::Counting = alloc::Counting;

// tungstenite traces the upgrade request, token included, at `trace`.
const _: () = assert!(log::STATIC_MAX_LEVEL as usize <= log::LevelFilter::Debug as usize);

/// Slint's layout and rendering want more stack than the main task has.
const SLINT_STACK: usize = 128 * 1024;

fn main() -> anyhow::Result<()> {
    let started = start();
    if let Err(e) = &started {
        // The bootloader rolls back only at a reset, so a failed start-up asks for one.
        ota::fail(&format!("start-up: {e:?}"));
    }
    started
}

fn start() -> anyhow::Result<()> {
    sys::link_patches();
    logger::init();
    kept_log::open();
    logger::install_panic_hook();
    // The flags are read and cleared at once, so a crash on the way leads to a normal boot.
    let reset = rtc::reset();
    #[cfg(feature = "bench")]
    let boot = rtc::take_bench_boot(reset);
    let update = rtc::take_update_flag(reset);
    // The bench build's run boot has no radio, so its log keeps the IDF lines.
    #[cfg(feature = "bench")]
    if update || boot != link::bench_boot::Boot::Run {
        net::quiet_idf();
    }
    #[cfg(not(feature = "bench"))]
    net::quiet_idf();
    if update {
        // The update boot is no run and no check-in: it leaves no bench flag for the next boot.
        #[cfg(feature = "bench")]
        rtc::set_bench_words((0, 0));
        return update_boot::run();
    }
    // Only a run boot goes on to the cases; a check-in boot has no panel work to do.
    #[cfg(feature = "bench")]
    if boot != link::bench_boot::Boot::Run {
        return bench_boot::check_in(boot);
    }
    // The sweep's threshold goes in before anything else allocates.
    #[cfg(feature = "sweep")]
    if let Err(e) = bench::begin_sweep() {
        log::error!("bench sweep: {e:?}");
    }

    #[cfg(feature = "bench")]
    bench_boot::announce(boot);
    log::info!(
        "inkDash firmware: ESP32-S3, PSRAM {} MB",
        // SAFETY: esp_psram_get_size has no preconditions.
        unsafe { sys::esp_psram_get_size() } / (1024 * 1024),
    );
    ota::log_running();
    let (rails, panel, i2c, modem) = board::split(Peripherals::take()?)?;
    // A run boot of the bench build leaves the radio off.
    #[cfg(feature = "bench")]
    let _ = &modem;
    // The UI thread owns the board and Slint for good: dropping the board would release the
    // panel's bus. It is alone on core 1, off the I/O thread's, because the touch channel
    // spins on contention. It sets up while this task cycles the rails, and waits for `up`.
    let (up, rails_up) = sync_channel(1);
    let (io, worker) = io::pair();
    let handle = io.handle();
    #[cfg(feature = "bench")]
    let _ = &handle;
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
                ota::fail("run failed");
                // The cases will not run, so the results so far go out now.
                #[cfg(feature = "bench")]
                bench_boot::run_ended();
            }
            idle()
        });
    // Threads made later are not pinned.
    ThreadSpawnConfiguration::default().set()?;
    ui?;
    log::debug!("UI thread spawned");
    #[cfg(feature = "bench")]
    bench_boot::watch_run()?;
    #[cfg(feature = "crash-test")]
    crash_test()?;
    rails.cycle()?;
    log::debug!("rails up");
    // A UI thread that has already stopped has no use for it.
    let _ = up.send(());
    // The locale pack is checked here, on core 0, while the UI thread sets up the panel on
    // core 1, and before Wi-Fi starts so the two do not compete. The UI thread takes the
    // verdict when it first needs fonts, and waits only if this is not done by then.
    fonts::check();
    // SAFETY: a null handle names the calling task.
    let free = unsafe { sys::uxTaskGetStackHighWaterMark(std::ptr::null_mut()) };
    log::info!("main task stack: {free} bytes never used");
    // Without the settings to reach the add-on, the first frame confirms the app.
    #[cfg(not(feature = "bench"))]
    let mut networked = false;
    match settings::load() {
        Ok(stored) => {
            log::info!("settings: {}", settings::describe(&stored));
            #[cfg(not(feature = "bench"))]
            {
                networked = start_net(stored, modem, handle.clone());
            }
        }
        Err(e) => log::error!("settings: {e:?}"),
    }
    // A run boot of the bench build has no watcher: the app was confirmed at the check-in before.
    #[cfg(not(feature = "bench"))]
    ota::watch(networked, handle)?;
    let board::I2cSide {
        mut i2c,
        touch_int,
        meter,
    } = i2c.open()?;
    // Without touch the UI still runs, and this task still reads the sensor and the battery.
    let touch = find_touch(&mut i2c).map(|gt| (gt, touch_int));
    if touch.is_ok() {
        log::debug!("touch controller found");
    }
    worker.run(i2c, touch, gauge::Monitor::new(meter))
}

/// Starts Wi-Fi and the link when both groups of settings are there; otherwise stays offline.
/// Returns whether the device is set up to reach the add-on.
fn start_net(
    stored: link::Stored,
    modem: esp_idf_svc::hal::modem::Modem<'static>,
    handle: io::Handle,
) -> bool {
    let (Some(wifi), Some(addon)) = (stored.wifi, stored.addon) else {
        log::info!("wifi not set up; staying offline");
        return false;
    };
    if let Err(e) = net::start(modem, wifi, addon, handle, net::Mode::Normal) {
        log::error!("wifi: {e:?}");
    }
    true
}

/// Looks for the touch controller, a few times: it may still be starting after the rail cycle.
/// Gives back the last error when it finds none.
fn find_touch(i2c: &mut I2cDriver<'static>) -> Result<gt911::Gt911, gt911::Error<I2cError>> {
    let mut tries = 0;
    loop {
        match gt911::Gt911::find(i2c) {
            Ok(gt) => return Ok(gt),
            Err(e) if tries < 5 => {
                tries += 1;
                log::debug!("touch: {e:?}; looking again");
                FreeRtos::delay_ms(20);
            }
            Err(e) => return Err(e),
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
    flash_check::run();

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
                Ok(()) => log::info!("panel {declared} C declared from the first reading"),
                Err(e) => log::error!("panel: {e:?}"),
            }
            declared
        }
        None => FALLBACK_C,
    };
    // The pack's check has had the panel's setup to finish in, on core 0; this waits for it only
    // if it has not.
    install_fonts()?;
    #[cfg(feature = "bench")]
    alloc::mark("fonts");
    after_bring_up(board, io, declared)
}

/// The bench build runs its cases, then waits for its restart, with the first page shown.
#[cfg(feature = "bench")]
fn after_bring_up(mut board: board::Board, io: &io::Io, declared: u16) -> ! {
    #[cfg(feature = "taps")]
    let result = bench::taps(&mut board, io, declared);
    #[cfg(not(feature = "taps"))]
    let result = bench::run(&mut board, io, declared);
    match result {
        Ok(()) => ota::first_frame(),
        Err(e) => {
            log::error!("bench failed: {e:?}");
            ota::fail("bench failed");
        }
    }
    bench_boot::run_ended();
    idle()
}

/// Calibrates when a finger is down at start, otherwise runs the UI.
#[cfg(not(feature = "bench"))]
fn after_bring_up(mut board: board::Board, io: &io::Io, declared: u16) -> ! {
    if finger_held(io) {
        log::info!("touch: a finger is down at start; calibrating");
        match calibrate::run(&mut board, io) {
            Ok(()) => {
                log::info!("touch calibrate: done");
                ota::first_frame();
            }
            Err(e) => {
                log::error!("touch calibrate: {e:?}");
                ota::fail("calibration failed");
            }
        }
        idle();
    }
    if let Err(e) = serve(&mut board, io, declared) {
        log::error!("ui: {e:?}");
        ota::fail("ui failed");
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
    let fonts = fonts::install()?;
    log::debug!("using the {fonts}");
    heap::log("fonts");
    Ok(())
}

/// Declared to the panel controller until a reading is in: it needs one before the first draw.
const FALLBACK_C: u16 = 20;

/// Initialises the panel controller and logs what it reports.
fn init_panel(board: &mut board::Board) {
    log::debug!("panel init starts");
    let t = Instant::now();
    match board.panel.init(E1003.vcom_mv, FALLBACK_C) {
        Ok(info) => log::info!(
            "panel up in {} ms, {}x{}, firmware {}, waveform {}, {FALLBACK_C} C declared",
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

/// Whether a page change is followed by a second GC16 to clear ghosts: `--features clear-ghost`.
const CLEAR_GHOST: bool = cfg!(feature = "clear-ghost");

/// Draws the whole screen, clearing its ghosts if the build does.
fn redraw(runner: &mut Runner<ui::App, Device>, change: impl FnOnce(&ui::App)) {
    if CLEAR_GHOST {
        runner.redraw_clearing(change);
    } else {
        runner.redraw(change);
    }
}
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
        log::debug!(
            "clock_text [sample, {call}]: {} us ({} widest {} and {})",
            t.elapsed().as_micros(),
            text.time,
            text.widest_hours,
            text.widest_minutes
        );
    }
}

/// Runs the UI on the runner: every control presses and a tap reaches the app. In the gallery
/// build, two fingers or a swipe turn the page.
fn serve(board: &mut board::Board, io: &io::Io, declared: u16) -> anyhow::Result<()> {
    let mut page = pages::Page::first();
    let first = page;
    let mut dev = Device::new(board, io, declared);
    dev.clear()?;
    let t = Instant::now();
    let make = move || {
        let began = Instant::now();
        let app = ui::app_with(fonts::strings());
        time_clock_text(&app);
        first.apply(&app);
        pages::started(&app);
        app.show().expect("the window shows");
        log::debug!("app create {} ms", began.elapsed().as_millis());
        app
    };
    let before = 0;
    let mut runner = Runner::new(E1003, ui::INK_BLEED, make, ui::controls, ui::cuts, dev)?;
    log::debug!(
        "page start -> {}: render {} ms",
        page.name(),
        runner.first_render().as_millis()
    );
    let mut looks = Looks::default();
    looks.page(before, page.name());
    looks.turn("start", t);
    runner.controller().settle();
    ota::first_frame();
    let mut live = pages::Live::new(&mut runner);
    // Both are made here and never grow: `inks` is trimmed to `RECENT`, and the runner gives at
    // most `KEPT_TIMINGS` presses at a drain.
    let mut inks = VecDeque::with_capacity(RECENT);
    let mut unlogged = Vec::with_capacity(render::KEPT_TIMINGS);
    let mut dropped = 0;
    let mut failures = 0u32;
    let mut failing = Streak::new(NOTE_EVERY);

    loop {
        if io.restart_asked() {
            say_updating(&mut runner, io);
        }
        live.poll(&mut runner, io);
        let step = match runner.step() {
            Ok(step) => step,
            Err(e) => {
                // Back off on every failure, longer as they repeat, and send the whole
                // screen only for the first few.
                failures += 1;
                match failing.failed(Instant::now()) {
                    Some(Note::First) => log::error!("panel step: {e:?}"),
                    Some(still) => log::error!("panel step: still failing, {still}"),
                    None => {}
                }
                let before = runner.looks();
                if failures <= REFRESHES {
                    match runner.refresh() {
                        Err(e) => log::error!("panel refresh: {e:?}"),
                        Ok(()) if looks.waiting.is_none() => looks.page(before, "refresh"),
                        Ok(()) => {}
                    }
                } else if failures == REFRESHES + 1 {
                    log::error!(
                        "panel step: no more whole-screen refreshes until the panel settles"
                    );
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
            if let Some(n) = failing.recovered() {
                log::info!("panel step: working again after {n} failures");
            }
            runner.drain_timings(&mut unlogged);
            // Logging holds up the UI thread, not the touch reads.
            for timing in unlogged.drain(..) {
                log_press(&timing, &mut inks);
            }
            looks.settled(&runner);
        }
        if let Some(event) = step.event.filter(|_| live.draws()) {
            live.event(page, event);
            let from = page.name();
            if page.turn(event) {
                let t = Instant::now();
                let before = runner.looks();
                runner.controller().refresh_temperature();
                redraw(&mut runner, |app| page.apply(app));
                looks.page(before, page.name());
                looks.turn(from, t);
                // Rendered by Slint and streamed to the controller, so the two overlap.
                log::debug!(
                    "page {from} -> {}: render and send {} ms{}",
                    page.name(),
                    t.elapsed().as_millis(),
                    if CLEAR_GHOST { ", clearing ghosts" } else { "" }
                );
                pages::turned(page);
            }
        }
        if step.sent || step.event.is_some() {
            continue;
        }
        // A sector a pass, only once nothing is in flight and no touch is down (a press is
        // not settled until it lifts, and a swipe is no press): an erase stops both cores.
        let idle = runner.settled() && !runner.touching();
        if idle && live.keep() {
            continue;
        }
        listen(&mut runner, if idle { live.wait() } else { BRIEFLY });
    }
}

/// The link thread restarts the device for an update once this has answered. Shows the pop-up
/// over what is showing and stays here: no page draws again, no touch reaches the runner, and
/// the events its steps give are dropped.
fn say_updating(runner: &mut Runner<ui::App, Device>, io: &io::Io) -> ! {
    let t = Instant::now();
    runner.controller().refresh_temperature();
    ui::update_notice::show_on(runner, fonts::strings());
    let (mut told, mut failed) = (false, false);
    loop {
        // A panel that fails never settles, and the link thread's wait runs out.
        if let Err(e) = runner.step()
            && !std::mem::replace(&mut failed, true)
        {
            log::error!("update pop-up: panel step: {e:?}");
        }
        if !told && runner.settled() {
            told = true;
            // Logged first: the link thread restarts on the answer.
            log::info!(
                "update pop-up: on the panel after {} ms",
                t.elapsed().as_millis()
            );
            io.restart_shown();
        }
        // The report is dropped: nothing takes a touch from here.
        let _ = runner.controller().listen(BRIEFLY);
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
    /// The page change being waited for: where from, and when it began.
    turn: Option<(&'static str, Instant)>,
    most: usize,
}

impl Looks {
    /// `before`: the runner's looks before the page's change.
    fn page(&mut self, before: usize, name: &'static str) {
        self.turn = None;
        self.waiting = Some((name, before, Instant::now()));
    }

    fn turn(&mut self, from: &'static str, began: Instant) {
        self.turn = Some((from, began));
    }

    fn settled(&mut self, runner: &Runner<ui::App, Device>) {
        let Some((name, before, at)) = self.waiting.take() else {
            return;
        };
        let taken = runner.looks() - before;
        if let Some((from, began)) = self.turn.take() {
            log::info!(
                "page {from} -> {name}: {} ms in all",
                began.elapsed().as_millis()
            );
        }
        log::debug!(
            "page looks [{name}]: {taken} prepared, settled after {} ms",
            at.elapsed().as_millis()
        );
        // A control with no look shows no press: say why, once for the page.
        let (overlapping, blank) = runner.bare();
        if overlapping > 0 {
            log::warn!(
                "page looks [{name}]: {overlapping} control(s) overlap one placed before and show no press"
            );
        }
        if blank > 0 {
            log::warn!(
                "page looks [{name}]: {blank} control(s) redraw nothing when pressed and show no press"
            );
        }
        heap::log("page rendered");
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
    log::debug!(
        "touch press [{}]: ink {} ms, shown {} ms, held {} ms, release ink {} ms, released {} ms{}{} \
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

/// How long after the UI thread starts that the `crash-test` build panics.
#[cfg(feature = "crash-test")]
const CRASH_AFTER: std::time::Duration = std::time::Duration::from_secs(20);

/// Starts a thread that panics once, [`CRASH_AFTER`] from now.
#[cfg(feature = "crash-test")]
fn crash_test() -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("crash-test".into())
        .stack_size(8 * 1024)
        .spawn(|| {
            std::thread::sleep(CRASH_AFTER);
            panic!("crash-test: the panic the build is for");
        })
        .map(drop)
}
