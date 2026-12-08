mod board;
mod calibrate;
mod device;
mod heap;
mod touch;

use std::time::{Duration, Instant};

use esp_idf_svc::hal::delay::{Delay, FreeRtos};
use esp_idf_svc::hal::i2c::I2cDriver;
use esp_idf_svc::log::EspLogger;
use esp_idf_svc::sys;
use render::{Direction, E1003, Event, Frame, Pipeline, Update, Zones, send};
use slint::ComponentHandle;
use ui::Gallery;

use device::{Device, Marks};

/// Slint's layout and rendering want more stack than the main task has.
const SLINT_STACK: usize = 128 * 1024;

fn main() -> anyhow::Result<()> {
    sys::link_patches();
    EspLogger::initialize_default();

    log::info!(
        "inkDash firmware {}: ESP32-S3, PSRAM {} MB, running from {}",
        env!("CARGO_PKG_VERSION"),
        // SAFETY: esp_psram_get_size has no preconditions.
        unsafe { sys::esp_psram_get_size() } / (1024 * 1024),
        running_slot()
    );
    // The thread owns the board and Slint for good: dropping the board would release the
    // power rails and the buses.
    let ran = std::thread::Builder::new()
        .stack_size(SLINT_STACK)
        .spawn(run)?
        .join()
        .map_err(|_| anyhow::anyhow!("the Slint thread panicked"))?;
    if let Err(e) = ran {
        log::error!("run: {e:?}");
    }
    loop {
        FreeRtos::delay_ms(1000);
    }
}

/// How long a finger must already be down at start to ask for the calibration page.
const HELD_WINDOW: Duration = Duration::from_millis(300);
/// Reports in that window that make a finger (the controller sends one every 10 ms).
const HELD_REPORTS: u32 = 5;

