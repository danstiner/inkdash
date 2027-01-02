//! The add-on's parts: its options, Home Assistant client, shaping and device server.

#![forbid(unsafe_code)]

pub mod app;
pub mod calendar;
pub mod cooking;
pub mod devicelog;
pub mod durations;
pub mod ha;
pub mod hardcover;
pub mod home;
pub mod https;
pub mod locale;
pub mod offer;
pub mod options;
pub mod pattern;
pub mod picture;
pub mod release;
pub mod requests;
pub mod server;
pub mod shape;
pub mod showcase;
mod standalone_titlecase;
pub mod switches;
pub mod text;
pub mod thermostat;
pub mod timers;
pub mod todo;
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
