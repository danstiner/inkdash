//! Pulling an image: the device takes the `Offer` it holds, when its own conditions allow
//! (see [`may_start`](crate::may_start)), by sending `Want`s one at a time and writing each
//! `Chunk` into a [`Target`]. `pull` takes the [`Facts`] and asks `may_start` itself, so a
//! caller that forgets cannot start while the app is pending.
//!
//! One request is in flight, always for one [`CHUNK`] (the last is the remainder). The next
//! is asked for only once the last chunk is written, and each chunk must be exactly the
//! length the offer's size implies. There is no resume: any failure aborts the target and
//! the next offer starts at chunk 0, since only one writer (`EspOta`) may exist at a time.
//!
//! One offer stands at a time, until its `Outcome` or the close; the add-on offers again after
//! an `Outcome`. A second `Offer` before the first's `Outcome`, waiting or mid-transfer, is a
//! protocol error: a transfer fails with [`Reason::Protocol`], and so does the held offer.
//! The add-on withdraws an offer only by closing the connection.
//!
//! The link is ordered, so a chunk that came too late for a transfer that timed out is read
//! by the caller before the next offer, never during it. An unordered transport would need a
//! transfer id on `Want` and `Chunk`.
//!
//! Nothing here allocates: requests are encoded into a small stack buffer and a chunk is
//! passed to the target as the slice it arrived in.

use std::time::{Duration, Instant};

use protocol::{
    CHUNK, Chunk, EncodeError, FromDevice, Offer, Outcome, Read, Reason, ToDevice, Verdict,
    Version, Want, decode, encode_into, is_chunk,
};

use crate::start::{Facts, may_start};

/// Where an image goes: the app slot, or the `locale` partition in an update boot.
pub trait Target {
    /// Gets ready to take `offer.size` bytes. Nothing is held after an `Err`.
    fn begin(&mut self, offer: &Offer) -> Result<(), Begin>;

    /// Writes `data` at `offset`. Calls arrive in order and cover the image exactly once.
    fn write(&mut self, offset: u32, data: &[u8]) -> Result<(), Fault>;

    /// Called once every byte is written: checks the whole image and makes it take effect.
    fn finish(&mut self) -> Result<(), Fault>;

    /// Drops what `begin` started. Called after any failure, never after `finish`, which
    /// releases the target whether it succeeds or not.
    fn abort(&mut self);
}

/// Why a target did not begin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Begin {
    /// The target would not take this image: `TooLarge` or `AlreadyHere`. A passing reason
    /// not to start now is not a refusal; the device waits and does not call `pull`.
    Refused(Reason),
    /// The target could not get ready, as when an erase fails.
    Fault(Fault),
    /// The target takes this image only after the device restarts, as a locale pack is taken
    /// in an update boot. Nothing is erased or sent; the add-on is sent no outcome and sees the
    /// link close.
    Restart,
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

    /// Gets what `send` queued onto the wire, waiting up to `within`. `Lost` if it did not
    /// leave. A peer that sends at once has nothing to do.
    fn flush(&mut self, _within: Duration) -> Result<(), Lost> {
        Ok(())
    }

    /// Waits at most `wait` for the next binary frame. Pings, pongs and other non-binary
    /// messages are the peer's to handle.
    fn recv(&mut self, wait: Duration) -> Result<Heard<'_>, Lost>;
}

/// How a transfer is paced.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pace {
    silent_for: Duration,
}

impl Pace {
    /// The longest a chunk may be waited for.
    pub const MAX_SILENT: Duration = Duration::from_secs(10 * 60);

    /// A chunk that has not come `silent_for` after it was asked for ends the transfer.
    ///
    /// Panics if `silent_for` is zero, which would fail every transfer, or over
    /// [`MAX_SILENT`](Self::MAX_SILENT), which would hold the link too long.
    pub fn new(silent_for: Duration) -> Pace {
        assert!(
            !silent_for.is_zero() && silent_for <= Self::MAX_SILENT,
            "a silence of {silent_for:?} is not above zero and at most {:?}",
            Self::MAX_SILENT
        );
        Pace { silent_for }
    }
}

impl Default for Pace {
    fn default() -> Self {
        Pace::new(Duration::from_secs(30))
    }
}

