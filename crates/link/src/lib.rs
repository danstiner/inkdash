//! The device's rules for its connection to the add-on: what a frame means, whether the
//! add-on is lost, when to try again and what time it is.
//!
//! Nothing here does I/O or reads a clock; the caller passes in the time of each event.

#![forbid(unsafe_code)]

mod rules;

pub use rules::{Change, Changes, GRACE, Link, Status};
