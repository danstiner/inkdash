//! What the link thread posts to the UI thread: the add-on's last state, as the frame it came in.

use protocol::{DashState, Read, ToDevice, decode};

/// The most bytes of one state frame, which the link keeps and the posts carry.
pub const STATE_BYTES: usize = 16 * 1024;

/// The most bytes of one bulk message (a cookbook, a recipe, in time a photo), which the link
/// keeps and the posts carry.
pub const BULK_BYTES: usize = 68 * 1024;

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
