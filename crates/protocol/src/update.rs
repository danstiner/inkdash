//! The messages that move an image from the add-on to the device, and the device's report of
//! what it runs. The device asks for one chunk at a time and writes it before asking for the
//! next, so a transfer is `Offer`, then `Want` and `Chunk` in turn, then `Outcome`.
//!
//! One offer stands at a time: until its `Outcome` or the close of the connection. The add-on
//! offers again after an `Outcome`. A second `Offer` before the first's `Outcome`, whether
//! the device is waiting or mid-transfer, is a protocol error, and the device answers
//! `Failed(Protocol)` for the held offer. The add-on's only way to withdraw an offer is to
//! close the connection; it learns whether the device is ready from the device's `Report`,
//! which is sent again when the slot state changes.

use std::fmt;

use minicbor::decode::{self, Decoder};
use minicbor::encode::{self, Encoder, Write};
use minicbor::{Decode, Encode};

/// The size of a chunk: the device asks for an image one chunk at a time, and every chunk is
/// this many bytes except the last, which is the remainder. 4 KiB is one flash sector and
/// keeps the receive buffer small. With one request in flight each chunk costs a round
/// trip, so this is roughly 30% slower than a chunk the size of the TCP window (5760
/// bytes); that trade was accepted.
pub const CHUNK: u32 = 4 * 1024;

/// The bytes of an [`Id`].
pub const ID_LEN: usize = 16;

/// Which image this is: for an app, the first 16 bytes of its ELF's SHA-256; for a locale
/// pack, the first 16 bytes of its hash field. Identity only; integrity and authenticity
/// are the full hash and the signature.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Id([u8; ID_LEN]);

impl Id {
    pub const fn new(bytes: [u8; ID_LEN]) -> Id {
        Id(bytes)
    }

    pub const fn as_bytes(&self) -> &[u8; ID_LEN] {
        &self.0
    }
}

/// The first 16 hex digits, enough for a log line.
impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0[..8].iter().try_for_each(|b| write!(f, "{b:02x}"))
    }
}

impl fmt::Debug for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Id(")?;
        self.0.iter().try_for_each(|b| write!(f, "{b:02x}"))?;
        f.write_str(")")
    }
}

/// A CBOR byte string of exactly [`ID_LEN`] bytes.
impl<C> Encode<C> for Id {
    fn encode<W: Write>(
        &self,
        e: &mut Encoder<W>,
        _: &mut C,
    ) -> Result<(), encode::Error<W::Error>> {
        e.bytes(&self.0)?.ok()
    }
}

impl<'b, C> Decode<'b, C> for Id {
    fn decode(d: &mut Decoder<'b>, _: &mut C) -> Result<Self, decode::Error> {
        let bytes = d.bytes()?;
        let bytes = <[u8; ID_LEN]>::try_from(bytes)
            .map_err(|_| decode::Error::message("an id is 16 bytes"))?;
        Ok(Id(bytes))
    }
}

/// The most bytes of a locale pack's language tag.
pub const TAG_MAX: usize = 16;

/// A pack's language tag, BCP-47 text such as `en` or `pt-BR`, in a fixed size so
/// [`Report`] stays `Copy`. Only ASCII letters, digits and `-` make a tag, so a tag is safe to
/// log as it is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Tag {
    bytes: [u8; TAG_MAX],
    len: u8,
}

impl Tag {
    /// `None` when the text is longer than [`TAG_MAX`] bytes or has a character other than an
    /// ASCII letter, digit or `-`. The empty tag is allowed: a pack of a format this app does
    /// not read has none.
    pub fn new(text: &str) -> Option<Tag> {
        if text.len() > TAG_MAX || !text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            return None;
        }
        let mut bytes = [0; TAG_MAX];
        bytes[..text.len()].copy_from_slice(text.as_bytes());
        Some(Tag {
            bytes,
            len: text.len() as u8,
        })
    }

    pub fn as_str(&self) -> &str {
        // The bytes are ASCII, copied in `new`.
        std::str::from_utf8(&self.bytes[..usize::from(self.len)]).unwrap_or("")
    }
}

