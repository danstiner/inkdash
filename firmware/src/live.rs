//! What the link thread posts to the UI thread: the add-on's last state, as the frame it came in.

use protocol::{DashState, Read, ToDevice, UtcMillis, decode};
use ui::dashboard::Heard;

/// The most bytes of one state frame, which the link keeps and the posts carry.
pub const STATE_BYTES: usize = 16 * 1024;

/// What the link thread knows of the add-on: its last state's frame and how it stands.
pub struct Update {
    pub bytes: Vec<u8>,
    pub heard: Heard,
    pub last_heard: Option<UtcMillis>,
}

impl Update {
    /// Made once: `bytes` never grows past `STATE_BYTES`.
    pub fn new() -> Update {
        Update {
            bytes: Vec::with_capacity(STATE_BYTES),
            heard: Heard::NotSetUp,
            last_heard: None,
        }
    }

    pub fn state(&self) -> Option<DashState<'_>> {
        match decode::<ToDevice>(&self.bytes) {
            Ok(Read::Message(ToDevice::State(state))) => Some(state),
            _ => None,
        }
    }
}
