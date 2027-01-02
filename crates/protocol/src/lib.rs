//! What the Home Assistant add-on and the device share: the state the add-on sends, the
//! device's hello and report, the messages that move an update, and the protocol version.

#![forbid(unsafe_code)]

mod action;
mod build;
pub mod calendar;
/// Public as a module: its `Recipe` and `Entry` are the cook pages', not the dashboard's.
pub mod cooking;
mod list;
mod locale;
mod log;
mod request;
mod secret;
mod showcase;
mod state;
mod thermostat;
mod time;
mod timer;
mod todo;
mod update;
/// Public as a module: its `Day` is a forecast day, not the clock's [`Day`].
pub mod weather;
mod wire;

pub use action::{ACTIONS_MAX, Action, Actions, SWITCH_NAME_MAX, Switch, SwitchIcon};
pub use build::{BUILD_MAX, Build};
pub use list::{Item, List};
pub use locale::{
    ClockFormat, HourFormat, Locale, Period, Periods, Temperature, TemperatureScale, TimeFormat,
    write_time,
};
pub use log::{LOG_MAX, Log, Logged, Record, Records};
pub use request::{ETag, Request, RequestKind, RequestResult, Response, ShortName};
pub use secret::Secret;
pub use showcase::{
    PICTURE_MESSAGE_MAX, PICTURE_PIXELS_MAX, Picture, PictureId, SHOWCASE_CAPTION_MAX,
    SHOWCASE_TITLE_MAX, Showcase,
};
pub use state::{Clock, Context, DashState, Day, LayoutId, Slot, SlotId, Slots, Widget, overview};
pub use thermostat::{READINGS_MAX, Setpoint, Thermostat, ThermostatState};
pub use time::{Date, TimeZone, TimeZoneChange, UtcMillis, UtcSeconds};
pub use timer::{TIMER_NAME_MAX, TIMERS_MAX, Timer, TimerState, Timers};
pub use todo::{Due, TODO_DUE_MAX, TODO_TITLE_MAX, TODOS_MAX, Todo, TodoList};
pub use update::{
    AppSlot, Battery, CHUNK, Chunk, Held, ID_LEN, Id, Invalid, Kind, Offer, Outcome, Reason,
    Report, SlotState, TAG_MAX, Tag, Using, Verdict, Want, Why,
};
pub use wire::{
    ADDON_HEADER, EncodeError, Error, FromDevice, Hello, Message, Read, ToDevice, decode, encode,
    encode_into, is_chunk,
};

/// The most one message may take to be sure of crossing a low-power radio in one frame: a
/// Zigbee frame with network security and a manufacturer-specific ZCL header leaves 76
/// bytes of the 127. Thread carries it in at most two fragments.
pub const FRAME_LIMIT: usize = 76;

/// What a small message should stay under: one Thread frame (127 bytes, minus MAC and link
/// security, compressed IPv6 to an off-mesh address, UDP, CoAP and a relay's mesh header) leaves 58.
pub const FRAME_TARGET: usize = 58;

/// The protocol version.
///
/// A minor change only adds things an older reader can ignore.
/// A major change is anything else; readers only read their own major.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Version {
    pub major: u16,
    pub minor: u16,
}

/// The version this build writes.
pub const CURRENT: Version = Version { major: 1, minor: 0 };

impl Version {
    /// Whether this version can read data written at `written`: same major.
    pub fn can_read(self, written: Version) -> bool {
        self.major == written.major
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_its_own_version() {
        assert!(CURRENT.can_read(CURRENT));
    }

    #[test]
    fn reads_any_minor_of_its_major() {
        let v1_0 = Version { major: 1, minor: 0 };
        let v1_3 = Version { major: 1, minor: 3 };
        assert!(v1_0.can_read(v1_3) && v1_3.can_read(v1_0));
    }

    #[test]
    fn does_not_read_another_major() {
        let v1 = Version { major: 1, minor: 5 };
        let v2 = Version { major: 2, minor: 0 };
        assert!(!v1.can_read(v2) && !v2.can_read(v1));
    }

    #[test]
    fn displays_as_major_dot_minor() {
        assert_eq!(Version { major: 1, minor: 2 }.to_string(), "1.2");
    }
}