impl fmt::Display for Tag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl fmt::Debug for Tag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Tag({:?})", self.as_str())
    }
}

/// CBOR text of at most [`TAG_MAX`] bytes.
impl<C> Encode<C> for Tag {
    fn encode<W: Write>(
        &self,
        e: &mut Encoder<W>,
        _: &mut C,
    ) -> Result<(), encode::Error<W::Error>> {
        e.str(self.as_str())?.ok()
    }
}

impl<'b, C> Decode<'b, C> for Tag {
    fn decode(d: &mut Decoder<'b>, _: &mut C) -> Result<Self, decode::Error> {
        Tag::new(d.str()?).ok_or_else(|| {
            decode::Error::message("a tag is at most 16 bytes of ASCII letters, digits and '-'")
        })
    }
}

/// What an image is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
#[cbor(index_only)]
pub enum Kind {
    #[n(0)]
    App,
    #[n(1)]
    Locale,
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

/// Why the partition's content is not valid.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
#[cbor(index_only)]
pub enum Invalid {
    /// Shorter than its header says, or than a header.
    #[n(0)]
    Short,
    /// The hash does not match.
    #[n(1)]
    Hash,
    /// A directory entry is out of bounds or malformed.
    #[n(2)]
    Entry,
}

/// What the `locale` partition holds, as read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub enum Held {
    /// No pack: the magic is missing.
    #[n(0)]
    Empty,
    #[n(1)]
    Invalid(#[n(0)] Invalid),
    /// A pack's header.
    #[n(2)]
    Header {
        #[n(0)]
        format: u16,
        #[n(1)]
        tag: Tag,
        #[n(2)]
        id: Id,
    },
    /// The device is still checking the partition and has not finished reading it.
    #[n(3)]
    Checking,
}

/// Why the device draws with its built-in font and English.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
#[cbor(index_only)]
pub enum Why {
    #[n(0)]
    NoPack,
    /// The pack is in a format this app does not read.
    #[n(1)]
    Format,
    #[n(2)]
    MissingFont,
    #[n(3)]
    BadFont,
    /// The pack was the one loading when the device last reset.
    #[n(4)]
    Guard,
    /// An update is being written.
    #[n(5)]
    Updating,
    /// The report was sent before the UI had settled.
    #[n(6)]
    NotSettled,
}

/// What the device draws with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub enum Using {
    /// The pack in the partition.
    #[n(0)]
    Pack,
    #[n(1)]
    BuiltIn(#[n(0)] Why),
}

/// What the device says about itself after it connects, and again when it changes. Every
/// field is a fact read from flash or from the running app; the device never says what it
/// wants. The app's version is not repeated: the hello carries it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct Report {
    #[n(0)]
    pub slot: AppSlot,
    #[n(1)]
    pub state: SlotState,
    /// The running app.
    #[n(2)]
    pub app: Id,
    /// What the `locale` partition holds.
    #[n(3)]
    pub locale: Held,
    /// What the device draws with.
    #[n(4)]
    pub using: Using,
    /// The battery, as far as the device knows it. Reports from firmware that does not read
    /// the battery have no such item and decode as `None`; so does an item this build cannot
    /// read.
    #[n(5)]
    #[cbor(decode_with = "decode_battery")]
    pub battery: Option<Battery>,
}

/// What the device says of its battery: how full it is, and whether the device is plugged in.
/// Each is said as far as the device can tell it; a battery it can tell nothing of is not
/// reported at all.
///
/// On the wire it is one unsigned number. Bit 7 is set while plugged in. The low seven bits are
/// the state of charge, `0..=100`, or `SOC_UNKNOWN` (127) for one the device cannot tell.
/// `101..=126` are for later use, and this build reads them as a charge it cannot tell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Battery {
    /// The state of charge in percent, from 0 to 100, or `None` when the device cannot tell it:
    /// a board that estimates the charge from the voltage cannot while it charges.
    pub soc: Option<u8>,
    /// Whether the input supply is good, charging or not: a full battery on a charger is
    /// plugged in.
    pub plugged_in: bool,
}

