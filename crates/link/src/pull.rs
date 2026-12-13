//! Pulling an image: the device takes the `Offer` it holds, when its own conditions allow
//! (see [`may_start`](crate::may_start)), by sending `Want`s one at a time and writing each
//! `Chunk` into a [`Target`]. A transfer takes the [`Facts`] and asks `may_start` itself, so a
//! caller that forgets cannot start while the app is pending.
//!
//! A transfer is a `Transfer`: which chunk is asked for, and until when. It does no I/O and reads
//! no clock, so whoever holds it stays free between chunks. A session steps one frame by frame;
//! [`pull`] runs one to its end over a [`Peer`] that blocks.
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
    /// The link went before there was a verdict. The target is aborted.
    Lost,
}

/// Takes the held `offer` into `target`, if `facts` allow a start, and returns when the transfer
/// is over. Any frame that is not a chunk goes to `other`. When the facts do not allow it, this
/// is [`Pulled::NotYet`] and nothing happens: starting while the app is pending would erase the
/// slot it may roll back to.
pub fn pull(
    peer: &mut impl Peer,
    target: &mut impl Target,
    offer: &Offer,
    facts: Facts,
    pace: &Pace,
    other: &mut impl FnMut(&[u8]),
) -> Pulled {
    let mut transfer = match Transfer::begin(target, offer, facts, pace, peer.now()) {
        Began::NotYet => return Pulled::NotYet,
        Began::Ended(verdict) => return report(peer, offer, verdict),
        Began::Started(transfer) => transfer,
    };
    loop {
        let want = transfer.want(peer.now());
        if send(peer, &FromDevice::Want(want)).is_err() {
            transfer.lost(target);
            return Pulled::Lost;
        }
        match await_chunk(peer, target, &mut transfer, other) {
            Ok(Step::Next | Step::Other) => {}
            Ok(Step::Ended(verdict)) => return report(peer, offer, verdict),
            Ok(Step::UpdateNeeded(version)) => return Pulled::UpdateNeeded(version),
            Err(Lost) => {
                transfer.lost(target);
                return Pulled::Lost;
            }
        }
    }
}

/// Reads until the chunk asked for is written, or the transfer is over.
fn await_chunk(
    peer: &mut impl Peer,
    target: &mut impl Target,
    transfer: &mut Transfer,
    other: &mut impl FnMut(&[u8]),
) -> Result<Step, Lost> {
    loop {
        if let Some(verdict) = transfer.tick(target, peer.now()) {
            return Ok(Step::Ended(verdict));
        }
        let wait = transfer.wait(peer.now());
        match peer.recv(wait)? {
            Heard::Silence => {}
            Heard::Frame(frame) => match transfer.heard(target, frame) {
                Step::Other => other(frame),
                step => return Ok(step),
            },
        }
    }
}

fn report(peer: &mut impl Peer, offer: &Offer, verdict: Verdict) -> Pulled {
    // If this send is lost, the link's own rules notice.
    let _ = send(peer, &FromDevice::Outcome(outcome(offer, verdict)));
    Pulled::Ended(verdict)
}

/// Room for any `Want` or `Outcome` with its envelope.
const FRAME: usize = 64;

fn send(peer: &mut impl Peer, message: &FromDevice) -> Result<(), Lost> {
    let mut buf = [0_u8; FRAME];
    match encode_into(message, &mut buf) {
        Ok(n) => peer.send(&buf[..n]),
        Err(EncodeError::TooSmall | EncodeError::Invalid) => {
            unreachable!("a want or outcome fits {FRAME} bytes")
        }
    }
}

/// The device's last word on `offer`.
pub(crate) fn outcome(offer: &Offer, verdict: Verdict) -> Outcome {
    Outcome {
        kind: offer.kind,
        id: offer.id,
        verdict,
    }
}

/// A transfer in flight: the chunk asked for, and until when it is waited for. The holder sends
/// each `Want`, passes in each frame and the time, and stops using the transfer once it is over
/// (`Ended`, `UpdateNeeded`, a verdict from `tick`, or `lost`). By then the target is released.
pub(crate) struct Transfer {
    offer: Offer,
    /// The chunk asked for.
    index: u32,
    silent_for: Duration,
    /// When the wait for that chunk runs out.
    deadline: Instant,
}

