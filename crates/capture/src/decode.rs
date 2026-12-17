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
}

/// Decodes one piece into `out`, which must hold what it decodes to; returns that length.
pub fn decode_piece(piece: &[u8], out: &mut [u8]) -> Result<usize, Error> {
    let (mut r, mut w) = (0, 0);
    while r < piece.len() {
        let first = piece[r];
        let (n, token) = match first {
            0..=0x7F => (usize::from(first) + 1, 1),
            LONG => match piece.get(r + 1..r + 4) {
                Some(&[_, lo, hi]) => (usize::from(u16::from_le_bytes([lo, hi])) + MIN_LONG, 2),
                _ => return Err(Error::Cut),
            },
            _ => (usize::from(first) - RUN_BASE, 2),
        };
        let dest = out.get_mut(w..w + n).ok_or(Error::Long)?;
        if first <= 0x7F {
            dest.copy_from_slice(piece.get(r + 1..r + 1 + n).ok_or(Error::Cut)?);
            r += 1 + n;
        } else {
            dest.fill(*piece.get(r + 1).ok_or(Error::Cut)?);
            r += token + usize::from(first == LONG) * 2;
        }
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

    /// Decodes the next piece into `frame[..len]`, after what the earlier pieces gave.
    pub fn feed(&mut self, piece: &[u8], frame: &mut [u8]) -> Result<(), Error> {
        let rest = frame[..self.len].get_mut(self.at..).ok_or(Error::Long)?;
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