/// The largest state of charge, in percent.
const SOC_MAX: u8 = 100;

/// The low seven bits of the wire code for a state of charge the device cannot tell.
const SOC_UNKNOWN: u8 = 0x7f;

/// The bit of the wire code that says the device is plugged in; the rest is the state of charge.
const PLUGGED_IN: u8 = 0x80;

impl Battery {
    /// The wire code, or `None` for a charge over 100, which no code stands for.
    fn code(self) -> Option<u8> {
        let soc = match self.soc {
            None => SOC_UNKNOWN,
            Some(soc) if soc <= SOC_MAX => soc,
            Some(_) => return None,
        };
        Some(if self.plugged_in {
            PLUGGED_IN | soc
        } else {
            soc
        })
    }

    /// The battery a wire code stands for. Every code stands for one: a charge this build does
    /// not know is a charge it cannot tell.
    fn from_code(code: u8) -> Battery {
        let soc = code & !PLUGGED_IN;
        Battery {
            soc: (soc <= SOC_MAX).then_some(soc),
            plugged_in: code & PLUGGED_IN != 0,
        }
    }
}

impl<C> Encode<C> for Battery {
    fn encode<W: Write>(
        &self,
        e: &mut Encoder<W>,
        _: &mut C,
    ) -> Result<(), encode::Error<W::Error>> {
        let code = self
            .code()
            .ok_or_else(|| encode::Error::message("battery charge over 100"))?;
        e.u8(code)?;
        Ok(())
    }
}

/// Reads the report's battery item. One that a later build wrote, which this build cannot read
/// (not a number of one byte), is skipped and reads as `None`, so the rest of the report still
/// reads.
fn decode_battery<C>(d: &mut Decoder<'_>, _: &mut C) -> Result<Option<Battery>, decode::Error> {
    let code = d.probe().u8().ok();
    d.skip()?;
    Ok(code.map(Battery::from_code))
}

impl fmt::Display for AppSlot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            AppSlot::Ota0 => "ota_0",
            AppSlot::Ota1 => "ota_1",
        })
    }
}

impl fmt::Display for SlotState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            SlotState::Confirmed => "confirmed",
            SlotState::Pending => "pending",
            SlotState::NoRollbackState => "no rollback state",
        })
    }
}

impl fmt::Display for Held {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Held::Empty => f.write_str("nothing"),
            Held::Invalid(Invalid::Short) => f.write_str("a pack that is too short"),
            Held::Invalid(Invalid::Hash) => f.write_str("a pack that does not hash"),
            Held::Invalid(Invalid::Entry) => f.write_str("a pack with a bad entry"),
            Held::Header { format, tag, id } => write!(f, "{tag} format {format} {id}"),
            Held::Checking => f.write_str("a pack still being checked"),
        }
    }
}

impl fmt::Display for Why {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Why::NoPack => "no pack",
            Why::Format => "format",
            Why::MissingFont => "missing font",
            Why::BadFont => "bad font",
            Why::Guard => "guard",
            Why::Updating => "updating",
            Why::NotSettled => "not settled",
        })
    }
}

/// `battery 72 %` or `battery unknown`, and plugged in, `battery plugged in` or
/// `battery 72 %, plugged in`.
impl fmt::Display for Battery {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self.soc, self.plugged_in) {
            (Some(soc), false) => write!(f, "battery {soc} %"),
            (Some(soc), true) => write!(f, "battery {soc} %, plugged in"),
            (None, false) => f.write_str("battery unknown"),
            (None, true) => f.write_str("battery plugged in"),
        }
    }
}

