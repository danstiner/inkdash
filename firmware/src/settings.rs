//! The device's settings in NVS, namespace `inkdash`. The key names live here and nowhere else
//! in the firmware, so a later writer shares them with the reader.
//! `scripts/provision.sh` writes the same names from outside; keep the two in step.

use esp_idf_svc::nvs::{EspNvs, EspNvsPartition, NvsDefault};
use esp_idf_svc::sys::{ESP_ERR_NVS_NOT_FOUND, EspError};
use link::{Settings, Stored, Wifi};
use protocol::Secret;

pub const NAMESPACE: &str = "inkdash";
/// The layout of the keys below.
const LAYOUT_KEY: &str = "v";
const LAYOUT: u8 = 1;
const SSID: &str = "ssid";
const PASSWORD: &str = "psk";
const HOST: &str = "host";
const PORT: &str = "port";
const TOKEN: &str = "token";
/// A pinned certificate, as a blob.
const PIN: &str = "pin";

/// Reads the settings. Each group is there only when all of its keys are.
pub fn load() -> Result<Stored, EspError> {
    let partition = EspNvsPartition::<NvsDefault>::take()?;
    let nvs = match EspNvs::new(partition, NAMESPACE, false) {
        Ok(nvs) => nvs,
        // Read-only open of a namespace nothing was ever written to.
        Err(e) if e.code() == ESP_ERR_NVS_NOT_FOUND => return Ok(Stored::default()),
        Err(e) => return Err(e),
    };
    if nvs.get_u8(LAYOUT_KEY)? != Some(LAYOUT) {
        return Ok(Stored::default());
    }
    Ok(Stored {
        wifi: wifi(&nvs)?,
        addon: addon(&nvs)?,
    })
}

fn wifi(nvs: &EspNvs<NvsDefault>) -> Result<Option<Wifi>, EspError> {
    let (Some(name), Some(password)) = (string(nvs, SSID)?, string(nvs, PASSWORD)?) else {
        return Ok(None);
    };
    Ok(Some(Wifi {
        name: Secret::new(name),
        password: Secret::new(password),
    }))
}

fn addon(nvs: &EspNvs<NvsDefault>) -> Result<Option<Settings>, EspError> {
    let (Some(host), Some(port), Some(token)) =
        (string(nvs, HOST)?, nvs.get_u16(PORT)?, string(nvs, TOKEN)?)
    else {
        return Ok(None);
    };
    let pin = match nvs.blob_len(PIN)? {
        Some(len) => {
            let mut buf = vec![0; len];
            nvs.get_blob(PIN, &mut buf)?.map(<[u8]>::to_vec)
        }
        None => None,
    };
    Ok(Some(Settings {
        host,
        port,
        token: Secret::new(token),
        pin,
        // `net` names the device from its MAC address once the radio is up.
        device: String::new(),
        firmware: env!("CARGO_PKG_VERSION").to_string(),
    }))
}

fn string(nvs: &EspNvs<NvsDefault>, key: &str) -> Result<Option<String>, EspError> {
    let Some(len) = nvs.str_len(key)? else {
        return Ok(None);
    };
    let mut buf = vec![0; len];
    Ok(nvs.get_str(key, &mut buf)?.map(str::to_string))
}

/// What the log says: the groups that are there, or are not, and never a value.
pub fn describe(stored: &Stored) -> String {
    let missing: Vec<&str> = [
        ("wifi", stored.wifi.is_none()),
        ("addon", stored.addon.is_none()),
    ]
    .into_iter()
    .filter_map(|(group, absent)| absent.then_some(group))
    .collect();
    if !missing.is_empty() {
        return format!("missing ({})", missing.join(", "));
    }
    match &stored.addon {
        Some(Settings { pin: Some(_), .. }) => "present, pinned".to_string(),
        _ => "present".to_string(),
    }
}
