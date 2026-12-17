//! A screen's 4-bit frame as run-length pieces, coded a row at a time.
//!
//! The panel's image memory holds a frame as a load packed it: four pixels to a 16-bit word,
//! the columns of a mirrored panel running right to left. [`screen_row`] turns one row of those
//! words into the row's bytes in screen order, left to right, two pixels to a byte with the
//! left one in the high nibble, so a reader of the bytes needs no knowledge of the panel.
//!
//! [`Encoder`] takes screen-order bytes in pushes of any length and hands each finished piece,
//! at most the size of a buffer the caller lends, to a callback. A run that continues across
//! pushes is one run. The encoder allocates nothing, and the frame is never held whole.
//! [`Decoder`] puts the pieces back, checks the length, and hashes the bytes with 32-bit
//! FNV-1a ([`Fnv`]), the hash the encoder keeps as it goes, so the receiver can check the end.
//!
//! # The format
//!
//! A piece is a sequence of tokens, and a token is whole inside one piece:
//!
//! | first byte | then                         | decodes to                               |
//! |------------|------------------------------|------------------------------------------|
//! | `0x00..=0x7F` | `n` bytes, `n = first + 1` | those bytes (a literal span, 1 to 128)   |
//! | `0x80..=0xFE` | one byte `b`               | `b` repeated `first - 0x7D` times (3 to 129) |
//! | `0xFF`        | `b`, then `m` as 16 bits, low byte first | `b` repeated `m + 130` times (130 to 65,665) |
//!
//! Only runs of three or more equal bytes are coded as runs.
//!
//! Every piece decodes on its own: no token and no run crosses a piece, so a run that meets the
//! end of a piece is simply coded again at the start of the next. The decoded pieces joined in
//! order are the frame's bytes. That keeps the decoder free of state between pieces, and a lost
//! or repeated piece shows as a wrong length or hash rather than as garbage inside a token.
//! A piece may be as small as two bytes; the smallest token is two bytes.

#![no_std]
#![forbid(unsafe_code)]

#[cfg(test)]
extern crate std;

mod decode;
mod encode;
mod fnv;
mod frame;
mod screen;
#[cfg(test)]
mod tests;

pub use decode::{Decoder, Error, decode_piece};
pub use encode::{Encoder, MIN_PIECE, Totals};
pub use fnv::Fnv;
pub use frame::encode_rows;
pub use screen::screen_row;

/// The longest literal span one token holds.
const MAX_LITERAL: usize = 128;
/// The shortest run coded as a run.
const MIN_RUN: usize = 3;
/// The longest run the two-byte token holds.
const MAX_SHORT_RUN: usize = 129;
/// The first byte of a run token of `n` bytes, `MIN_RUN..=MAX_SHORT_RUN`, is `n + RUN_BASE`.
const RUN_BASE: usize = 0x7D;
/// The first byte of the long run token.
const LONG: u8 = 0xFF;
/// The shortest run the long token holds.
const MIN_LONG: usize = MAX_SHORT_RUN + 1;
/// The longest run the long token holds.
const MAX_LONG: usize = MIN_LONG + 0xFFFF;
