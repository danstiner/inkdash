//! The device's report of itself, made from the facts the firmware reads.

use protocol::{AppSlot, Battery, FRAME_LIMIT, Held, ID_LEN, Id, Report, SlotState, Using};

/// Room for any encoded report: the one frame the protocol allows a message. The largest
/// report is 72 bytes, which a test pins.
pub const REPORT_BYTES: usize = FRAME_LIMIT;

/// What the firmware reads from the bootloader, the app descriptor and the locale partition.
#[derive(Clone, Copy, Debug)]
pub struct Facts<'a> {
    /// The running partition's label.
    pub slot_label: &'a str,
    pub state: SlotState,
    /// The app descriptor's ELF SHA-256, as espflash wrote it.
    pub elf_sha256: &'a [u8],
    /// What the `locale` partition holds.
    pub locale: Held,
    /// What the device draws with.
    pub using: Using,
    /// `None` until the firmware reads the battery.
    pub battery: Option<Battery>,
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

/// An app's id: the first 16 bytes of its ELF's SHA-256.
pub fn app_id(elf_sha256: &[u8]) -> Option<Id> {
    Some(Id::new(elf_sha256.get(..ID_LEN)?.try_into().ok()?))
}

pub fn report(facts: &Facts) -> Result<Report, Unreported> {
    Ok(Report {
        slot: app_slot(facts.slot_label).ok_or(Unreported::UnknownSlot)?,
        state: facts.state,
        app: app_id(facts.elf_sha256).ok_or(Unreported::NoAppHash)?,
        locale: facts.locale,
        using: facts.using,
        battery: facts.battery,
    })
}

#[cfg(test)]
mod tests {
    use protocol::{FromDevice, Invalid, Read, TAG_MAX, Tag, Why, decode, encode_into};

    use super::*;

    fn sha() -> [u8; 32] {
        std::array::from_fn(|i| i as u8 + 0xa0)
    }

    fn pack() -> Held {
        Held::Header {
            format: 1,
            tag: Tag::new("en").unwrap(),
            id: Id::new([7; ID_LEN]),
        }
    }

    fn facts(sha: &[u8]) -> Facts<'_> {
        Facts {
            slot_label: "ota_1",
            state: SlotState::Pending,
            elf_sha256: sha,
            locale: pack(),
            using: Using::Pack,
            battery: None,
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
                app: Id::new(sha[..ID_LEN].try_into().unwrap()),
                locale: pack(),
                using: Using::Pack,
                battery: None,
            })
        );
    }

    #[test]
    fn what_the_partition_lacks_and_why_the_built_in_is_used_pass_through() {
        let sha = sha();
        let mut f = facts(&sha);
        f.locale = Held::Invalid(Invalid::Hash);
        f.using = Using::BuiltIn(Why::NoPack);
        let r = report(&f).unwrap();
        assert_eq!(r.locale, Held::Invalid(Invalid::Hash));
        assert_eq!(r.using, Using::BuiltIn(Why::NoPack));
    }

    #[test]
    fn the_app_id_is_the_hashs_first_digits() {
        assert_eq!(app_id(&sha()).unwrap().to_string(), "a0a1a2a3a4a5a6a7");
        assert_eq!(app_id(&sha()[..ID_LEN - 1]), None);
    }

    #[test]
    fn what_cannot_be_reported_says_why() {
        let sha = sha();
        let mut f = facts(&sha);
        f.slot_label = "factory";
        assert_eq!(report(&f), Err(Unreported::UnknownSlot));
        assert_eq!(report(&facts(&sha[..3])), Err(Unreported::NoAppHash));
    }

    /// The protocol pins this report at 72 bytes, within its frame limit; the buffer is that
    /// limit, so no guess of ours can fall behind.
    #[test]
    fn the_biggest_report_fits_and_reads_back() {
        let r = Report {
            slot: AppSlot::Ota1,
            state: SlotState::NoRollbackState,
            app: Id::new([0xff; ID_LEN]),
            locale: Held::Header {
                format: u16::MAX,
                tag: Tag::new(&"a".repeat(TAG_MAX)).unwrap(),
                id: Id::new([0xff; ID_LEN]),
            },
            using: Using::BuiltIn(Why::NotSettled),
            battery: Some(Battery {
                percent: 100,
                charging: true,
            }),
        };
        let mut buf = [0; REPORT_BYTES];
        let n = encode_into(&FromDevice::Report(r), &mut buf).unwrap();
        assert_eq!(n, 72);
        assert!(matches!(
            decode::<FromDevice>(&buf[..n]),
            Ok(Read::Message(FromDevice::Report(back))) if back == r
        ));
    }
}
