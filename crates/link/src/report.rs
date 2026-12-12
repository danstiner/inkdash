//! The device's report of itself, made from the facts the firmware reads.

use protocol::{AppSlot, Report, SlotState};

/// Room for any encoded report: the envelope and seven fields, five of them 8-byte numbers.
pub const REPORT_BYTES: usize = 48;

/// What the firmware reads from the bootloader, the app descriptor and the fonts.
#[derive(Clone, Copy, Debug)]
pub struct Facts<'a> {
    /// The running partition's label.
    pub slot_label: &'a str,
    pub state: SlotState,
    /// The app descriptor's ELF SHA-256, as espflash wrote it.
    pub elf_sha256: &'a [u8],
    pub fonts_wanted: u64,
    pub fonts_found: Option<u64>,
    pub fonts_in_use: bool,
    pub fonts_staged: Option<u64>,
}

/// Why a report could not be made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unreported {
    /// The device runs from a partition that is neither app slot.
    UnknownSlot,
    /// The descriptor has no ELF hash to take an id from.
    NoAppHash,
}

impl std::fmt::Display for Unreported {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Unreported::UnknownSlot => "running from a partition that is not an app slot",
            Unreported::NoAppHash => "the app descriptor has no ELF hash",
        })
    }
}

/// The app slot `label` names.
pub fn app_slot(label: &str) -> Option<AppSlot> {
    match label {
        "ota_0" => Some(AppSlot::Ota0),
        "ota_1" => Some(AppSlot::Ota1),
        _ => None,
    }
}

/// An app's id: the first 8 bytes of its ELF's SHA-256, big-endian, so its hex is the hash's
/// first 16 digits.
pub fn app_id(elf_sha256: &[u8]) -> Option<u64> {
    Some(u64::from_be_bytes(elf_sha256.get(..8)?.try_into().ok()?))
}

pub fn report(facts: &Facts) -> Result<Report, Unreported> {
    Ok(Report {
        slot: app_slot(facts.slot_label).ok_or(Unreported::UnknownSlot)?,
        state: facts.state,
        app: app_id(facts.elf_sha256).ok_or(Unreported::NoAppHash)?,
        fonts_wanted: facts.fonts_wanted,
        fonts_found: facts.fonts_found,
        fonts_in_use: facts.fonts_in_use,
        fonts_staged: facts.fonts_staged,
    })
}

#[cfg(test)]
mod tests {
    use protocol::{FromDevice, Read, decode, encode_into};

    use super::*;

    fn sha() -> [u8; 32] {
        std::array::from_fn(|i| i as u8 + 0xa0)
    }

    fn facts(sha: &[u8]) -> Facts<'_> {
        Facts {
            slot_label: "ota_1",
            state: SlotState::Pending,
            elf_sha256: sha,
            fonts_wanted: 0x0123_4567_89ab_cdef,
            fonts_found: Some(0xfedc_ba98_7654_3210),
            fonts_in_use: false,
            fonts_staged: None,
        }
    }

    #[test]
    fn the_report_is_made_from_the_firmwares_facts() {
        let sha = sha();
        assert_eq!(
            report(&facts(&sha)),
            Ok(Report {
                slot: AppSlot::Ota1,
                state: SlotState::Pending,
                app: 0xa0a1_a2a3_a4a5_a6a7,
                fonts_wanted: 0x0123_4567_89ab_cdef,
                fonts_found: Some(0xfedc_ba98_7654_3210),
                fonts_in_use: false,
                fonts_staged: None,
            })
        );
    }

    #[test]
    fn the_app_id_is_the_hashs_first_digits() {
        assert_eq!(
            format!("{:016x}", app_id(&sha()).unwrap()),
            "a0a1a2a3a4a5a6a7"
        );
        assert_eq!(app_id(&sha()[..7]), None);
    }

    #[test]
    fn what_cannot_be_reported_says_why() {
        let sha = sha();
        let mut f = facts(&sha);
        f.slot_label = "factory";
        assert_eq!(report(&f), Err(Unreported::UnknownSlot));
        assert_eq!(report(&facts(&sha[..3])), Err(Unreported::NoAppHash));
    }

    #[test]
    fn the_biggest_report_fits_and_reads_back() {
        let r = Report {
            slot: AppSlot::Ota1,
            state: SlotState::NoRollbackState,
            app: u64::MAX,
            fonts_wanted: u64::MAX,
            fonts_found: Some(u64::MAX),
            fonts_in_use: true,
            fonts_staged: Some(u64::MAX),
        };
        let mut buf = [0; REPORT_BYTES];
        let n = encode_into(&FromDevice::Report(r), &mut buf).unwrap();
        assert!(n > REPORT_BYTES - 8, "the buffer is far too large: {n}");
        assert!(matches!(
            decode::<FromDevice>(&buf[..n]),
            Ok(Read::Message(FromDevice::Report(back))) if back == r
        ));
    }
}
