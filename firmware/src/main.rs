use std::time::Instant;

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
    std::thread::Builder::new()
        .stack_size(SLINT_STACK)
        .spawn(draw)?
        .join()
        .map_err(|_| anyhow::anyhow!("the Slint thread panicked"))?
}

/// Draws the first gallery page into memory, logging the time and the RAM left after each step.
fn draw() -> anyhow::Result<()> {
    heap("start");

    let t = Instant::now();
    ui::fonts::install()?;
    let bytes: usize = ui::fonts::FILES.iter().map(|f| f.bytes.len()).sum();
    log::info!(
        "fonts: {} files, {bytes} bytes, installed in {} ms",
        ui::fonts::FILES.len(),
        t.elapsed().as_millis()
    );
    heap("fonts");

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
    heap("drawn");
    Ok(())
}

/// Logs the free and lowest-ever free bytes of internal RAM and PSRAM.
fn heap(when: &str) {
    let (internal, psram) = (sys::MALLOC_CAP_INTERNAL, sys::MALLOC_CAP_SPIRAM);
    // SAFETY: the heap_caps_get_* calls only read allocator counters and take any capability mask.
    let (i_free, i_low, p_free, p_low) = unsafe {
        (
            sys::heap_caps_get_free_size(internal),
            sys::heap_caps_get_minimum_free_size(internal),
            sys::heap_caps_get_free_size(psram),
            sys::heap_caps_get_minimum_free_size(psram),
        )
    };
    log::info!(
        "heap [{when}]: internal free {i_free} (lowest {i_low}), psram free {p_free} (lowest {p_low})"
    );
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
