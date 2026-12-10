//! What the add-on reads at start, and its Home Assistant client.

#![forbid(unsafe_code)]

pub mod ha;
pub mod locale;
pub mod options;
pub mod server;
pub mod shape;
pub mod text;

/// The add-on's runtime: one thread, with sockets and timers.
pub fn runtime() -> std::io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()
}
