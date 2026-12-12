//! Pulling an image: the device answers an `Offer` with `Want`s, one at a time, and writes
//! each `Chunk` into a [`Target`].
//!
//! One request is in flight. The next is asked for only once the last chunk is written.
//! There is no resume: any failure aborts the target and the next offer starts at offset 0,
//! since only one writer (`EspOta`) may exist at a time.
//!
//! Nothing here allocates: requests are encoded into a small stack buffer and a chunk is
//! passed to the target as the slice it arrived in.

use std::time::{Duration, Instant};

use protocol::{
    Chunk, EncodeError, FromDevice, MAX_CHUNK, Offer, Outcome, Read, Reason, ToDevice, Verdict,
    Want, decode, encode_into,
};

/// Where an image goes: the app slot, or the `locale` partition in an update boot.
pub trait Target {
    /// Gets ready to take `offer.size` bytes. `Err` is a refusal: `Pending`, `TooLarge`,
    /// `AlreadyHere` or `LowBattery`. Nothing is held after an `Err`.
    fn begin(&mut self, offer: &Offer) -> Result<(), Reason>;

    /// Writes `data` at `offset`. Calls arrive in order and cover the image exactly once.
    fn write(&mut self, offset: u32, data: &[u8]) -> Result<(), Fault>;

    /// Called once every byte is written: checks the whole image and makes it take effect.
    fn finish(&mut self) -> Result<(), Fault>;

    /// Drops what `begin` started. Called after any failure, never after `finish`.
    fn abort(&mut self);
}

/// Why a target could not take what it was given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// The write or erase failed.
    Flash,
    /// The first chunk is not an image of this project.
    WrongProject,
    /// The image's own id is not the offered one.
    WrongId,
    /// Not a pack, or in a format this app does not read.
    Unreadable,
    /// No signature, or one by a key this app does not trust.
    Unsigned,
    /// The finished image does not check out.
    Verify,
}

impl From<Fault> for Reason {
    fn from(fault: Fault) -> Reason {
        match fault {
            Fault::Flash => Reason::Flash,
            Fault::WrongProject => Reason::WrongProject,
            Fault::WrongId => Reason::WrongId,
            Fault::Unreadable => Reason::Unreadable,
            Fault::Unsigned => Reason::Unsigned,
            Fault::Verify => Reason::Verify,
        }
    }
}

/// The connection is gone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lost;

/// What one read of the connection gave.
pub enum Heard<'a> {
    /// A binary frame, borrowed from the peer's own buffer.
    Frame(&'a [u8]),
    /// Nothing arrived within the wait.
    Silence,
}

/// The device's end of the link, as a transfer needs it.
pub trait Peer {
    fn now(&self) -> Instant;

    fn send(&mut self, frame: &[u8]) -> Result<(), Lost>;

    /// Waits at most `wait` for the next binary frame. Pings, pongs and other non-binary
    /// messages are the peer's to handle.
    fn recv(&mut self, wait: Duration) -> Result<Heard<'_>, Lost>;
}

/// How a transfer is paced.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pace {
    /// Bytes asked for at a time, from 1 to [`MAX_CHUNK`].
    pub chunk: u32,
    /// A chunk that has not come this long after it was asked for ends the transfer.
    pub silent_for: Duration,
}

impl Default for Pace {
    fn default() -> Self {
        Pace {
            chunk: MAX_CHUNK,
            silent_for: Duration::from_secs(30),
        }
    }
}

/// How `pull` ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pulled {
    /// The target has a verdict and the add-on was sent it, if the link still held.
    Ended(Verdict),
    /// The link went before there was a verdict. The target is aborted.
    Lost,
}

/// Room for any `Want` or `Outcome` with its envelope.
const FRAME: usize = 64;

enum Stop {
    Lost,
    Failed(Reason),
}

/// Takes `offer` into `target`. Any frame that is not the awaited chunk goes to `other`.
pub fn pull(
    peer: &mut impl Peer,
    target: &mut impl Target,
    offer: &Offer,
    pace: &Pace,
    other: &mut impl FnMut(&[u8]),
) -> Pulled {
    let verdict = if let Err(reason) = target.begin(offer) {
        Verdict::Refused(reason)
    } else {
        match transfer(peer, target, offer, pace, other) {
            Ok(()) => Verdict::Written,
            Err(Stop::Failed(reason)) => {
                target.abort();
                Verdict::Failed(reason)
            }
            Err(Stop::Lost) => {
                target.abort();
                return Pulled::Lost;
            }
        }
    };
    // If this send is lost, the link's own rules notice.
    let _ = send(
        peer,
        &FromDevice::Outcome(Outcome {
            kind: offer.kind,
            id: offer.id,
            verdict,
        }),
    );
    Pulled::Ended(verdict)
}

fn send(peer: &mut impl Peer, message: &FromDevice) -> Result<(), Lost> {
    let mut buf = [0_u8; FRAME];
    match encode_into(message, &mut buf) {
        Ok(n) => peer.send(&buf[..n]),
        Err(EncodeError::TooSmall | EncodeError::Invalid) => {
            unreachable!("a want or outcome fits {FRAME} bytes")
        }
    }
}

fn transfer(
    peer: &mut impl Peer,
    target: &mut impl Target,
    offer: &Offer,
    pace: &Pace,
    other: &mut impl FnMut(&[u8]),
) -> Result<(), Stop> {
    let step = pace.chunk.clamp(1, MAX_CHUNK);
    let mut offset = 0;
    while offset < offer.size {
        let want = Want {
            kind: offer.kind,
            offset,
            length: step.min(offer.size - offset),
        };
        send(peer, &FromDevice::Want(want)).map_err(|Lost| Stop::Lost)?;
        let deadline = peer.now() + pace.silent_for;
        await_chunk(peer, target, &want, deadline, other)?;
        offset += want.length;
    }
    target.finish().map_err(|f| Stop::Failed(f.into()))
}

/// Reads until the chunk for `want` is in the target.
fn await_chunk(
    peer: &mut impl Peer,
    target: &mut impl Target,
    want: &Want,
    deadline: Instant,
    other: &mut impl FnMut(&[u8]),
) -> Result<(), Stop> {
    loop {
        let wait = deadline.saturating_duration_since(peer.now());
        if wait.is_zero() {
            return Err(Stop::Failed(Reason::TimedOut));
        }
        let frame = match peer.recv(wait) {
            Ok(Heard::Frame(frame)) => frame,
            Ok(Heard::Silence) => continue,
            Err(Lost) => return Err(Stop::Lost),
        };
        let Ok(Read::Message(ToDevice::Chunk(chunk))) = decode::<ToDevice>(frame) else {
            other(frame);
            continue;
        };
        return accept(target, want, &chunk);
    }
}

fn accept(target: &mut impl Target, want: &Want, chunk: &Chunk<'_>) -> Result<(), Stop> {
    if chunk.kind != want.kind
        || chunk.offset != want.offset
        || chunk.data.len() != want.length as usize
    {
        return Err(Stop::Failed(Reason::BadChunk));
    }
    target
        .write(chunk.offset, chunk.data)
        .map_err(|f| Stop::Failed(f.into()))
}
