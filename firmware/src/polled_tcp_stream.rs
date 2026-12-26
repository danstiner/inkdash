//! A TCP stream with an interruptible blocking read.
//!
//! [`notify`] signals an event descriptor, and [`PolledTcpStream`] reads with `poll` over the
//! socket and that descriptor, so a read that waits ends at once with `WouldBlock`. The
//! descriptor stays signalled until a read takes it, so a notify between two reads interrupts
//! the next one. Every stream shares the one descriptor.

use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::os::fd::{AsRawFd, RawFd};
use std::sync::LazyLock;
use std::time::Duration;

use esp_idf_svc::io::vfs::MountedEventfs;
use esp_idf_svc::sys;

static EVENT: LazyLock<RawFd> = LazyLock::new(|| {
    // Room for this one descriptor. Never unmounted: it lives as long as the firmware runs.
    std::mem::forget(MountedEventfs::mount(1).expect("the event descriptors mount"));
    // SAFETY: plain integers in and out.
    let fd = unsafe { sys::eventfd(0, 0) };
    assert!(fd >= 0, "eventfd: {}", io::Error::last_os_error());
    fd
});

/// Interrupts a waiting read.
pub fn notify() {
    // Added to the descriptor's count: any count above zero makes it readable.
    let one = 1u64.to_ne_bytes();
    // SAFETY: the descriptor is open for good; `one` is eight readable bytes.
    unsafe { sys::write(*EVENT, one.as_ptr().cast(), one.len()) };
}

/// A stream whose reads end at the socket's data, a [`notify`], or `timeout`.
pub struct PolledTcpStream {
    tcp: TcpStream,
    timeout_ms: i32,
}

impl PolledTcpStream {
    pub fn new(tcp: TcpStream, timeout: Duration) -> PolledTcpStream {
        let timeout_ms = i32::try_from(timeout.as_millis()).unwrap_or(i32::MAX);
        PolledTcpStream { tcp, timeout_ms }
    }
}

impl Read for PolledTcpStream {
    /// `WouldBlock` for a notify and for the timeout, as the socket gives for its own timeout.
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let entry = |fd| sys::pollfd {
            fd,
            events: sys::POLLIN as i16,
            revents: 0,
        };
        let mut fds = [entry(self.tcp.as_raw_fd()), entry(*EVENT)];
        // SAFETY: `fds` is two initialised entries.
        if unsafe { sys::poll(fds.as_mut_ptr(), 2, self.timeout_ms) } < 0 {
            return Err(io::Error::last_os_error());
        }
        // Any event on the socket, an error or a hang-up too, is for its read to report.
        if fds[0].revents != 0 {
            return self.tcp.read(buf);
        }
        if fds[1].revents != 0 {
            let mut count = [0u8; 8];
            // SAFETY: the descriptor is open for good; `count` is eight writable bytes. The
            // read clears the event.
            unsafe { sys::read(*EVENT, count.as_mut_ptr().cast(), count.len()) };
        }
        Err(io::ErrorKind::WouldBlock.into())
    }
}

impl Write for PolledTcpStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        #[cfg(feature = "bench")]
        crate::bench_boot::written();
        self.tcp.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.tcp.flush()
    }
}