fn run() -> anyhow::Result<()> {
    heap::log("start");
    install_fonts()?;
    time_printable();

    let (mut board, touch, declared) = bring_up()?;
    let Some(mut touch) = touch else {
        log::error!("no touch controller");
        idle();
    };
    if finger_held(&mut touch, &mut board.i2c) {
        log::info!("touch: a finger is down at start; calibrating");
        match calibrate::run(&mut board, &mut touch) {
            Ok(()) => log::info!("calibrate: done"),
            Err(e) => log::error!("calibrate: {e:?}"),
        }
        idle();
    }
    if let Err(e) = gallery(&mut board, &mut touch, declared) {
        log::error!("gallery: {e:?}");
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
fn finger_held(touch: &mut touch::Touch, i2c: &mut I2cDriver<'static>) -> bool {
    let start = Instant::now();
    let mut reports = 0;
    while let Some(left) = HELD_WINDOW.checked_sub(start.elapsed()) {
        if let Ok(Some((gt911::Report::Touching { .. }, _))) = touch.next(i2c, left) {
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

/// Logs how long `ui::printable` takes on 2,000 characters of calendar-like text.
fn time_printable() {
    const LINE: &str = "Dinner with Zoë at Crème Brûlée Café – 30 °C, naïve plan… 🍷 ☕ 9:30 am\n";
    let text: String = LINE.chars().cycle().take(2000).collect();
    let t = Instant::now();
    let out = ui::printable(&text);
    log::info!(
        "printable [{} chars]: {} us ({} kept)",
        text.chars().count(),
        t.elapsed().as_micros(),
        out.chars().count()
    );
}

/// Powers the board and logs what the temperature sensor, panel controller and touch controller report.
fn bring_up() -> anyhow::Result<(board::Board, Option<touch::Touch>, u16)> {
    let mut board = board::power_up()?;
    let mut delay = Delay::new_default();

    let celsius = match sht4x::celsius(&mut board.i2c, &mut delay) {
        Ok(c) => {
            log::info!("temperature: {c:.1} C");
            c
        }
        Err(e) => {
            log::error!("temperature: {e:?}; declaring the 20 C fallback");
            20.0
        }
    };
    let declared = celsius.clamp(0.0, 50.0).round() as u16;

    let t = Instant::now();
    match board.panel.init(1400, declared) {
        Ok(info) => log::info!(
            "panel: up in {} ms, {}x{}, firmware {}, waveform {}, {declared} C declared",
            t.elapsed().as_millis(),
            info.width,
            info.height,
            info.firmware.as_str(),
            info.waveform.as_str(),
        ),
        Err(e) => log::error!("panel: {e:?}"),
    }

    let touch = match gt911::Gt911::find(&mut board.i2c) {
        Ok(gt) => board
            .touch_int
            .take()
            .ok_or_else(|| anyhow::anyhow!("touch INT pin already taken"))
            .and_then(|pin| touch::Touch::new(&mut board.i2c, pin, gt))
            .map_err(|e| log::error!("touch: {e:?}"))
            .ok(),
        Err(e) => {
            log::error!("touch: {e:?}");
            None
        }
    };
    heap::log("panel up");
    Ok((board, touch, declared))
}

/// A page of the loop: one of the gallery's, or the touch-sizes page after the last of them.
#[derive(Clone, Copy, PartialEq)]
enum Page {
    Gallery(Gallery),
    TouchSizes,
}

impl Page {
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

    fn apply(self, app: &ui::App) {
        match self {
            Page::Gallery(g) => g.apply(app),
            Page::TouchSizes => app.show_touch_sizes(),
        }
    }
}

/// Shows the gallery's first page, then changes page on a two-finger tap or a swipe. On the
/// touch-sizes page a tap goes to the live copy and the change is sent on the plain path.
fn gallery(
    board: &mut board::Board,
    touch: &mut touch::Touch,
    declared: u16,
) -> anyhow::Result<()> {
    let zones = Zones::default();
    let mut page = Page::Gallery(Gallery::default());
    let first = page;
    let mut dev = Device::new(board, touch, declared);

    let t = Instant::now();
    let mut pipe = Pipeline::new(E1003, ui::INK_BLEED, move || {
        let app = ui::app();
        first.apply(&app);
        app.on_tapped(|name| log::info!("tap hit button {name}"));
        app.show().expect("the window shows");
        app
    });
    let mut update = pipe.first(&zones);
    log_draw(page.name(), t.elapsed(), &mut update);
    heap::log("drawn");

    dev.clear()?;
    let t = Instant::now();
    send(&mut dev, &update)?;
    log::info!(
        "page [start -> {}]: send {} ms",
        page.name(),
        t.elapsed().as_millis()
    );
    drop(update);
    heap::log(page.name());
    dev.settle();

    let mut behind = false;
    loop {
        dev.poll(Duration::from_millis(50));
        let mut turn: Option<fn(&mut Page)> = None;
        let mut tap = None;
        while let Some(event) = dev.events.pop_front() {
            match event {
                Event::TwoFingers | Event::Swipe(Direction::Left) => turn = Some(Page::next),
                Event::Swipe(Direction::Right) => turn = Some(Page::previous),
                Event::Tap(at) if page == Page::TouchSizes && tap.is_none() => tap = Some(at),
                _ => {}
            }
        }
        if let Some(turn) = turn {
            let from = page.name();
            turn(&mut page);
            if let Err(e) = change(&mut pipe, &mut dev, &zones, page, from, &mut behind) {
                log::error!("page [{from} -> {}]: {e:?}", page.name());
            }
            if page == Page::TouchSizes {
                log::info!(
                    "touch-sizes: columns {:?} px, each with rows 1-5 then squares 1-3; \
                     press and release at one point; swipe or two fingers to leave",
                    ui::TOUCH_SIZES
                );
            }
            // Touches during the flash are not page changes.
            dev.settle();
        } else if let Some((x, y)) = tap {
            log_tap(x, y);
            if let Err(e) = tapped(&mut pipe, &mut dev, &zones, (x, y), &mut behind) {
                log::error!("tap ({x}, {y}): {e:?}");
            }
            dev.settle();
        }
    }
}

/// Logs what a tap at (x, y) hit on the touch-sizes page, or how far it missed.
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

/// Taps the live copy at `at`, lets the other copies learn the change, and sends it.
/// Times are from the last touching report before the lift.
fn tapped(
    pipe: &mut Pipeline<ui::App>,
    dev: &mut Device,
    zones: &Zones,
    at: (u16, u16),
    behind: &mut bool,
) -> anyhow::Result<()> {
    pipe.tap(at.0, at.1);
    let lit = pipe.next().get_lit();
    let updates = pipe.advance(|app| app.set_lit(lit.clone()), zones);
    let touched = dev.touched;
    dev.marks = Marks::default();
    send_all(pipe, dev, zones, updates, behind)?;
    match dev.marks {
        Marks {
            started: Some(started),
            ended: Some(ended),
        } => log::info!(
            "tap shown: ink {} ms after the lift, done {} ms (held {} ms)",
            started.saturating_duration_since(touched.last).as_millis(),
            ended.saturating_duration_since(touched.last).as_millis(),
            touched
                .last
                .saturating_duration_since(touched.down)
                .as_millis()
        ),
        _ => log::info!("tap shown: nothing to send"),
    }
    Ok(())
}

/// Draws `page` through the pipeline and sends what changed.
fn change(
    pipe: &mut Pipeline<ui::App>,
    dev: &mut Device,
    zones: &Zones,
    page: Page,
    from: &str,
    behind: &mut bool,
) -> anyhow::Result<()> {
    dev.refresh_temperature();
    let t = Instant::now();
    let mut updates = pipe.advance(|app| page.apply(app), zones);
    let advance = t.elapsed();
    let whole = updates.iter().any(|u| u.area == E1003.screen());
    match updates.iter_mut().find(|u| u.area == E1003.screen()) {
        Some(update) => log_draw(page.name(), advance, update),
        None => log::info!(
            "draw [{}]: {} ms, no hash (not drawn whole)",
            page.name(),
            advance.as_millis()
        ),
    }
    let (t, count) = (Instant::now(), updates.len());
    send_all(pipe, dev, zones, updates, behind)?;
    log::info!(
        "page [{from} -> {}]: advance {} ms ({}, {count} updates), send {} ms",
        page.name(),
        advance.as_millis(),
        if whole { "whole" } else { "diff" },
        t.elapsed().as_millis()
    );
    heap::log(page.name());
    Ok(())
}

/// Sends what `advance` gave. The pipeline's frame already holds it, so when a send fails the
/// panel is `behind` the frame, and stays so until a whole screen arrives: one is sent at once,
/// and again in place of the next updates if that fails too.
fn send_all(
    pipe: &mut Pipeline<ui::App>,
    dev: &mut Device,
    zones: &Zones,
    updates: Vec<Update>,
    behind: &mut bool,
) -> anyhow::Result<()> {
    if !*behind {
        let Some(e) = updates.iter().find_map(|u| send(dev, u).err()) else {
            return Ok(());
        };
        log::error!("send: {e:?}; sending the whole screen");
    }
    *behind = true;
    // Before the whole screen is drawn: there is not room for both.
    drop(updates);
    send(dev, &pipe.first(zones))?;
    *behind = false;
    Ok(())
}

/// Logs the draw time and the pixel hash of a whole-screen update.
fn log_draw(name: &str, took: Duration, update: &mut Update) {
    let frame = Frame {
        panel: E1003,
        levels: std::mem::take(&mut update.levels),
    };
    log::info!(
        "draw [{name}]: {} ms, hash {:08x}",
        took.as_millis(),
        frame.hash()
    );
    let bands: Vec<String> = frame
        .band_hashes(108)
        .iter()
        .map(|h| format!("{h:08x}"))
        .collect();
    log::info!("bands [{name}]: {}", bands.join(" "));
    update.levels = frame.levels;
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