/// How `pull` ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pulled {
    /// The device may not start now (see [`may_start`]). Nothing was sent, the target was not
    /// touched, and there is no `Want` and no `Outcome`; the offer still stands.
    NotYet,
    /// The target has a verdict and the add-on was sent it, if the link still held.
    Ended(Verdict),
    /// The add-on needs a newer version of the protocol than this build reads. The target is
    /// aborted and no outcome was sent, since the add-on cannot read it.
    UpdateNeeded(Version),
    /// The target asked for a restart (see [`Begin::Restart`]). Nothing was sent; the caller
    /// restarts the device.
    Restart,
    /// The link went before there was a verdict. The target is aborted.
    Lost,
}

/// Room for any `Want` or `Outcome` with its envelope.
const FRAME: usize = 64;

enum Stop {
    Lost,
    Failed(Reason),
    UpdateNeeded(Version),
}

/// Takes the held `offer` into `target`, if `facts` allow a start. Any frame that is not a
/// chunk goes to `other`. When they do not, this is [`Pulled::NotYet`] and nothing happens:
/// starting while the app is pending would erase the slot it may roll back to.
pub fn pull(
    peer: &mut impl Peer,
    target: &mut impl Target,
    offer: &Offer,
    facts: Facts,
    pace: &Pace,
    other: &mut impl FnMut(&[u8]),
) -> Pulled {
    if !may_start(facts) {
        return Pulled::NotYet;
    }
    let verdict = match target.begin(offer) {
        Err(Begin::Restart) => return Pulled::Restart,
        Err(Begin::Refused(reason)) => Verdict::Refused(reason),
        Err(Begin::Fault(fault)) => Verdict::Failed(fault.into()),
        Ok(()) => match receive(peer, target, offer, pace, other) {
            // `finish` has released the target, whatever it said.
            Ok(()) => match target.finish() {
                Ok(()) => Verdict::Written,
                Err(fault) => Verdict::Failed(fault.into()),
            },
            Err(Stop::Failed(reason)) => {
                target.abort();
                Verdict::Failed(reason)
            }
            Err(Stop::Lost) => {
                target.abort();
                return Pulled::Lost;
            }
            Err(Stop::UpdateNeeded(version)) => {
                target.abort();
                return Pulled::UpdateNeeded(version);
            }
        },
    };
    report(peer, offer, verdict);
    Pulled::Ended(verdict)
}

fn report(peer: &mut impl Peer, offer: &Offer, verdict: Verdict) {
    // If this send is lost, the link's own rules notice.
    let _ = send(
        peer,
        &FromDevice::Outcome(Outcome {
            kind: offer.kind,
            id: offer.id,
            verdict,
        }),
    );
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

/// Asks for every chunk in turn and writes it, up to but not including `finish`.
fn receive(
    peer: &mut impl Peer,
    target: &mut impl Target,
    offer: &Offer,
    pace: &Pace,
    other: &mut impl FnMut(&[u8]),
) -> Result<(), Stop> {
    for index in 0..offer.size.div_ceil(CHUNK) {
        let want = Want {
            kind: offer.kind,
            index,
        };
        send(peer, &FromDevice::Want(want)).map_err(|Lost| Stop::Lost)?;
        let deadline = peer.now() + pace.silent_for;
        await_chunk(peer, target, offer, &want, deadline, other)?;
    }
    Ok(())
}

/// Reads until the chunk for `want` is in the target. A chunk that does not decode ends the
/// transfer, and so does an offer.
fn await_chunk(
    peer: &mut impl Peer,
    target: &mut impl Target,
    offer: &Offer,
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
        match decode::<ToDevice>(frame) {
            Ok(Read::Message(ToDevice::Chunk(chunk))) => {
                return accept(target, offer, want, &chunk);
            }
            Ok(Read::Message(ToDevice::Offer(stray))) => {
                log::warn!(
                    "an offer of {} arrived mid-transfer; failing the transfer",
                    stray.id
                );
                return Err(Stop::Failed(Reason::Protocol));
            }
            Ok(Read::UpdateNeeded(version)) => return Err(Stop::UpdateNeeded(version)),
            Err(_) if is_chunk(frame) => return Err(Stop::Failed(Reason::BadChunk)),
            _ => other(frame),
        }
    }
}

fn accept(
    target: &mut impl Target,
    offer: &Offer,
    want: &Want,
    chunk: &Chunk<'_>,
) -> Result<(), Stop> {
    // Chunk `index` starts within the offer, so this fits a `u32`.
    let offset = want.index * CHUNK;
    let expected = CHUNK.min(offer.size - offset);
    if chunk.kind != want.kind || chunk.index != want.index || chunk.data.len() != expected as usize
    {
        return Err(Stop::Failed(Reason::BadChunk));
    }
    target
        .write(offset, chunk.data)
        .map_err(|f| Stop::Failed(f.into()))
}