/// How a transfer began.
pub(crate) enum Began {
    /// The device may not start now (see [`may_start`]). The target was not touched.
    NotYet,
    /// The target has its verdict already: it would not begin, or the image is empty.
    Ended(Verdict),
    /// The target is ready: send `want`.
    Started(Transfer),
}

/// What a frame did to a transfer.
pub(crate) enum Step {
    /// Not this transfer's frame: it is the dashboard's.
    Other,
    /// The chunk is written: send `want` for the next.
    Next,
    /// The target has a verdict, which the add-on is owed as an `Outcome`.
    Ended(Verdict),
    /// The add-on needs a newer version of the protocol than this build reads. The target is
    /// aborted and no outcome is owed, since the add-on cannot read it.
    UpdateNeeded(Version),
}

impl Transfer {
    pub(crate) fn begin(
        target: &mut impl Target,
        offer: &Offer,
        facts: Facts,
        pace: &Pace,
        now: Instant,
    ) -> Began {
        if !may_start(facts) {
            return Began::NotYet;
        }
        match target.begin(offer) {
            Err(Begin::Refused(reason)) => return Began::Ended(Verdict::Refused(reason)),
            Err(Begin::Fault(fault)) => return Began::Ended(Verdict::Failed(fault.into())),
            Ok(()) => {}
        }
        if offer.size == 0 {
            return Began::Ended(finish(target));
        }
        Began::Started(Transfer {
            offer: *offer,
            index: 0,
            silent_for: pace.silent_for,
            deadline: now + pace.silent_for,
        })
    }

    pub(crate) fn offer(&self) -> &Offer {
        &self.offer
    }

    /// The request to send now. The wait for its chunk runs from `now`.
    pub(crate) fn want(&mut self, now: Instant) -> Want {
        self.deadline = now + self.silent_for;
        Want {
            kind: self.offer.kind,
            index: self.index,
        }
    }

    /// How much of the wait is left.
    fn wait(&self, now: Instant) -> Duration {
        self.deadline.saturating_duration_since(now)
    }

    /// A frame arrived. A chunk that does not decode ends the transfer, and so does an offer.
    pub(crate) fn heard(&mut self, target: &mut impl Target, frame: &[u8]) -> Step {
        let failed = match decode::<ToDevice>(frame) {
            Ok(Read::Message(ToDevice::Chunk(chunk))) => match self.accept(target, &chunk) {
                Ok(()) => return self.written(target),
                Err(reason) => reason,
            },
            Ok(Read::Message(ToDevice::Offer(stray))) => {
                log::warn!(
                    "an offer of {} arrived mid-transfer; failing the transfer",
                    stray.id
                );
                Reason::Protocol
            }
            Ok(Read::UpdateNeeded(version)) => {
                target.abort();
                return Step::UpdateNeeded(version);
            }
            Err(_) if is_chunk(frame) => Reason::BadChunk,
            _ => return Step::Other,
        };
        target.abort();
        Step::Ended(Verdict::Failed(failed))
    }

    fn accept(&self, target: &mut impl Target, chunk: &Chunk<'_>) -> Result<(), Reason> {
        // Chunk `index` starts within the offer, so this fits a `u32`.
        let offset = self.index * CHUNK;
        let expected = CHUNK.min(self.offer.size - offset);
        if chunk.kind != self.offer.kind
            || chunk.index != self.index
            || chunk.data.len() != expected as usize
        {
            return Err(Reason::BadChunk);
        }
        target.write(offset, chunk.data).map_err(Reason::from)
    }

    fn written(&mut self, target: &mut impl Target) -> Step {
        self.index += 1;
        if self.index < self.offer.size.div_ceil(CHUNK) {
            Step::Next
        } else {
            Step::Ended(finish(target))
        }
    }

    /// The time passed. A chunk that has not come within the pace ends the transfer.
    pub(crate) fn tick(&mut self, target: &mut impl Target, now: Instant) -> Option<Verdict> {
        if now < self.deadline {
            return None;
        }
        target.abort();
        Some(Verdict::Failed(Reason::TimedOut))
    }

    /// The link went before there was a verdict.
    pub(crate) fn lost(self, target: &mut impl Target) {
        target.abort();
    }
}

fn finish(target: &mut impl Target) -> Verdict {
    // `finish` releases the target, whatever it says, so there is nothing to abort after it.
    match target.finish() {
        Ok(()) => Verdict::Written,
        Err(fault) => Verdict::Failed(fault.into()),
    }
}
