//! The device's rules for its connection to the add-on: what a frame means, whether the
//! add-on is lost, when to try again and what time it is.
//!
//! `rules` does no I/O and reads no clock; the caller passes in the time of each event.
//! `client` is the blocking loop that feeds it.
//!
//! The last state is kept as bytes, so this crate allocates nothing per frame.
//!
//! This crate logs no host and no token, but tungstenite traces the upgrade request, token
//! included, at `trace`: a binary must cap `log` at `debug` in release and assert it.

#![forbid(unsafe_code)]

mod client;
pub mod confirm;
pub mod report;
mod rules;
mod streak;

pub use client::{End, Settings, Stored, Timing, Wifi, connected_line, plain, run, session};
pub use rules::{Change, Changes, GRACE, Link, Status, backoff};
pub use streak::{NOTE_EVERY, Note, Streak};
