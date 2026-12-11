//! Capture from a Nordic Power Profiler Kit II and report energy per phase.
//!
//! `protocol` decodes the device's bytes, `session` drives it over any
//! `Read + Write` (a fake in tests), `record` writes and reads capture files,
//! `report` turns a capture and a phase list into numbers.

pub mod protocol;
pub mod record;
pub mod report;
pub mod session;
