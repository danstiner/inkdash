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

use device::Device;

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

/// Shows the gallery's first page, then changes page on a two-finger tap or a swipe.
fn gallery(
    board: &mut board::Board,
    touch: &mut touch::Touch,
    declared: u16,
) -> anyhow::Result<()> {
    let zones = Zones::default();
    let mut page = Gallery::default();
    let first = page;
    let mut dev = Device::new(board, touch, declared);

    let t = Instant::now();
    let mut pipe = Pipeline::new(E1003, ui::INK_BLEED, move || {
        let app = ui::app();
        first.apply(&app);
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

    loop {
        dev.poll(Duration::from_millis(50));
        let mut turn: Option<fn(&mut Gallery)> = None;
        while let Some(event) = dev.events.pop_front() {
            match event {
                Event::TwoFingers | Event::Swipe(Direction::Left) => turn = Some(Gallery::next),
                Event::Swipe(Direction::Right) => turn = Some(Gallery::previous),
                _ => {}
            }
        }
        if let Some(turn) = turn {
            let from = page.name();
            turn(&mut page);
            if let Err(e) = change(&mut pipe, &mut dev, &zones, page, from) {
                log::error!("page [{from} -> {}]: {e:?}", page.name());
            }
            // Touches during the flash are not page changes.
            dev.settle();
        }
    }
}

/// Draws `page` through the pipeline and sends what changed.
fn change(
    pipe: &mut Pipeline<ui::App>,
    dev: &mut Device,
    zones: &Zones,
    page: Gallery,
    from: &str,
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
    let t = Instant::now();
    for update in &updates {
        send(dev, update)?;
    }
    log::info!(
        "page [{from} -> {}]: advance {} ms ({}, {} updates), send {} ms",
        page.name(),
        advance.as_millis(),
        if whole { "whole" } else { "diff" },
        updates.len(),
        t.elapsed().as_millis()
    );
    drop(updates);
    heap::log(page.name());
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
