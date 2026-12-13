//! The device's rules for its connection to the add-on: what a frame means, whether the
//! add-on is lost, when to try again and what time it is.
//!
//! `rules` and `session` do no I/O and read no clock; the caller passes in the time of each
//! event. `client` is the blocking loop that feeds them.
//!
//! A session holds the add-on's standing offer and pulls it when `may_start` allows, a chunk
//! per step. `pull` takes an offered image into a `Target`, one request at a time; `may_start`
//! says whether the device is ready to begin.
//!
//! The last state is kept as bytes, so this crate allocates nothing per frame.
//!
//! This crate logs no host and no token, but tungstenite traces the upgrade request, token
//! included, at `trace`: a binary must cap `log` at `debug` in release and assert it.

#![forbid(unsafe_code)]

mod client;
pub mod confirm;
mod pull;
pub mod report;
mod rules;
mod session;
mod start;
mod streak;

pub use client::{End, Settings, Stored, Timing, Wifi, connected_line, plain, run, session};
pub use pull::{Begin, Fault, Heard, Lost, Pace, Peer, Pulled, Target, pull};
pub use rules::{Change, Changes, GRACE, Link, Status, backoff};
pub use session::{Dead, Event, Idle, Says, Session, Updates};
pub use start::{Facts, may_start};
pub use streak::{NOTE_EVERY, Note, Streak};
