//! The device's report of itself, made from the facts the firmware reads.

use protocol::{AppSlot, FRAME_LIMIT, Held, ID_LEN, Id, Report, SlotState, Using};

/// Room for any encoded report: the one frame the protocol allows a message. The largest
/// report is 73 bytes, which a test pins.
pub const REPORT_BYTES: usize = FRAME_LIMIT;

/// What the bootloader says of a slot, in the words of ESP-IDF's OTA library.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Boot {
    /// Confirmed.
    Valid,
    /// New, or booted and awaiting confirmation.
    Unverified,
    /// The bootloader keeps no state for the slot, as after a USB flash.
    Unknown,
    /// Marked invalid, or aborted: an app the bootloader will not run again.
    Invalid,
    /// The factory partition, which has no OTA state.
    Factory,
}

/// Why a report could not be made. The device has no report to send then, which is an error
/// to log, not a state to report: none of these is a slot with no rollback state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unreported {
    /// The device runs from a partition that is neither app slot.
    UnknownSlot,
    /// The descriptor has no ELF hash to take an id from.
    NoAppHash,
    /// The running slot is marked invalid or aborted. It should not be running, so what it
    /// would report is not what the bootloader will do.
    InvalidSlot,
    /// The running partition is the factory one, which has no rollback to report on.
    FactorySlot,
    /// The bootloader would not say what is running.
    Unreadable,
}

impl std::fmt::Display for Unreported {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Unreported::UnknownSlot => "running from a partition that is not an app slot",
            Unreported::NoAppHash => "the app descriptor has no ELF hash",
            Unreported::InvalidSlot => "the running slot is marked invalid or aborted",
            Unreported::FactorySlot => "running from the factory partition",
            Unreported::Unreadable => "the running slot could not be read",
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

/// The state a report gives a slot. Only what the bootloader keeps, or says it keeps none of,
/// is reported: an invalid or factory slot is [`Unreported`], never "no rollback state".
pub fn slot_state(boot: Boot) -> Result<SlotState, Unreported> {
    match boot {
        Boot::Valid => Ok(SlotState::Confirmed),
        Boot::Unverified => Ok(SlotState::Pending),
        Boot::Unknown => Ok(SlotState::NoRollbackState),
        Boot::Invalid => Err(Unreported::InvalidSlot),
        Boot::Factory => Err(Unreported::FactorySlot),
    }
}

/// The running slot's facts, read once at boot. The link reads this and never the bootloader,
/// so it never contends for the one `EspOta`. A confirmation changes the state, and
/// [`Running::confirmed`] records it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Running {
    slot: AppSlot,
    state: SlotState,
    app: Id,
}

impl Running {
    /// `label` is the running partition's, `elf_sha256` the app descriptor's, as espflash
    /// wrote it.
    pub fn new(label: &str, boot: Boot, elf_sha256: &[u8]) -> Result<Running, Unreported> {
        Ok(Running {
            slot: app_slot(label).ok_or(Unreported::UnknownSlot)?,
            state: slot_state(boot)?,
            app: app_id(elf_sha256).ok_or(Unreported::NoAppHash)?,
        })
    }

    pub fn slot(&self) -> AppSlot {
        self.slot
    }

    pub fn state(&self) -> SlotState {
        self.state
    }

    pub fn app(&self) -> Id {
        self.app
    }

    /// The bootloader now keeps the slot: a pending one is confirmed. Any other state stays.
    pub fn confirmed(&mut self) {
        if self.state == SlotState::Pending {
            self.state = SlotState::Confirmed;
        }
    }
}

/// What the firmware knows when it reports.
#[derive(Clone, Copy, Debug)]
pub struct Facts {
    pub running: Running,
    /// What the `locale` partition holds; [`Held::Checking`] before the check finishes.
    pub locale: Held,
    /// What the device draws with; `Using::BuiltIn(Why::NotSettled)` before the UI installs
    /// its fonts.
    pub using: Using,
    /// The latest battery reading, none before the first.
    pub battery: Option<battery::Battery>,
}

/// What the report says of the battery: charging when plugged in (`Battery::plugged_in`), else the percent.
/// `None` for no reading, a charger that could not be read, or no percent while unplugged.
pub fn battery_report(reading: Option<battery::Battery>) -> Option<protocol::Battery> {
    let reading = reading?;
    reading.charger?;
    if reading.plugged_in() {
        Some(protocol::Battery::Charging)
    } else {
        Some(protocol::Battery::Discharging {
            percent: reading.percent?,
        })
    }
}

