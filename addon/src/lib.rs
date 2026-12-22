//! The add-on's parts: its options, Home Assistant client, shaping and device server.

#![forbid(unsafe_code)]

pub mod actions;
pub mod app;
pub mod calendar;
pub mod cook;
pub mod cooking;
pub mod devicelog;
pub mod durations;
pub mod ha;
pub mod home;
pub mod locale;
pub mod offer;
pub mod options;
pub mod pattern;
pub mod photo;
pub mod release;
pub mod server;
pub mod shape;
mod standalone_titlecase;
pub mod text;
pub mod update;
pub mod weather;
pub mod widgets;

/// The add-on's runtime: one thread, with sockets and timers.
pub fn runtime() -> std::io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()
}
