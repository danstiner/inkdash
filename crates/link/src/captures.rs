//! Answering the add-on's request for a screen capture, a part at a time.

use protocol::{Capture, Captured, FromDevice, PIECE_MAX, Part, encode_into};

/// A device's screen capture, as the session sends it. The session tells the source a request
/// arrived, then asks for its parts one by one; each is encoded before the source is asked
/// again, so the source may reuse what the last one borrowed.
pub trait Captures {
    /// The add-on asked for a capture, named `id` in the answer. The source starts making one.
    fn request(&mut self, id: u32);

    /// The next part of the capture, or `None` when none is ready. A capture is a
    /// [`Part::Begin`], pieces, then a [`Part::End`], or a [`Part::Failed`] at any point; the
    /// capture is over once the source has returned an `End` or a `Failed`.
    fn next(&mut self) -> Option<Part<'_>>;

    /// The capture stops before its end because the connection ended. The source stops making
    /// it.
    fn abandon(&mut self);
}

/// What a session needs to answer capture requests: the source, and the id of the capture in
/// progress. It lives across connections. Its buffer is made once.
pub struct CaptureFeed<C> {
    source: C,
    /// The frame being sent.
    buf: Vec<u8>,
    /// The capture in progress.
    id: Option<u32>,
}

/// The room a frame needs beyond its piece: the envelope and the numbers.
const FRAME_EXTRA: usize = 64;

/// Why a capture ends when its source gave a part the protocol cannot carry.
const FAULT: &str = "capture source fault";

impl<C: Captures> CaptureFeed<C> {
    pub fn new(source: C) -> Self {
        CaptureFeed {
            source,
            buf: vec![0; PIECE_MAX + FRAME_EXTRA],
            id: None,
        }
    }

    /// The add-on's request. One capture runs at a time: a request while one is in progress is
    /// ignored.
    pub fn requested(&mut self, request: Capture) {
        if let Some(id) = self.id {
            log::warn!("capture {} ignored: {id} is in progress", request.id);
            return;
        }
        log::info!("capture {} requested", request.id);
        self.id = Some(request.id);
        self.source.request(request.id);
    }

    /// The frame to send on this pass, if the capture in progress has a part ready. Nothing is
    /// allocated: the frame is in the feed's buffer until the next call.
    pub fn part(&mut self) -> Option<&[u8]> {
        let id = self.id?;
        let part = self.source.next()?;
        let over = match part {
            Part::End { .. } => Some("sent"),
            Part::Failed(_) => Some("failed"),
            _ => None,
        };
        let sent = encode_into(&FromDevice::Captured(Captured { id, part }), &mut self.buf);
        let len = match sent {
            Ok(len) => len,
            Err(_) => {
                log::error!("link: the capture source gave a part the protocol cannot carry");
                self.source.abandon();
                let fault = Captured {
                    id,
                    part: Part::Failed(FAULT),
                };
                self.id = None;
                return encode_into(&FromDevice::Captured(fault), &mut self.buf)
                    .ok()
                    .map(|len| &self.buf[..len]);
            }
        };
        match over {
            Some(how) => {
                log::info!("capture {id} {how}");
                self.id = None;
            }
            None => log::trace!("capture {id}: a part"),
        }
        Some(&self.buf[..len])
    }

    /// The connection ended: a capture in progress is abandoned.
    pub fn abandon(&mut self) {
        if let Some(id) = self.id.take() {
            log::info!("capture {id} abandoned");
            self.source.abandon();
        }
    }
}

impl CaptureFeed<NoCaptures> {
    /// A feed whose device cannot capture: it answers each request with a failure.
    pub fn off() -> Self {
        CaptureFeed {
            source: NoCaptures { asked: false },
            buf: vec![0; FRAME_EXTRA + protocol::REASON_MAX],
            id: None,
        }
    }
}

/// A device that cannot capture its screen.
pub struct NoCaptures {
    asked: bool,
}

impl Captures for NoCaptures {
    fn request(&mut self, _: u32) {
        self.asked = true;
    }

    fn next(&mut self) -> Option<Part<'_>> {
        self.asked.then(|| {
            self.asked = false;
            Part::Failed("no capture on this device")
        })
    }

    fn abandon(&mut self) {
        self.asked = false;
    }
}
