//! The link's stream, whose read also ends when the UI puts an `Act` in the outbox.
//!
//! A pass of the session can sit in a read for the whole read timeout. The UI signals an event
//! descriptor after each `put`, and [`Waking`] reads with `poll` over the socket and that
//! descriptor, so the pass ends at once and writes the `Act`.

use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::os::fd::{AsRawFd, RawFd};
use std::sync::Arc;
use std::time::Duration;

use esp_idf_svc::io::vfs::MountedEventfs;
use esp_idf_svc::sys;

/// An event descriptor: `signal` makes it readable, and the read that sees it clears it.
pub struct Event {
    fd: RawFd,
    _mounted: MountedEventfs,
}

impl Event {
    pub fn new() -> io::Result<Event> {
        let mounted = MountedEventfs::mount(1).map_err(io::Error::other)?;
        // SAFETY: plain integers in and out; the descriptor is owned by the value built below.
        let fd = unsafe { sys::eventfd(0, 0) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Event {
            fd,
            _mounted: mounted,
        })
    }

    /// Ends the read that waits, or the next one.
    pub fn signal(&self) {
        let one = 1u64.to_ne_bytes();
        // SAFETY: `fd` is open; `one` is eight readable bytes.
        let n = unsafe { sys::write(self.fd, one.as_ptr().cast(), one.len()) };
        if n < 0 {
            log::warn!("link wake failed: {}", io::Error::last_os_error());
        }
    }

    /// Whether the signal was cleared.
    fn clear(&self) -> bool {
        let mut count = [0u8; 8];
        // SAFETY: `fd` is open; `count` is eight writable bytes.
        let n = unsafe { sys::read(self.fd, count.as_mut_ptr().cast(), count.len()) };
        n == count.len() as isize
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: `fd` is ours and open, and nothing uses it after this.
        unsafe { sys::close(self.fd) };
    }
}

/// What a wait ended on.
enum Ready {
    Socket,
    Event,
    Nothing,
}

/// A stream whose reads end at the socket's data, the event, or the socket's read timeout.
pub struct Waking {
    tcp: TcpStream,
    event: Option<Arc<Event>>,
    timeout: Option<Duration>,
}

impl Waking {
    /// `tcp` has its read timeout set already. Without an `event` it reads as the socket does.
    pub fn new(tcp: TcpStream, event: Option<Arc<Event>>) -> io::Result<Waking> {
        let timeout = tcp.read_timeout()?;
        Ok(Waking {
            tcp,
            event,
            timeout,
        })
    }

    fn wait(&self) -> io::Result<Ready> {
        let entry = |fd| sys::pollfd {
            fd,
            events: sys::POLLIN as i16,
            revents: 0,
        };
        let mut fds = [entry(self.tcp.as_raw_fd()), entry(0)];
        let mut count = 1;
        if let Some(event) = &self.event {
            fds[1] = entry(event.fd);
            count = 2;
        }
        // Rounded up: a wait is never shorter than the timeout the socket was given.
        let ms = self.timeout.map_or(-1, |t| {
            t.as_micros().div_ceil(1000).min(i32::MAX as u128) as i32
        });
        // SAFETY: `fds` starts with `count` initialised entries.
        let n = unsafe { sys::poll(fds.as_mut_ptr(), count, ms) };
        match n {
            ..0 => Err(io::Error::last_os_error()),
            // Any event on the socket, an error or a hang-up too, is for its read to report.
            _ if fds[0].revents != 0 => Ok(Ready::Socket),
            _ if count == 2 && fds[1].revents != 0 => Ok(Ready::Event),
            _ => Ok(Ready::Nothing),
        }
    }
}

impl Read for Waking {
    /// `WouldBlock` for a wake and for the timeout, as the socket gives for the timeout.
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self.wait()? {
            Ready::Socket => self.tcp.read(buf),
            Ready::Event => {
                // A signal that cannot be cleared would end every read at once: leave the
                // event, and read the socket alone for this connection.
                if self.event.as_ref().is_some_and(|event| !event.clear()) {
                    log::warn!("link wake: the event cannot be cleared; reading without it");
                    self.event = None;
                }
                Err(io::ErrorKind::WouldBlock.into())
            }
            Ready::Nothing => Err(io::ErrorKind::WouldBlock.into()),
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