pub fn report(facts: &Facts) -> Report {
    Report {
        slot: facts.running.slot,
        state: facts.running.state,
        app: facts.running.app,
        locale: facts.locale,
        using: facts.using,
        battery: battery_report(facts.battery),
    }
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

    fn running(boot: Boot) -> Result<Running, Unreported> {
        Running::new("ota_1", boot, &sha())
    }

    fn facts(running: Running) -> Facts {
        Facts {
            running,
            locale: pack(),
            using: Using::Pack,
            battery: None,
        }
    }

    #[test]
    fn the_report_is_made_from_the_firmwares_facts() {
        let sha = sha();
        assert_eq!(
            report(&facts(running(Boot::Unverified).unwrap())),
            Report {
                slot: AppSlot::Ota1,
                state: SlotState::Pending,
                app: Id::new(sha[..ID_LEN].try_into().unwrap()),
                locale: pack(),
                using: Using::Pack,
                battery: None,
            }
        );
    }

    fn reading(percent: Option<u8>, power_good: Option<bool>) -> Option<battery::Battery> {
        Some(battery::Battery {
            percent,
            charger: power_good.map(|power_good| battery::Charger {
                charging: power_good,
                full: false,
                power_good,
            }),
        })
    }

    #[test]
    fn a_charger_that_charges_without_power_good_reports_charging() {
        let odd = Some(battery::Battery {
            percent: Some(85),
            charger: Some(battery::Charger {
                charging: true,
                full: false,
                power_good: false,
            }),
        });
        assert_eq!(battery_report(odd), Some(protocol::Battery::Charging));
    }

    #[test]
    fn a_battery_is_charging_or_discharging_with_an_estimate() {
        use protocol::Battery::{Charging, Discharging};
        // Power good is charging, whatever the percent says, or whether it is known.
        assert_eq!(
            battery_report(reading(Some(100), Some(true))),
            Some(Charging)
        );
        assert_eq!(battery_report(reading(None, Some(true))), Some(Charging));
        // Unplugged, the estimate is the percent, unsmoothed.
        assert_eq!(
            battery_report(reading(Some(30), Some(false))),
            Some(Discharging { percent: 30 })
        );
        assert_eq!(
            battery_report(reading(Some(0), Some(false))),
            Some(Discharging { percent: 0 })
        );
        assert_eq!(
            battery_report(reading(Some(100), Some(false))),
            Some(Discharging { percent: 100 })
        );
    }

    #[test]
    fn what_cannot_be_told_is_not_reported() {
        assert_eq!(battery_report(None), None);
        assert_eq!(battery_report(reading(Some(78), None)), None);
        assert_eq!(battery_report(reading(None, Some(false))), None);
        assert_eq!(battery_report(reading(None, None)), None);
    }

    #[test]
    fn the_report_carries_the_battery() {
        let mut f = facts(running(Boot::Valid).unwrap());
        f.battery = reading(Some(30), Some(false));
        assert_eq!(
            report(&f).battery,
            Some(protocol::Battery::Discharging { percent: 30 })
        );
    }

    #[test]
    fn what_the_partition_lacks_and_why_the_built_in_is_used_pass_through() {
        let mut f = facts(running(Boot::Valid).unwrap());
        f.locale = Held::Invalid(Invalid::Hash);
        f.using = Using::BuiltIn(Why::NoPack);
        let r = report(&f);
        assert_eq!(r.locale, Held::Invalid(Invalid::Hash));
        assert_eq!(r.using, Using::BuiltIn(Why::NoPack));
    }

    #[test]
    fn the_app_id_is_the_hashs_first_digits() {
        assert_eq!(app_id(&sha()).unwrap().to_string(), "a0a1a2a3a4a5a6a7");
        assert_eq!(app_id(&sha()[..ID_LEN - 1]), None);
    }

    #[test]
    fn each_bootloader_state_maps_on_purpose() {
        assert_eq!(slot_state(Boot::Valid), Ok(SlotState::Confirmed));
        assert_eq!(slot_state(Boot::Unverified), Ok(SlotState::Pending));
        assert_eq!(slot_state(Boot::Unknown), Ok(SlotState::NoRollbackState));
        // These two are not "no rollback state": the device is not reported on at all.
        assert_eq!(slot_state(Boot::Invalid), Err(Unreported::InvalidSlot));
        assert_eq!(slot_state(Boot::Factory), Err(Unreported::FactorySlot));
    }

    #[test]
    fn what_cannot_be_reported_says_why() {
        let sha = sha();
        assert_eq!(
            Running::new("factory", Boot::Valid, &sha),
            Err(Unreported::UnknownSlot)
        );
        assert_eq!(
            Running::new("ota_0", Boot::Valid, &sha[..3]),
            Err(Unreported::NoAppHash)
        );
        assert_eq!(running(Boot::Invalid), Err(Unreported::InvalidSlot));
        assert_eq!(running(Boot::Factory), Err(Unreported::FactorySlot));
    }

    #[test]
    fn a_confirmation_changes_only_a_pending_slot() {
        let mut slot = running(Boot::Unverified).unwrap();
        slot.confirmed();
        assert_eq!(slot.state(), SlotState::Confirmed);
        assert_eq!(report(&facts(slot)).state, SlotState::Confirmed);
        // The rest of the snapshot is as it was.
        assert_eq!(slot.slot(), AppSlot::Ota1);
        assert_eq!(slot.app(), running(Boot::Valid).unwrap().app());
        let mut none = running(Boot::Unknown).unwrap();
        none.confirmed();
        assert_eq!(none.state(), SlotState::NoRollbackState);
    }

    /// The protocol pins this report at 73 bytes, within its frame limit; the buffer is that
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
            battery: Some(protocol::Battery::Discharging { percent: 100 }),
        };
        let mut buf = [0; REPORT_BYTES];
        let n = encode_into(&FromDevice::Report(r), &mut buf).unwrap();
        assert_eq!(n, 70);
        assert!(matches!(
            decode::<FromDevice>(&buf[..n]),
            Ok(Read::Message(FromDevice::Report(back))) if back == r
        ));
    }
}
