//! Writing a pack into the `locale` partition so that power loss never leaves a valid-looking
//! half.
//!
//! The order, in an update boot that does not map the partition:
//!
//! 1. erase the first extent, which holds sector 0 (the pack is invalid from here);
//! 2. write the body as the chunks arrive, erasing just ahead of the writes and holding back the
//!    first [`HEADER`] bytes, which are the only place the magic lives;
//! 3. read everything back and check the hash field;
//! 4. write the held header, then read it back.
//!
//! Erasing goes a [`BLOCK`] at a time while the pack has that much left and a [`PAGE`] at a time
//! after, so every sector of the pack is erased once and nothing past its end is touched. The
//! pack's own hash is the only check here: signing comes later, and then the pack is followed by
//! a signature sector that this order will read too.
//!
//! The writer reads the partition back through one buffer, with the held header standing in for
//! the bytes not written yet. Nothing here allocates.

use std::fmt;

use sha2::{Digest, Sha256};

use crate::{BODY, FORMAT, HEADER, PAGE, peek};

/// The flash's erase block, which erases faster per byte than the sectors in it.
pub const BLOCK: usize = 64 * 1024;

/// How much to erase next, with everything below `erased_to` done: a whole [`BLOCK`] while the
/// image, rounded up to a sector, has one left, else one [`PAGE`]. `erased_to` is below that
/// end and a multiple of a sector. The app slot's writer uses the same plan.
pub fn erase_len(erased_to: usize, size: usize) -> usize {
    let end = size.next_multiple_of(PAGE);
    if end - erased_to >= BLOCK {
        BLOCK
    } else {
        PAGE
    }
}

/// The partition. Offsets are bytes from its start.
pub trait Flash {
    type Error;

    /// The partition's size in bytes, a multiple of [`PAGE`].
    fn len(&self) -> usize;

    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Erases `len` bytes from `offset` to `0xFF`. Both are sector aligned, and `len` is a
    /// sector or, at a multiple of [`BLOCK`], a block.
    fn erase(&mut self, offset: usize, len: usize) -> Result<(), Self::Error>;

    /// Writes `bytes` at `offset`, onto erased bytes, at any alignment.
    fn write(&mut self, offset: usize, bytes: &[u8]) -> Result<(), Self::Error>;

    fn read(&mut self, offset: usize, buf: &mut [u8]) -> Result<(), Self::Error>;
}

/// What the add-on offered: the pack's id and its length, which is the bytes it will send.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Offer {
    pub id: [u8; 16],
    pub size: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error<E> {
    Flash(E),
    /// Not a whole number of pages, or larger than the partition.
    Size,
    /// More bytes than the offer.
    Overflow,
    /// The first bytes are not a pack header this app writes (the reason inside).
    Header(crate::Error),
    /// The header's id is not the offered one.
    Id,
    /// The header's length is not the offered size.
    Length,
    /// `finish` before all the offered bytes arrived.
    Incomplete,
    /// The partition's body does not hash to the header's hash field.
    Hash,
    /// The header read back differs from what was written.
    Readback,
    /// An earlier call failed; the partition is invalid and the writer is spent.
    Failed,
}

impl<E> fmt::Display for Error<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Flash(_) => write!(f, "flash failed"),
            Error::Size => write!(f, "offer does not fit the partition"),
            Error::Overflow => write!(f, "more bytes than offered"),
            Error::Header(e) => write!(f, "header: {e}"),
            Error::Id => write!(f, "not the offered id"),
            Error::Length => write!(f, "length does not match the offer"),
            Error::Incomplete => write!(f, "fewer bytes than offered"),
            Error::Hash => write!(f, "written body does not match its hash"),
            Error::Readback => write!(f, "header did not read back"),
            Error::Failed => write!(f, "an earlier step failed"),
        }
    }
}

/// One install in progress. It holds no flash: each call is given the partition, so the caller
/// may keep both in one place.
pub struct Writer {
    offer: Offer,
    held: [u8; HEADER],
    received: usize,
    /// Everything below this is erased.
    erased: usize,
    failed: bool,
}

