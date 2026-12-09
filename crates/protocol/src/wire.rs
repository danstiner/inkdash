use crate::{UtcMillis, Version};

/// Seconds between heartbeats when nothing else is sent.
pub const HEARTBEAT_S: u64 = 60;

/// The add-on's clock when it sent a message, and that moment as it reads locally.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp<'a> {
    pub at: UtcMillis,
    pub time: &'a str,
    pub day: &'a str,
}

/// What a device says about itself when it connects, as request headers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hello {
    pub protocol: Version,
    /// An id that stays the same for one device.
    pub device: String,
    pub firmware: String,
}

const H_PROTOCOL: &str = "X-Inkdash-Protocol";
const H_DEVICE: &str = "X-Inkdash-Device";
const H_FIRMWARE: &str = "X-Inkdash-Firmware";

impl Hello {
    pub fn headers(&self) -> [(&'static str, String); 3] {
        [
            (H_PROTOCOL, self.protocol.to_string()),
            (H_DEVICE, self.device.clone()),
            (H_FIRMWARE, self.firmware.clone()),
        ]
    }

    /// `get` looks a header up by name and must ignore case, as HTTP header names do.
    /// `None` when a header is missing, `device` is empty or the version does not parse.
    pub fn from_headers<'a>(get: impl Fn(&str) -> Option<&'a str>) -> Option<Hello> {
        let (major, minor) = get(H_PROTOCOL)?.split_once('.')?;
        let device = get(H_DEVICE).filter(|d| !d.is_empty())?;
        Some(Hello {
            protocol: Version {
                major: major.parse().ok()?,
                minor: minor.parse().ok()?,
            },
            device: device.to_owned(),
            firmware: get(H_FIRMWARE)?.to_owned(),
        })
    }
}
