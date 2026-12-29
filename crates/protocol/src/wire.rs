use std::convert::Infallible;

use minicbor::encode::{self, Write, write::Cursor};
use minicbor::{Decoder, Encoder};

use crate::cooking::{Cookbook, Recipe};
use crate::request::{Request, Response};
use crate::showcase::Picture;
use crate::weather::page::Page;
use crate::{
    CURRENT, Chunk, Context, DashState, Log, Logged, Offer, Outcome, Report, Version, Want,
};

/// What the add-on sends the device. Reading borrows from the received bytes.
// A state is read in place and dropped; boxing it would allocate on every read.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq)]
pub enum ToDevice<'a> {
    State(DashState<'a>),
    Heartbeat(Context),
    /// An image the device may take.
    Offer(Offer),
    /// Bytes of an offered image, the answer to a [`FromDevice::Want`].
    Chunk(Chunk<'a>),
    /// The add-on has kept the device's log lines up to a number.
    Logged(Logged),
    /// How a request ended, the answer to a [`FromDevice::Request`].
    Response(Response),
    /// The recipes to browse, sent only in answer to a request.
    Cookbook(Cookbook<'a>),
    /// One recipe, sent only in answer to a request.
    Recipe(Recipe<'a>),
    /// One picture, likewise.
    Picture(Picture<'a>),
    /// The weather page's data, likewise.
    WeatherPage(Page<'a>),
}

/// What the device sends the add-on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FromDevice<'a> {
    Report(Report),
    Want(Want),
    Outcome(Outcome),
    /// Log lines for the add-on to keep. The device sends them unasked, when it has some. It
    /// borrows from the received message.
    Log(Log<'a>),
    /// A request for the add-on to do something.
    Request(Request),
    /// The device asks the add-on to read its calendars from their sources now, because the
    /// device is showing them. The answer is a state, sent only if one changed. An add-on that
    /// does not know the message skips it.
    Refresh,
}

const T_STATE: u64 = 0;
const T_HEARTBEAT: u64 = 1;
const T_OFFER: u64 = 2;
const T_CHUNK: u64 = 3;
const T_LOGGED: u64 = 4;
const T_RESPONSE: u64 = 5;
const T_COOKBOOK: u64 = 6;
const T_RECIPE: u64 = 7;
const T_PICTURE: u64 = 8;
const T_WEATHER_PAGE: u64 = 9;

const T_REPORT: u64 = 0;
const T_WANT: u64 = 1;
const T_OUTCOME: u64 = 2;
const T_LOG: u64 = 3;
const T_REQUEST: u64 = 4;
const T_REFRESH: u64 = 5;

/// What a device says about itself when it connects, as request headers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hello {
    pub protocol: Version,
    /// The last six hex digits of the device's MAC. It stays the same for one device;
    /// `from_headers` only checks that it is not empty.
    pub device: String,
    pub firmware: String,
}

/// The upgrade response's header naming the add-on's build, as the request's headers name the
/// device's.
pub const ADDON_HEADER: &str = "Addon";

const H_PROTOCOL: &str = "Protocol";
const H_DEVICE: &str = "Device";
const H_FIRMWARE: &str = "Firmware";

impl Hello {
    pub fn headers(&self) -> [(&'static str, String); 3] {
        [
            (H_PROTOCOL, self.protocol.to_string()),
            (H_DEVICE, self.device.clone()),
            (H_FIRMWARE, self.firmware.clone()),
        ]
    }

    /// `get` looks a header up by name and must ignore case, as HTTP header names do.
    /// `None` when a header is missing, `device` is empty or the version does not parse.
    pub fn from_headers<'a>(get: impl Fn(&str) -> Option<&'a str>) -> Option<Hello> {
        let (major, minor) = get(H_PROTOCOL)?.split_once('.')?;
        let device = get(H_DEVICE).filter(|d| !d.is_empty())?;
        Some(Hello {
            protocol: Version {
                major: major.parse().ok()?,
                minor: minor.parse().ok()?,
            },
            device: device.to_owned(),
            firmware: get(H_FIRMWARE)?.to_owned(),
        })
    }
}

/// What reading a message found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Read<T> {
    Message(T),
    /// A type this build does not know.
    Unknown,
    /// Written by another major version.
    UpdateNeeded(Version),
}

#[derive(Debug)]
pub enum Error {
    /// No version, or one that is not `[major, minor]`.
    NoVersion,
    Cbor(minicbor::decode::Error),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::NoVersion => f.write_str("message has no protocol version"),
            Error::Cbor(e) => write!(f, "bad message: {e}"),
        }
    }
}

impl std::error::Error for Error {}

/// A message the wire carries: a type number, then a body.
pub trait Message<'b>: Sized {
    fn type_id(&self) -> u64;

    /// An `Err` that is not a write error means the message is not one the wire may carry.
    fn encode_body<W: Write>(&self, e: &mut Encoder<W>) -> Result<(), encode::Error<W::Error>>;

    /// `None` for a type this build does not know.
    fn decode_body(
        type_id: u64,
        d: &mut Decoder<'b>,
    ) -> Result<Option<Self>, minicbor::decode::Error>;
}

