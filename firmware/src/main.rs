use esp_idf_svc::log::EspLogger;
use esp_idf_svc::sys;

fn main() -> anyhow::Result<()> {
    sys::link_patches();
    EspLogger::initialize_default();

    let psram_mb = unsafe { sys::esp_psram_get_size() } / (1024 * 1024);
    let partition = unsafe { sys::esp_ota_get_running_partition() };
    let slot = if partition.is_null() {
        "unknown".to_string()
    } else {
        let label = unsafe { &(*partition).label };
        let bytes: Vec<u8> = label.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
        String::from_utf8_lossy(&bytes).into_owned()
    };

    log::info!(
        "inkDash firmware {}: ESP32-S3, PSRAM {psram_mb} MB, running from {slot}",
        env!("CARGO_PKG_VERSION")
    );
    Ok(())
}
