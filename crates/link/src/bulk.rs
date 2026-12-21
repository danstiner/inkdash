//! The last bulk message (a cookbook or a recipe) as bytes, in a buffer made at start.
//!
//! The WebSocket library's copy of the frame is copied in here, so the UI reads it where the
//! link keeps the state, and nothing allocates per message.

pub(crate) struct Bulk {
    bytes: Vec<u8>,
}

impl Bulk {
    /// Room for a frame of `capacity` bytes; with 0, every bulk message is refused.
    pub(crate) fn new(capacity: usize) -> Bulk {
        Bulk {
            bytes: Vec::with_capacity(capacity),
        }
    }

    pub(crate) fn capacity(&self) -> usize {
        self.bytes.capacity()
    }

    /// Replaces the held frame with `frame`; `false`, and the held frame untouched, when it is
    /// over the capacity.
    pub(crate) fn store(&mut self, frame: &[u8]) -> bool {
        if frame.len() > self.bytes.capacity() {
            return false;
        }
        self.bytes.clear();
        self.bytes.extend_from_slice(frame);
        true
    }

    /// Holds nothing.
    pub(crate) fn clear(&mut self) {
        self.bytes.clear();
    }

    pub(crate) fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}