impl<'b> Message<'b> for ToDevice<'b> {
    fn type_id(&self) -> u64 {
        match self {
            ToDevice::State(_) => T_STATE,
            ToDevice::Heartbeat(_) => T_HEARTBEAT,
            ToDevice::Offer(_) => T_OFFER,
            ToDevice::Chunk(_) => T_CHUNK,
            ToDevice::Logged(_) => T_LOGGED,
            ToDevice::Response(_) => T_RESPONSE,
            ToDevice::Cookbook(_) => T_COOKBOOK,
            ToDevice::Recipe(_) => T_RECIPE,
            ToDevice::Picture(_) => T_PICTURE,
            ToDevice::WeatherPage(_) => T_WEATHER_PAGE,
        }
    }

    fn encode_body<W: Write>(&self, e: &mut Encoder<W>) -> Result<(), encode::Error<W::Error>> {
        match self {
            ToDevice::State(state) => e.encode(state)?,
            ToDevice::Heartbeat(context) => e.encode(context)?,
            ToDevice::Offer(offer) => {
                offer.check().map_err(encode::Error::message)?;
                e.encode(offer)?
            }
            ToDevice::Chunk(chunk) => {
                chunk.check().map_err(encode::Error::message)?;
                e.encode(chunk)?
            }
            ToDevice::Logged(logged) => e.encode(logged)?,
            ToDevice::Response(response) => e.encode(response)?,
            ToDevice::Cookbook(cookbook) => e.encode(cookbook)?,
            ToDevice::Recipe(recipe) => e.encode(recipe)?,
            ToDevice::Picture(picture) => e.encode(picture)?,
            ToDevice::WeatherPage(page) => e.encode(page)?,
        };
        Ok(())
    }

    fn decode_body(
        type_id: u64,
        d: &mut Decoder<'b>,
    ) -> Result<Option<Self>, minicbor::decode::Error> {
        Ok(Some(match type_id {
            T_STATE => ToDevice::State(d.decode()?),
            T_HEARTBEAT => ToDevice::Heartbeat(d.decode()?),
            T_OFFER => {
                let offer: Offer = d.decode()?;
                offer.check().map_err(minicbor::decode::Error::message)?;
                ToDevice::Offer(offer)
            }
            T_CHUNK => {
                let chunk: Chunk = d.decode()?;
                chunk.check().map_err(minicbor::decode::Error::message)?;
                ToDevice::Chunk(chunk)
            }
            T_LOGGED => ToDevice::Logged(d.decode()?),
            T_RESPONSE => ToDevice::Response(d.decode()?),
            T_COOKBOOK => ToDevice::Cookbook(d.decode()?),
            T_RECIPE => ToDevice::Recipe(d.decode()?),
            T_PICTURE => ToDevice::Picture(d.decode()?),
            T_WEATHER_PAGE => ToDevice::WeatherPage(d.decode()?),
            _ => return Ok(None),
        }))
    }
}

impl<'b> Message<'b> for FromDevice<'b> {
    fn type_id(&self) -> u64 {
        match self {
            FromDevice::Report(_) => T_REPORT,
            FromDevice::Want(_) => T_WANT,
            FromDevice::Outcome(_) => T_OUTCOME,
            FromDevice::Log(_) => T_LOG,
            FromDevice::Request(_) => T_REQUEST,
            FromDevice::Refresh => T_REFRESH,
        }
    }

    fn encode_body<W: Write>(&self, e: &mut Encoder<W>) -> Result<(), encode::Error<W::Error>> {
        match self {
            FromDevice::Report(report) => e.encode(report)?,
            FromDevice::Want(want) => {
                want.check().map_err(encode::Error::message)?;
                e.encode(want)?
            }
            FromDevice::Outcome(outcome) => e.encode(outcome)?,
            FromDevice::Log(log) => {
                log.check().map_err(encode::Error::message)?;
                e.encode(log)?
            }
            FromDevice::Request(request) => e.encode(request)?,
            // An empty map, so a later field may be added without a new type.
            FromDevice::Refresh => e.map(0)?,
        };
        Ok(())
    }

    fn decode_body(
        type_id: u64,
        d: &mut Decoder<'b>,
    ) -> Result<Option<Self>, minicbor::decode::Error> {
        Ok(Some(match type_id {
            T_REPORT => FromDevice::Report(d.decode()?),
            T_WANT => {
                let want: Want = d.decode()?;
                want.check().map_err(minicbor::decode::Error::message)?;
                FromDevice::Want(want)
            }
            T_OUTCOME => FromDevice::Outcome(d.decode()?),
            T_LOG => {
                let log: Log = d.decode()?;
                log.check().map_err(minicbor::decode::Error::message)?;
                FromDevice::Log(log)
            }
            T_REQUEST => FromDevice::Request(d.decode()?),
            T_REFRESH => {
                d.skip()?;
                FromDevice::Refresh
            }
            _ => return Ok(None),
        }))
    }
}

fn write_envelope<'b, W: Write>(
    message: &impl Message<'b>,
    e: &mut Encoder<W>,
) -> Result<(), encode::Error<W::Error>> {
    e.array(4)?
        .u16(CURRENT.major)?
        .u16(CURRENT.minor)?
        .u64(message.type_id())?;
    message.encode_body(e)
}

