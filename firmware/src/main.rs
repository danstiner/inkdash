use esp_idf_svc::log::EspLogger;
use esp_idf_svc::sys;

fn main() -> anyhow::Result<()> {
    sys::link_patches();
    EspLogger::initialize_default();

    // SAFETY: esp_psram_get_size has no preconditions.
    let psram_mb = unsafe { sys::esp_psram_get_size() } / (1024 * 1024);
    // SAFETY: esp_ota_get_running_partition returns a pointer into ESP-IDF's static
    // partition table, or null; null is handled below.
    let partition = unsafe { sys::esp_ota_get_running_partition() };
    let slot = if partition.is_null() {
        "unknown".to_string()
    } else {
        // SAFETY: partition is non-null and points to a static entry; label is a fixed
        // 17-byte array and the read stays within it.
        let label = unsafe { &(*partition).label };
        let bytes: Vec<u8> = label.iter().take_while(|&&c| c != 0).copied().collect();
        String::from_utf8_lossy(&bytes).into_owned()
    };

    log::info!(
        "inkDash firmware {}: ESP32-S3, PSRAM {psram_mb} MB, running from {slot}",
        env!("CARGO_PKG_VERSION")
    );
    Ok(())
}
