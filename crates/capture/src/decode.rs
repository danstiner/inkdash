use crate::{Fnv, LONG, MIN_LONG, RUN_BASE};

/// Why pieces did not decode to the frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// A token runs past the end of its piece.
    Cut,
    /// The pieces decode to more bytes than the frame has.
    Long,
    /// The pieces ended with `have` of the `want` bytes.
    Short { have: usize, want: usize },
    /// The caller's buffer holds `have` bytes, fewer than the frame's `want`.
    Room { have: usize, want: usize },
}

/// Decodes one piece into `out`, which must hold what it decodes to; returns that length.
pub fn decode_piece(piece: &[u8], out: &mut [u8]) -> Result<usize, Error> {
    let (mut r, mut w) = (0, 0);
    while r < piece.len() {
        let first = piece[r];
        // The token's size in the piece, and what it decodes to: a literal span or a run.
        let (size, n, literal) = match first {
            0..=0x7F => (usize::from(first) + 2, usize::from(first) + 1, true),
            LONG => match piece.get(r + 1..r + 4) {
                Some(&[_, lo, hi]) => (
                    4,
                    usize::from(u16::from_le_bytes([lo, hi])) + MIN_LONG,
                    false,
                ),
                _ => return Err(Error::Cut),
            },
            _ => (2, usize::from(first) - RUN_BASE, false),
        };
        let token = piece.get(r..r + size).ok_or(Error::Cut)?;
        let dest = out.get_mut(w..w + n).ok_or(Error::Long)?;
        if literal {
            dest.copy_from_slice(&token[1..]);
        } else {
            dest.fill(token[1]);
        }
        r += size;
        w += n;
    }
    Ok(w)
}

/// Puts the pieces of a frame of known length back, in order, into the caller's buffer.
pub struct Decoder {
    len: usize,
    at: usize,
    hash: Fnv,
}

impl Decoder {
    /// A decoder for a frame of `len` bytes.
    pub fn new(len: usize) -> Self {
        Self {
            len,
            at: 0,
            hash: Fnv::new(),
        }
    }

    /// Decodes the next piece into `frame[..len]`, after what the earlier pieces gave. `frame`
    /// must hold the whole frame.
    pub fn feed(&mut self, piece: &[u8], frame: &mut [u8]) -> Result<(), Error> {
        let have = frame.len();
        let rest = frame
            .get_mut(..self.len)
            .ok_or(Error::Room {
                have,
                want: self.len,
            })?
            .get_mut(self.at..)
            .ok_or(Error::Long)?;
        let n = decode_piece(piece, rest)?;
        self.hash.update(&rest[..n]);
        self.at += n;
        Ok(())
    }

    /// Bytes decoded so far.
    pub fn decoded(&self) -> usize {
        self.at
    }

    /// The hash of the whole frame, once every byte is decoded.
    pub fn finish(self) -> Result<u32, Error> {
        if self.at == self.len {
            Ok(self.hash.value())
        } else {
            Err(Error::Short {
                have: self.at,
                want: self.len,
            })
        }
    }
}