/// One CBOR array: `[major, minor, type, body]`.
///
/// Panics on a message the wire may not carry, such as a `Chunk` of no bytes or a `State`
/// with a calendar out of its bounds; use [`encode_into`] where that must be handled.
pub fn encode<'b>(message: &impl Message<'b>) -> Vec<u8> {
    let mut out = Vec::new();
    let mut e = Encoder::new(&mut out);
    let written: Result<(), encode::Error<Infallible>> = write_envelope(message, &mut e);
    written.expect("messages are plain data");
    out
}

/// Why a message was not written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EncodeError {
    /// The buffer is too small. Nothing in it is a message.
    TooSmall,
    /// The message is not one the wire may carry: an `Offer` of no bytes, a `Chunk` of no bytes
    /// or of more than [`CHUNK`](crate::CHUNK), a `Want` or `Chunk` whose index starts past
    /// `u32`, a `Log` that is empty, over [`LOG_MAX`](crate::LOG_MAX) or not whole records, or
    /// a `State` with a [calendar](crate::calendar::Calendar) out of its bounds, or a
    /// [cookbook](crate::cooking::Cookbook), [recipe](crate::cooking::Recipe) or
    /// [picture](crate::Picture) out of its bounds.
    Invalid,
}

impl std::fmt::Display for EncodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            EncodeError::TooSmall => "buffer too small for the message",
            EncodeError::Invalid => "message may not be sent",
        })
    }
}

impl std::error::Error for EncodeError {}

/// Writes what [`encode`] would into `buf` and returns how many bytes it wrote. Allocates
/// nothing. On an error the contents of `buf` are unspecified.
pub fn encode_into<'b>(message: &impl Message<'b>, buf: &mut [u8]) -> Result<usize, EncodeError> {
    let mut e = Encoder::new(Cursor::new(buf));
    write_envelope(message, &mut e).map_err(|err| {
        if err.is_write() {
            EncodeError::TooSmall
        } else {
            EncodeError::Invalid
        }
    })?;
    Ok(e.writer().position())
}

/// Whether an envelope of length `len` has an item left after `read` items.
fn has_item(
    d: &mut Decoder<'_>,
    len: Option<u64>,
    read: u64,
) -> Result<bool, minicbor::decode::Error> {
    match len {
        Some(n) => Ok(read < n),
        None => Ok(d.datatype()? != minicbor::data::Type::Break),
    }
}

/// Whether `bytes` is a [`ToDevice::Chunk`] by its envelope: a version this build reads and
/// the chunk's type. It says nothing of whether the body decodes, so a frame that is a chunk
/// and does not decode can be told from some other message.
pub fn is_chunk(bytes: &[u8]) -> bool {
    let mut d = Decoder::new(bytes);
    let Ok(len) = d.array() else { return false };
    if len.is_some_and(|n| n < 3) {
        return false;
    }
    let (Ok(major), Ok(minor), Ok(type_id)) = (d.u64(), d.u64(), d.u64()) else {
        return false;
    };
    let narrow = |n: u64| u16::try_from(n).unwrap_or(u16::MAX);
    let written = Version {
        major: narrow(major),
        minor: narrow(minor),
    };
    CURRENT.can_read(written) && type_id == T_CHUNK
}

/// Reads the version first, so another major never needs the rest to parse.
/// Strings in the message borrow from `bytes`.
/// Bytes after the message are ignored: one message is one frame.
///
/// A version number is read as any unsigned integer and kept in a `u16`, saturating at
/// `u16::MAX`. A major that does not fit is another major, so it gives `UpdateNeeded`; a
/// minor that does not fit within our major still reads.
pub fn decode<'b, T: Message<'b>>(bytes: &'b [u8]) -> Result<Read<T>, Error> {
    let mut d = Decoder::new(bytes);
    let len = d.array().map_err(Error::Cbor)?;
    if len.is_some_and(|n| n < 2) {
        return Err(Error::NoVersion);
    }
    let (Ok(major), Ok(minor)) = (d.u64(), d.u64()) else {
        return Err(Error::NoVersion);
    };
    let narrow = |n: u64| u16::try_from(n).unwrap_or(u16::MAX);
    let written = Version {
        major: narrow(major),
        minor: narrow(minor),
    };
    if !CURRENT.can_read(written) {
        return Ok(Read::UpdateNeeded(written));
    }
    // A short array must not read its type or body from the bytes after it.
    if !has_item(&mut d, len, 2).map_err(Error::Cbor)? {
        return Err(Error::Cbor(minicbor::decode::Error::message("no type")));
    }
    let type_id = d.u64().map_err(Error::Cbor)?;
    if !has_item(&mut d, len, 3).map_err(Error::Cbor)? {
        return Err(Error::Cbor(minicbor::decode::Error::message("no body")));
    }
    match T::decode_body(type_id, &mut d).map_err(Error::Cbor)? {
        Some(message) => Ok(Read::Message(message)),
        None => Ok(Read::Unknown),
    }
}
