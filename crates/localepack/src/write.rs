//! Writing a pack into the `locale` partition so that power loss never leaves a valid-looking
//! half.
//!
//! The order, in an update boot that does not map the partition:
//!
//! 1. erase sector 0 (the pack is invalid from here), then the rest of the offered size;
//! 2. write the body as the chunks arrive, holding back the first [`HEADER`] bytes, which are
//!    the only place the magic lives;
//! 3. read everything back and check the hash field and the signature;
//! 4. write the held header, then read it back.
//!
//! The partition holds the pack, then one more [`PAGE`], the signature sector, that the pack's
//! hash does not cover. Both checks run on what the flash holds, with the held header standing
//! in for the bytes not written yet. Nothing here allocates.

use std::fmt;

use sha2::{Digest, Sha256};

use crate::{BODY, FORMAT, HEADER, PAGE, peek};

/// The partition. Offsets are bytes from its start; sectors are [`PAGE`] bytes.
pub trait Flash {
    type Error;

    /// The partition's size in bytes, a multiple of [`PAGE`].
    fn len(&self) -> usize;

    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Erases sector `sector` to `0xFF`.
    fn erase(&mut self, sector: usize) -> Result<(), Self::Error>;

    /// Writes `bytes` at `offset`, onto erased bytes, at any alignment.
    fn write(&mut self, offset: usize, bytes: &[u8]) -> Result<(), Self::Error>;

    fn read(&mut self, offset: usize, buf: &mut [u8]) -> Result<(), Self::Error>;
}

/// Checks the signature over the whole pack, which the device does and a host test fakes.
pub trait Verify {
    /// `digest` is the SHA-256 of the pack's `length` bytes; `sector` is the signature sector.
    fn verify(&mut self, digest: &[u8; 32], sector: &[u8; PAGE]) -> bool;
}

/// What the add-on offered: the pack's id and the bytes it will send, signature sector included.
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
    /// The header's length plus the signature sector is not the offered size.
    Length,
    /// `finish` before all the offered bytes arrived.
    Incomplete,
    /// The partition's body does not hash to the header's hash field.
    Hash,
    /// The signature does not match the whole pack.
    Signature,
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
            Error::Signature => write!(f, "signature does not match"),
            Error::Readback => write!(f, "header did not read back"),
            Error::Failed => write!(f, "an earlier step failed"),
        }
    }
}

/// One install in progress.
pub struct Writer<'a, F: Flash> {
    flash: &'a mut F,
    offer: Offer,
    held: [u8; HEADER],
    received: usize,
    failed: bool,
}

impl<'a, F: Flash> Writer<'a, F> {
    /// Erases the partition for `offer`, sector 0 first.
    pub fn begin(flash: &'a mut F, offer: Offer) -> Result<Self, Error<F::Error>> {
        if offer.size <= PAGE || !offer.size.is_multiple_of(PAGE) || offer.size > flash.len() {
            return Err(Error::Size);
        }
        let mut w = Writer {
            flash,
            offer,
            held: [0; HEADER],
            received: 0,
            failed: true,
        };
        for sector in 0..offer.size / PAGE {
            w.flash.erase(sector).map_err(Error::Flash)?;
        }
        w.failed = false;
        Ok(w)
    }

    /// The next bytes of the offer, of any length. Once the header is complete it is checked;
    /// everything after it goes to flash at once.
    pub fn push(&mut self, mut chunk: &[u8]) -> Result<(), Error<F::Error>> {
        if self.failed {
            return Err(Error::Failed);
        }
        let result = self.push_inner(&mut chunk);
        self.failed = result.is_err();
        result
    }

    fn push_inner(&mut self, chunk: &mut &[u8]) -> Result<(), Error<F::Error>> {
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
            self.flash
                .write(self.received, chunk)
                .map_err(Error::Flash)?;
            self.received += chunk.len();
        }
        Ok(())
    }

    fn check_header(&self) -> Result<(), Error<F::Error>> {
        let header = peek(&self.held).map_err(Error::Header)?;
        if header.format != FORMAT {
            return Err(Error::Header(crate::Error::Format(header.format)));
        }
        if header.id() != self.offer.id {
            return Err(Error::Id);
        }
        if header.length + PAGE != self.offer.size {
            return Err(Error::Length);
        }
        Ok(())
    }

    /// Reads the partition back, checks the hash field and the signature with
    /// `verify`, then writes the header and reads it back. On `Ok` the pack is valid; an
    /// `Err` before the header write leaves the partition invalid. A failure of the write or of
    /// its read-back may leave the header there, and the next boot's `parse` decides.
    /// `scratch` is the one buffer the read-back uses.
    pub fn finish(
        self,
        scratch: &mut [u8; PAGE],
        verify: &mut impl Verify,
    ) -> Result<(), Error<F::Error>> {
        if self.failed {
            return Err(Error::Failed);
        }
        if self.received != self.offer.size {
            return Err(Error::Incomplete);
        }
        let length = self.offer.size - PAGE;
        let mut body = Sha256::new();
        let mut whole = Sha256::new();
        for at in (0..length).step_by(PAGE) {
            self.flash.read(at, scratch).map_err(Error::Flash)?;
            if at == 0 {
                scratch[..HEADER].copy_from_slice(&self.held);
                body.update(&scratch[BODY..]);
            } else {
                body.update(&scratch[..]);
            }
            whole.update(&scratch[..]);
        }
        if body.finalize()[..] != self.held[4..BODY] {
            return Err(Error::Hash);
        }
        self.flash.read(length, scratch).map_err(Error::Flash)?;
        if !verify.verify(&whole.finalize().into(), scratch) {
            return Err(Error::Signature);
        }
        self.flash.write(0, &self.held).map_err(Error::Flash)?;
        self.flash
            .read(0, &mut scratch[..HEADER])
            .map_err(Error::Flash)?;
        if scratch[..HEADER] != self.held {
            return Err(Error::Readback);
        }
        Ok(())
    }
}
