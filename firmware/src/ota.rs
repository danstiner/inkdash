//! The running slot and its version, and the confirmation that lets the bootloader keep it.

use esp_idf_svc::ota::{EspOta, SlotState};

/// Logs the running slot's label and the app's version, and the slot a rollback left behind.
pub fn log_running() {
    let slots =
        EspOta::new().and_then(|ota| Ok((ota.get_running_slot()?, ota.get_last_invalid_slot()?)));
    match slots {
        Ok((slot, invalid)) => {
            log::info!(
                "app: {}",
                slot.firmware
                    .as_ref()
                    .map_or("unknown", |f| f.version.as_str())
            );
            log::info!("ota: running from {}", slot.label);
            if let Some(invalid) = invalid {
                log::warn!("ota: {} was rolled back or never confirmed", invalid.label);
            }
        }
        Err(e) => log::error!("ota: {e:?}"),
    }
}

/// Tells the bootloader this start is healthy. A slot that was written by an update and is
/// not confirmed before the next reset is replaced by the previous one.
pub fn confirm() {
    let result = EspOta::new().and_then(|mut ota| {
        if ota.get_running_slot()?.state == SlotState::Unverified {
            ota.mark_running_slot_valid()?;
            Ok("marked valid")
        } else {
            Ok("valid already")
        }
    });
    match result {
        Ok(what) => log::info!("ota: {what}"),
        Err(e) => log::error!("ota: {e:?}"),
    }
}
