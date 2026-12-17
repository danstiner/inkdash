//! The messages of a screen capture. The add-on asks a device for one with
//! [`ToDevice::Capture`](crate::ToDevice::Capture); the device answers with a run of
//! [`Captured`] messages that share the request's id: a [`Part::Begin`], pieces of the frame
//! in order, then a [`Part::End`] with the totals, or a [`Part::Failed`] at any point.

use minicbor::{Decode, Encode};

/// The most bytes one piece of a capture carries.
pub const PIECE_MAX: usize = 4000;

/// The most bytes of text a failure's reason carries.
pub const REASON_MAX: usize = 40;

/// The add-on's request for a capture, named `id` in the answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct Capture {
    #[n(0)]
    pub id: u32,
}

/// One message of the answer to capture `id`. A piece borrows from the received message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct Captured<'a> {
    #[n(0)]
    pub id: u32,
    #[b(1)]
    pub part: Part<'a>,
}

impl Captured<'_> {
    pub(crate) fn check(&self) -> Result<(), &'static str> {
        match self.part {
            Part::Begin {
                width,
                height,
                bytes,
            } if width == 0 || height == 0 || bytes == 0 => Err("capture of no size"),
            Part::Begin {
                width,
                height,
                bytes,
            } if width % 4 != 0 || u64::from(bytes) != u64::from(width) * u64::from(height) / 2 => {
                Err("capture size does not match its dimensions")
            }
            Part::End { pieces: 0, .. } | Part::End { bytes: 0, .. } => Err("capture of no size"),
            Part::Piece([]) => Err("empty capture piece"),
            Part::Piece(piece) if piece.len() > PIECE_MAX => {
                Err("capture piece over the size limit")
            }
            Part::Failed("") => Err("empty capture failure reason"),
            Part::Failed(reason) if reason.len() > REASON_MAX => {
                Err("capture failure reason over the size limit")
            }
            _ => Ok(()),
        }
    }
}

/// What a [`Captured`] says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub enum Part<'a> {
    /// The frame is coming: its size in pixels, and how many bytes the pieces decode to, in
    /// screen order. Those are rows of bytes, two pixels a byte, so `bytes` is
    /// `height * width / 2`, and `width` is a multiple of 4 (a load's word holds four pixels).
    /// None of the three is zero.
    #[n(0)]
    Begin {
        #[n(0)]
        width: u16,
        #[n(1)]
        height: u16,
        #[n(2)]
        bytes: u32,
    },
    /// The next piece of the frame, from 1 to [`PIECE_MAX`] bytes: the `capture` crate's
    /// run-length code of screen-order bytes. Each piece decodes on its own.
    #[n(1)]
    Piece(#[cbor(n(0), with = "minicbor::bytes")] &'a [u8]),
    /// Every piece has been sent: how many, how many bytes they decode to, and the `capture`
    /// crate's FNV-1a (32-bit) hash of the decoded screen-order bytes. A capture has at least
    /// one piece, so neither count is zero.
    #[n(2)]
    End {
        #[n(0)]
        pieces: u32,
        #[n(1)]
        bytes: u32,
        #[n(2)]
        hash: u32,
    },
    /// The capture stops here, for a non-empty reason of at most [`REASON_MAX`] bytes.
    #[n(3)]
    Failed(#[b(0)] &'a str),
}
