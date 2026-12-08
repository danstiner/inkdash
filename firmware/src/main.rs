mod board;
mod calibrate;
mod heap;

use std::time::Instant;

use esp_idf_svc::hal::delay::{Delay, FreeRtos};
use esp_idf_svc::log::EspLogger;
use esp_idf_svc::sys;
use render::{E1003, Surface, Zones};
use slint::ComponentHandle;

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
    let drawn = std::thread::Builder::new()
        .stack_size(SLINT_STACK)
        .spawn(draw)?
        .join()
        .map_err(|_| anyhow::anyhow!("the Slint thread panicked"))?;
    if let Err(e) = drawn {
        log::error!("draw: {e:?}");
    }
    // Dropping the board would release the power rails and the buses, so main holds it.
    let (mut board, touch) = bring_up()?;
    match touch {
        Some(touch) => match calibrate::run(&mut board, &touch) {
            Ok(()) => log::info!("calibrate: done"),
            Err(e) => log::error!("calibrate: {e:?}"),
        },
        None => log::error!("calibrate: no touch controller"),
    }
    loop {
        FreeRtos::delay_ms(1000);
    }
}

/// Powers the board and logs what the temperature sensor, panel controller and touch controller report.
fn bring_up() -> anyhow::Result<(board::Board, Option<gt911::Gt911>)> {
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
        Ok(touch) => {
            match touch.report_ms(&mut board.i2c) {
                Ok(ms) => log::info!(
                    "touch: GT911 at 0x{:02x}, reports every {ms} ms",
                    touch.address
                ),
                Err(e) => log::error!("touch: report rate {e:?}"),
            }
            Some(touch)
        }
        Err(e) => {
            log::error!("touch: {e:?}");
            None
        }
    };
    heap::log("panel up");
    Ok((board, touch))
}

/// Draws the first gallery page into memory, logging the time and the RAM left after each step.
fn draw() -> anyhow::Result<()> {
    heap::log("start");

    let t = Instant::now();
    ui::fonts::install()?;
    let bytes: usize = ui::fonts::FILES.iter().map(|f| f.bytes.len()).sum();
    log::info!(
        "fonts: {} files, {bytes} bytes, installed in {} ms",
        ui::fonts::FILES.len(),
        t.elapsed().as_millis()
    );
    heap::log("fonts");

    let (name, view) = ui::views()[0];
    let t = Instant::now();
    let (surface, app) = Surface::new(E1003, ui::app);
    app.set_view(view);
    app.show()?;
    let frame = surface.render(&Zones::default());
    log::info!(
        "draw [{name}]: {} ms, {} x {}",
        t.elapsed().as_millis(),
        E1003.width,
        E1003.height
    );
    drop(frame);
    heap::log("drawn");
    Ok(())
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
