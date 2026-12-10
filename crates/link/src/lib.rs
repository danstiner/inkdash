//! The device's rules for its connection to the add-on: what a frame means, whether the
//! add-on is lost, when to try again and what time it is.
//!
//! `rules` does no I/O and reads no clock; the caller passes in the time of each event.
//! `client` is the blocking loop that connects over a stream and feeds the rules.
//!
//! `Link` keeps the add-on's last state as bytes and decodes it on each read, so a decoded
//! state borrows from the link and this crate allocates nothing per frame. The WebSocket
//! library allocates per message.
//!
//! # Tracing
//!
//! tungstenite traces the whole upgrade request, token included, at `trace`. A binary that
//! links this crate must cap `log` at `debug` in release (`release_max_level_debug`) and
//! assert the cap at compile time, as the add-on does. This crate logs no host and no token.

#![forbid(unsafe_code)]

mod client;
mod rules;

pub use client::{End, Settings, Stored, Timing, Wifi, plain, run, session};
pub use rules::{Change, Changes, GRACE, Link, Status};