/// `app <id> on <slot>, <state>; locale <pack>, in use`, or when the built-in font is used,
/// `locale built-in (<why>), partition holds <pack>`. Only a few fixed words, hex and a
/// validated tag, so a line is safe to log as it is.
impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "app {} on {}, {}; ", self.app, self.slot, self.state)?;
        match (self.using, self.locale) {
            (Using::Pack, Held::Header { .. }) => write!(f, "locale {}, in use", self.locale),
            (Using::Pack, held) => write!(f, "locale pack in use, partition holds {held}"),
            (Using::BuiltIn(why), held) => {
                write!(f, "locale built-in ({why}), partition holds {held}")
            }
        }
    }
}

/// The add-on has an image the device should have. The offer stands until its [`Outcome`] or
/// until the connection closes; the device starts it when its own conditions allow, by
/// sending the first [`Want`], and may wait as long as it likes. One attempt uses the offer
/// up, and the add-on offers again after the `Outcome`. A second offer before then, waiting or
/// mid-transfer, is a protocol error: the device answers `Failed(`[`Reason::Protocol`]`)` for
/// the held offer. Only closing the connection withdraws an offer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct Offer {
    #[n(0)]
    pub kind: Kind,
    #[n(1)]
    pub id: Id,
    /// Bytes in the whole image, at least 1.
    #[n(2)]
    pub size: u32,
}

impl Offer {
    pub(crate) fn check(&self) -> Result<(), &'static str> {
        if self.size == 0 {
            Err("empty image")
        } else {
            Ok(())
        }
    }
}

/// The device asks for chunk `index` of the image: the [`CHUNK`] bytes from `index * CHUNK`,
/// or what is left of the image if it ends first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct Want {
    #[n(0)]
    pub kind: Kind,
    /// `index * CHUNK` fits a `u32`.
    #[n(1)]
    pub index: u32,
}

impl Want {
    pub(crate) fn check(&self) -> Result<(), &'static str> {
        check_index(self.index)
    }
}

/// Chunk `index` of the image, the answer to a [`Want`]. It borrows from the received
/// message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct Chunk<'a> {
    #[n(0)]
    pub kind: Kind,
    #[n(1)]
    pub index: u32,
    /// From 1 to [`CHUNK`] bytes: exactly [`CHUNK`] unless this is the image's last chunk.
    #[b(2)]
    #[cbor(with = "minicbor::bytes")]
    pub data: &'a [u8],
}

impl Chunk<'_> {
    pub(crate) fn check(&self) -> Result<(), &'static str> {
        if self.data.is_empty() {
            Err("empty chunk")
        } else if self.data.len() > CHUNK as usize {
            Err("chunk over the chunk size")
        } else {
            check_index(self.index)
        }
    }
}

fn check_index(index: u32) -> Result<(), &'static str> {
    index
        .checked_mul(CHUNK)
        .map(drop)
        .ok_or("chunk starts past u32")
}

/// Why a device did not take an image.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
#[cbor(index_only)]
pub enum Reason {
    #[n(1)]
    TooLarge,
    /// The offered image is the one the device already has.
    #[n(2)]
    AlreadyHere,
    #[n(3)]
    WrongProject,
    /// The image's own id is not the offered one.
    #[n(4)]
    WrongId,
    /// A chunk of another kind, index or length than the one asked for.
    #[n(5)]
    BadChunk,
    #[n(6)]
    Flash,
    #[n(7)]
    Verify,
    #[n(8)]
    TimedOut,
    /// Not a pack, or a format this app does not read.
    #[n(9)]
    Unreadable,
    /// No signature, or one by a key this app does not trust.
    #[n(10)]
    Unsigned,
    /// The add-on broke a rule of the protocol, as by offering again before the outcome of the held offer.
    #[n(12)]
    Protocol,
    /// This device cannot take updates of this kind yet.
    #[n(13)]
    Unsupported,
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
    pub id: Id,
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
    id: Id,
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
