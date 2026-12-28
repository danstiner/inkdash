//! What the link thread posts to the UI thread: the add-on's last state, as the frame it came in.

use protocol::{DashState, Read, ToDevice, decode};

/// The most bytes of one state frame, which the link keeps and the posts carry: a longer one is
/// dropped. Up to 4 KiB of it is the weather page, with its alerts at their longest.
pub const STATE_BYTES: usize = 20 * 1024;

/// The most bytes of a cookbook's or a recipe's frame: the protocol's tests have the largest of
/// each, and the cookbook's is the larger. A larger frame is dropped.
pub const RESPONSE_DATA_BYTES: usize = 40 * 1024;

/// The add-on's last state, as its frame's bytes.
pub struct Update {
    pub bytes: Vec<u8>,
}

impl Update {
    /// Made once: `bytes` never grows past `STATE_BYTES`.
    pub fn new() -> Update {
        Update {
            bytes: Vec::with_capacity(STATE_BYTES),
        }
    }

    pub fn state(&self) -> Option<DashState<'_>> {
        match decode::<ToDevice>(&self.bytes) {
            Ok(Read::Message(ToDevice::State(state))) => Some(state),
            _ => None,
        }
    }
}
