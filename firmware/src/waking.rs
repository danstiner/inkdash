//! The link's stream, whose read also ends when the UI has something to send.
//!
//! A pass of the session can sit in a read for the whole read timeout. [`wake`] signals an
//! event descriptor, and [`Waking`] reads with `poll` over the socket and that descriptor, so
//! the pass ends at once and the next writes what waits.

use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::os::fd::{AsRawFd, RawFd};
use std::sync::LazyLock;
use std::time::Duration;

use esp_idf_svc::io::vfs::MountedEventfs;
use esp_idf_svc::sys;

/// The event descriptor, or none if the system could not make one: a read then ends with the
/// socket alone, and what waits leaves with the read timeout.
static EVENT: LazyLock<Option<RawFd>> = LazyLock::new(|| {
    event()
        .inspect_err(|e| log::error!("link wake: {e}; the link sends at its read timeout"))
        .ok()
});

fn event() -> io::Result<RawFd> {
    // Never unmounted: the descriptor lives as long as the firmware runs.
    std::mem::forget(MountedEventfs::mount(1).map_err(io::Error::other)?);
    // SAFETY: plain integers in and out.
    let fd = unsafe { sys::eventfd(0, 0) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(fd)
}

/// Ends the link's read that waits, or its next one.
pub fn wake() {
    let Some(fd) = *EVENT else { return };
    let one = 1u64.to_ne_bytes();
    // SAFETY: `fd` is open for good; `one` is eight readable bytes.
    let n = unsafe { sys::write(fd, one.as_ptr().cast(), one.len()) };
    if n < 0 {
        log::warn!("link wake failed: {}", io::Error::last_os_error());
    }
}

/// A stream whose reads end at the socket's data, a [`wake`], or the socket's read timeout.
pub struct Waking {
    tcp: TcpStream,
    event: Option<RawFd>,
    timeout: Option<Duration>,
}

impl Waking {
    /// `tcp` has its read timeout set already.
    pub fn new(tcp: TcpStream) -> io::Result<Waking> {
        let timeout = tcp.read_timeout()?;
        Ok(Waking {
            tcp,
            event: *EVENT,
            timeout,
        })
    }

    /// Waits for the socket or the event; whether it was the socket.
    fn socket_ready(&mut self) -> io::Result<bool> {
        let entry = |fd| sys::pollfd {
            fd,
            events: sys::POLLIN as i16,
            revents: 0,
        };
        let mut fds = [entry(self.tcp.as_raw_fd()), entry(self.event.unwrap_or(0))];
        let count = 1 + u32::from(self.event.is_some());
        // Rounded up: a wait is never shorter than the timeout the socket was given.
        let ms = self.timeout.map_or(-1, |t| {
            t.as_micros().div_ceil(1000).min(i32::MAX as u128) as i32
        });
        // SAFETY: `fds` starts with `count` initialised entries.
        if unsafe { sys::poll(fds.as_mut_ptr(), count, ms) } < 0 {
            return Err(io::Error::last_os_error());
        }
        // Any event on the socket, an error or a hang-up too, is for its read to report.
        if fds[0].revents != 0 {
            return Ok(true);
        }
        if fds[1].revents != 0 {
            let mut count = [0u8; 8];
            // SAFETY: the descriptor is open for good; `count` is eight writable bytes.
            let n = unsafe { sys::read(fds[1].fd, count.as_mut_ptr().cast(), count.len()) };
            // A signal that cannot be cleared would end every read at once: read the socket
            // alone for this connection.
            if n != count.len() as isize {
                log::warn!("link wake: the event cannot be cleared; reading without it");
                self.event = None;
            }
        }
        Ok(false)
    }
}

impl Read for Waking {
    /// `WouldBlock` for a wake and for the timeout, as the socket gives for the timeout.
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.socket_ready()? {
            self.tcp.read(buf)
        } else {
            Err(io::ErrorKind::WouldBlock.into())
        }
    }
}

impl Write for Waking {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        #[cfg(feature = "bench")]
        crate::bench_boot::written();
        self.tcp.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.tcp.flush()
    }
}
