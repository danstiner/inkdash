//! The messages that move an image from the add-on to the device, and the device's report of
//! what it runs. The device asks for one chunk at a time and writes it before asking for the
//! next, so a transfer is `Offer`, then `Want` and `Chunk` in turn, then `Outcome`.

use minicbor::decode;
use minicbor::encode::{self, Encoder, Write};
use minicbor::{Decode, Encode};

/// The most bytes one chunk may carry. The device chooses the length it asks for; the
/// add-on refuses more, and a message that has more does not decode.
pub const MAX_CHUNK: u32 = 64 * 1024;

/// What an image is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
#[cbor(index_only)]
pub enum Kind {
    #[n(0)]
    App,
    #[n(1)]
    Fonts,
}

/// The app slot the device runs from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
#[cbor(index_only)]
pub enum AppSlot {
    #[n(0)]
    Ota0,
    #[n(1)]
    Ota1,
}

/// Whether the running app is confirmed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
#[cbor(index_only)]
pub enum SlotState {
    #[n(0)]
    Confirmed,
    /// Booted but not yet confirmed; no update can begin.
    #[n(1)]
    Pending,
    /// The bootloader keeps no rollback state, as after a USB flash.
    #[n(2)]
    NoRollbackState,
}

/// What the device says about itself after it connects, and again when it changes.
/// Ids are the ones in [`Offer`]: an app's is the first 8 bytes of its ELF's SHA-256, the
/// fonts' is the image's own hash.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct Report {
    #[n(0)]
    pub slot: AppSlot,
    #[n(1)]
    pub state: SlotState,
    /// The running app.
    #[n(2)]
    pub app: u64,
    /// The fonts this app was built for.
    #[n(3)]
    pub fonts_wanted: u64,
    /// The fonts in the partition, if it holds a valid image.
    #[n(4)]
    pub fonts_found: Option<u64>,
    /// Whether the fonts in the partition are the ones in use.
    #[n(5)]
    pub fonts_in_use: bool,
    /// The fonts staged for the next boot, if any.
    #[n(6)]
    pub fonts_staged: Option<u64>,
}

/// The add-on has an image the device may take.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct Offer {
    #[n(0)]
    pub kind: Kind,
    #[n(1)]
    pub id: u64,
    /// Bytes in the whole image.
    #[n(2)]
    pub size: u32,
}

/// The device asks for `length` bytes of the image from `offset`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct Want {
    #[n(0)]
    pub kind: Kind,
    #[n(1)]
    pub id: u64,
    #[n(2)]
    pub offset: u32,
    /// From 1 to [`MAX_CHUNK`].
    #[n(3)]
    pub length: u32,
}

impl Want {
    pub(crate) fn check(&self) -> Result<(), &'static str> {
        check_span(self.offset, self.length)
    }
}

/// The bytes asked for. They borrow from the received message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct Chunk<'a> {
    #[n(0)]
    pub kind: Kind,
    #[n(1)]
    pub id: u64,
    #[n(2)]
    pub offset: u32,
    /// From 1 to [`MAX_CHUNK`] bytes.
    #[b(3)]
    #[cbor(with = "minicbor::bytes")]
    pub data: &'a [u8],
}

impl Chunk<'_> {
    pub(crate) fn check(&self) -> Result<(), &'static str> {
        let length = u32::try_from(self.data.len()).map_err(|_| "chunk too long")?;
        check_span(self.offset, length)
    }
}

/// A span of 1 to `MAX_CHUNK` bytes that ends within a `u32`.
fn check_span(offset: u32, length: u32) -> Result<(), &'static str> {
    if length == 0 {
        Err("empty span")
    } else if length > MAX_CHUNK {
        Err("span over the chunk cap")
    } else if offset.checked_add(length).is_none() {
        Err("span ends past u32")
    } else {
        Ok(())
    }
}

/// Why a device did not take an image.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
#[cbor(index_only)]
pub enum Reason {
    /// The running app is not confirmed yet.
    #[n(0)]
    Pending,
    #[n(1)]
    TooLarge,
    #[n(2)]
    NotWanted,
    #[n(3)]
    WrongProject,
    #[n(4)]
    WrongId,
    #[n(5)]
    BadOffset,
    #[n(6)]
    Flash,
    #[n(7)]
    Verify,
    #[n(8)]
    TimedOut,
}

/// How a transfer ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Every byte is written and checked.
    Written,
    /// The device would not begin.
    Refused(Reason),
    /// The device began and could not finish.
    Failed(Reason),
}

/// The device's last word on an offer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub kind: Kind,
    pub id: u64,
    pub verdict: Verdict,
}

#[derive(Encode, Decode)]
#[cbor(index_only)]
enum Status {
    #[n(0)]
    Written,
    #[n(1)]
    Refused,
    #[n(2)]
    Failed,
}

/// `Outcome` on the wire: a reason goes with `Refused` and `Failed` and with nothing else.
#[derive(Encode, Decode)]
struct OutcomeWire {
    #[n(0)]
    kind: Kind,
    #[n(1)]
    id: u64,
    #[n(2)]
    status: Status,
    #[n(3)]
    #[cbor(skip_if = "Option::is_none")]
    reason: Option<Reason>,
}

impl<C> Encode<C> for Outcome {
    fn encode<W: Write>(
        &self,
        e: &mut Encoder<W>,
        ctx: &mut C,
    ) -> Result<(), encode::Error<W::Error>> {
        let (status, reason) = match self.verdict {
            Verdict::Written => (Status::Written, None),
            Verdict::Refused(r) => (Status::Refused, Some(r)),
            Verdict::Failed(r) => (Status::Failed, Some(r)),
        };
        OutcomeWire {
            kind: self.kind,
            id: self.id,
            status,
            reason,
        }
        .encode(e, ctx)
    }
}

impl<'b, C> Decode<'b, C> for Outcome {
    fn decode(d: &mut decode::Decoder<'b>, ctx: &mut C) -> Result<Self, decode::Error> {
        let wire = OutcomeWire::decode(d, ctx)?;
        let verdict = match (wire.status, wire.reason) {
            (Status::Written, None) => Verdict::Written,
            (Status::Refused, Some(r)) => Verdict::Refused(r),
            (Status::Failed, Some(r)) => Verdict::Failed(r),
            (Status::Written, Some(_)) => {
                return Err(decode::Error::message("a written outcome has a reason"));
            }
            _ => {
                return Err(decode::Error::message(
                    "an outcome that failed has no reason",
                ));
            }
        };
        Ok(Outcome {
            kind: wire.kind,
            id: wire.id,
            verdict,
        })
    }
}