impl Writer {
    /// Erases the first extent for `offer`, which holds sector 0: the old pack is gone from here.
    pub fn begin<F: Flash>(flash: &mut F, offer: Offer) -> Result<Self, Error<F::Error>> {
        if offer.size == 0 || !offer.size.is_multiple_of(PAGE) || offer.size > flash.len() {
            return Err(Error::Size);
        }
        let mut w = Writer {
            offer,
            held: [0; HEADER],
            received: 0,
            erased: 0,
            failed: true,
        };
        w.erase_to(flash, 1)?;
        w.failed = false;
        Ok(w)
    }

    /// Erases ahead until `end` bytes are clean.
    fn erase_to<F: Flash>(&mut self, flash: &mut F, end: usize) -> Result<(), Error<F::Error>> {
        while self.erased < end {
            let len = erase_len(self.erased, self.offer.size);
            flash.erase(self.erased, len).map_err(Error::Flash)?;
            self.erased += len;
        }
        Ok(())
    }

    /// The next bytes of the offer, of any length. Once the header is complete it is checked;
    /// everything after it goes to flash at once.
    pub fn push<F: Flash>(
        &mut self,
        flash: &mut F,
        mut chunk: &[u8],
    ) -> Result<(), Error<F::Error>> {
        if self.failed {
            return Err(Error::Failed);
        }
        let result = self.push_inner(flash, &mut chunk);
        self.failed = result.is_err();
        result
    }

    fn push_inner<F: Flash>(
        &mut self,
        flash: &mut F,
        chunk: &mut &[u8],
    ) -> Result<(), Error<F::Error>> {
        if chunk.len() > self.offer.size - self.received {
            return Err(Error::Overflow);
        }
        if self.received < HEADER {
            let n = chunk.len().min(HEADER - self.received);
            self.held[self.received..self.received + n].copy_from_slice(&chunk[..n]);
            self.received += n;
            *chunk = &chunk[n..];
            if self.received == HEADER {
                self.check_header()?;
            }
        }
        if !chunk.is_empty() {
            self.erase_to(flash, self.received + chunk.len())?;
            flash.write(self.received, chunk).map_err(Error::Flash)?;
            self.received += chunk.len();
        }
        Ok(())
    }

    fn check_header<E>(&self) -> Result<(), Error<E>> {
        let header = peek(&self.held).map_err(Error::Header)?;
        if header.format != FORMAT {
            return Err(Error::Header(crate::Error::Format(header.format)));
        }
        if header.id() != self.offer.id {
            return Err(Error::Id);
        }
        if header.length != self.offer.size {
            return Err(Error::Length);
        }
        Ok(())
    }

    /// Reads the partition back and checks the hash field, then writes the header and reads it
    /// back. On `Ok` the pack is valid; an `Err` before the header write leaves the partition
    /// invalid. A failure of the write or of its read-back may leave the header there, and the
    /// next boot's `parse` decides. `scratch` is the one buffer the read-back uses.
    pub fn finish<F: Flash>(
        self,
        flash: &mut F,
        scratch: &mut [u8; PAGE],
    ) -> Result<(), Error<F::Error>> {
        if self.failed {
            return Err(Error::Failed);
        }
        if self.received != self.offer.size {
            return Err(Error::Incomplete);
        }
        let mut body = Sha256::new();
        for at in (0..self.offer.size).step_by(PAGE) {
            flash.read(at, scratch).map_err(Error::Flash)?;
            if at == 0 {
                scratch[..HEADER].copy_from_slice(&self.held);
                body.update(&scratch[BODY..]);
            } else {
                body.update(&scratch[..]);
            }
        }
        if body.finalize()[..] != self.held[4..BODY] {
            return Err(Error::Hash);
        }
        flash.write(0, &self.held).map_err(Error::Flash)?;
        flash
            .read(0, &mut scratch[..HEADER])
            .map_err(Error::Flash)?;
        if scratch[..HEADER] != self.held {
            return Err(Error::Readback);
        }
        Ok(())
    }
}
