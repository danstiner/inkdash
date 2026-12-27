//! The device's rules for its connection to the add-on: what a frame means, whether the
//! add-on is lost, when to try again and what time it is.
//!
//! `rules` does no I/O and reads no clock; the caller passes in the time of each event.
//! `client` is the blocking loop that feeds it.
//!
//! A session holds the add-on's standing offer and pulls it when `may_start` allows.
//! `pull` takes an offered image into a `Target`, one request at a time; `may_start` says
//! whether the device is ready to begin.
//!
//! A session sends the device's log to the add-on when given a `Feed` over a `Logs` source,
//! one batch at a time and none during a pull.
//!
//! A session writes the UI's request from a `RequestSlot`, one at a time, and ends it at its
//! response. A cookbook or recipe frame goes to its consumer as it is heard.
//!
//! The last state is kept as bytes, so this crate allocates nothing per frame.
//!
//! This crate logs no host and no token, but tungstenite traces the upgrade request, token
//! included, at `trace`: a binary must cap `log` at `debug` in release and assert it.

#![forbid(unsafe_code)]

mod beacon;
pub mod bench_boot;
mod client;
pub mod confirm;
pub mod guard;
mod logs;
mod pack;
mod pull;
mod radio;
pub mod report;
mod request_slot;
mod restart_notice;
mod rules;
mod slot;
mod start;
mod streak;
mod ui_action;
pub mod update_boot;

pub use beacon::TimeBeacon;
pub use client::{
    End, Idle, Parts, Settings, Stored, Timing, Tray, Updates, Wifi, connected_line, offers, plain,
    run, session,
};
pub use logs::{ALLOWANCE, Feed, Logs, Mode, NoLogs, Taken};
pub use pack::{Handoff, PackTarget, Routed};
pub use pull::{Begin, Fault, Heard, Lost, Pace, Peer, Pulled, Target, pull};
pub use radio::{Radio, Running, Woke};
pub use request_slot::{Ended, RequestSlot};
pub use restart_notice::{RESTART_NOTICE_LIMIT, RestartNotice};
pub use rules::{Change, Changes, GRACE, Link, Status, backoff};
pub use slot::{BLOCK, Phases, SECTOR, SlotTarget, Spare};
pub use start::{Facts, PlugWatcher, may_start, plugged_in};
pub use streak::{NOTE_EVERY, Note, Streak};
pub use ui_action::UiAction;
