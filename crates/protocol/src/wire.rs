use std::convert::Infallible;

use minicbor::{Decode, Decoder, Encode, Encoder};

use crate::{CURRENT, Context, DashState, Version};

/// Seconds between heartbeats when nothing else is sent.
pub const HEARTBEAT_S: u64 = 60;

/// The add-on's clock when it sent a message, as it reads locally. The instant itself is
/// `Context::now`, which every message carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct Stamp<'a> {
    #[n(0)]
    pub time: &'a str,
    #[n(1)]
    pub day: &'a str,
}

/// What the add-on sends the device. Reading borrows from the received bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToDevice<'a> {
    State {
        stamp: Stamp<'a>,
        state: DashState<'a>,
    },
    Heartbeat {
        stamp: Stamp<'a>,
        context: Context,
    },
}

const T_STATE: u64 = 0;
const T_HEARTBEAT: u64 = 1;

#[derive(Decode)]
struct StateBody<'a> {
    #[b(0)]
    stamp: Stamp<'a>,
    #[b(1)]
    state: DashState<'a>,
}

#[derive(Decode)]
struct HeartbeatBody<'a> {
    #[b(0)]
    stamp: Stamp<'a>,
    #[n(1)]
    context: Context,
}

/// What a device says about itself when it connects, as request headers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hello {
    pub protocol: Version,
    /// An id that stays the same for one device.
    pub device: String,
    pub firmware: String,
}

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

type Out<'w> = Encoder<&'w mut Vec<u8>>;

/// A message the wire carries: a type number, then a body.
pub trait Message<'b>: Sized {
    fn type_id(&self) -> u64;

    fn encode_body(&self, e: &mut Out) -> Result<(), minicbor::encode::Error<Infallible>>;

    /// `None` for a type this build does not know.
    fn decode_body(
        type_id: u64,
        d: &mut Decoder<'b>,
    ) -> Result<Option<Self>, minicbor::decode::Error>;
}

impl<'b> Message<'b> for ToDevice<'b> {
    fn type_id(&self) -> u64 {
        match self {
            ToDevice::State { .. } => T_STATE,
            ToDevice::Heartbeat { .. } => T_HEARTBEAT,
        }
    }

    fn encode_body(&self, e: &mut Out) -> Result<(), minicbor::encode::Error<Infallible>> {
        match self {
            ToDevice::State { stamp, state } => e.array(2)?.encode(stamp)?.encode(state)?,
            ToDevice::Heartbeat { stamp, context } => e.array(2)?.encode(stamp)?.encode(context)?,
        };
        Ok(())
    }

    fn decode_body(
        type_id: u64,
        d: &mut Decoder<'b>,
    ) -> Result<Option<Self>, minicbor::decode::Error> {
        Ok(Some(match type_id {
            T_STATE => {
                let StateBody { stamp, state } = d.decode()?;
                ToDevice::State { stamp, state }
            }
            T_HEARTBEAT => {
                let HeartbeatBody { stamp, context } = d.decode()?;
                ToDevice::Heartbeat { stamp, context }
            }
            _ => return Ok(None),
        }))
    }
}

/// One CBOR array: `[major, minor, type, body]`.
pub fn encode<'b>(message: &impl Message<'b>) -> Vec<u8> {
    let mut out = Vec::new();
    let mut e = Encoder::new(&mut out);
    let written = e
        .array(4)
        .and_then(|e| e.u16(CURRENT.major))
        .and_then(|e| e.u16(CURRENT.minor))
        .and_then(|e| e.u64(message.type_id()))
        .map(|_| ())
        .and_then(|()| message.encode_body(&mut e));
    written.expect("messages are plain data");
    out
}

/// Reads the version first, so another major never needs the rest to parse.
/// Strings in the message borrow from `bytes`.
/// Bytes after the message are ignored: one message is one frame.
pub fn decode<'b, T: Message<'b>>(bytes: &'b [u8]) -> Result<Read<T>, Error> {
    let mut d = Decoder::new(bytes);
    let len = d.array().map_err(Error::Cbor)?;
    if len.is_some_and(|n| n < 2) {
        return Err(Error::NoVersion);
    }
    let (Ok(major), Ok(minor)) = (d.u16(), d.u16()) else {
        return Err(Error::NoVersion);
    };
    let written = Version { major, minor };
    if !CURRENT.can_read(written) {
        return Ok(Read::UpdateNeeded(written));
    }
    if len.is_some_and(|n| n < 3) {
        return Err(Error::Cbor(minicbor::decode::Error::message("no type")));
    }
    let type_id = d.u64().map_err(Error::Cbor)?;
    match T::decode_body(type_id, &mut d).map_err(Error::Cbor)? {
        Some(message) => Ok(Read::Message(message)),
        None => Ok(Read::Unknown),
    }
}
