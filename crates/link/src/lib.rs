//! The device's rules for its connection to the add-on: what a frame means, whether the
//! add-on is lost, when to try again and what time it is.
//!
//! `rules` does no I/O and reads no clock; the caller passes in the time of each event.
//! `client` is the blocking loop that connects over a stream and feeds the rules.
//!
//! The state the add-on sent last is kept as bytes inside `Link` and decoded on each read, so
//! a decoded state borrows from the link and nothing is allocated per frame by this crate.
//! The WebSocket library allocates per message, which is rare: one per change.
//!
//! # Tracing
//!
//! tungstenite traces the whole upgrade request at `trace`, and that request carries the
//! token. A build that links this crate must cap `log` at `debug` in release, as the
//! add-on does (`release_max_level_debug`), and assert that at compile time. This crate
//! logs no host and no token.

#![forbid(unsafe_code)]

mod client;
mod rules;

pub use client::{End, Settings, Stored, Timing, Wifi, plain, run, session};
pub use rules::{Change, Changes, GRACE, Link, Status};
