//! Requests from the device to the add-on, and their responses.
//!
//! A kind this build does not know still decodes, so the add-on can respond that it is
//! [`Unknown`](RequestResult::Unknown), and a result this build does not know reads as a
//! failure. Arrays may have no set length, and items after the last known are skipped,
//! which a later minor may add.

use minicbor::decode::{self, Decoder};
use minicbor::encode::{self, Encoder, Write};
use minicbor::{Decode, Encode};

use crate::cooking::RecipeId;
use crate::list::Fields;
use crate::locale::{Temperature, TemperatureScale};
use crate::showcase::PictureId;
use crate::thermostat::Setpoint;
use crate::timer::TIMER_NAME_MAX;

const K_SET_TODO: u64 = 0;
const K_COOKBOOK: u64 = 1;
const K_RECIPE: u64 = 2;
const K_PICTURE: u64 = 3;
const K_START_TIMER: u64 = 4;
const K_PAUSE: u64 = 5;
const K_RESUME: u64 = 6;
const K_DISMISS: u64 = 7;
const K_WEATHER_PAGE: u64 = 8;
const K_SET_SWITCH: u64 = 9;
const K_SET_THERMOSTAT: u64 = 10;
/// What `Unknown` is written as. No reader knows it, so it reads back as `Unknown`.
const K_UNKNOWN: u64 = u16::MAX as u64;

/// One request from the device.
///
/// Encoded as `[seq, kind, ...the kind's fields]`. With the envelope it is at most
/// [`FRAME_TARGET`](crate::FRAME_TARGET) bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Request {
    pub seq: u8,
    pub kind: RequestKind,
}

/// One version of something the add-on sends and the device caches. It changes when the bytes
/// sent do.
pub type ETag = u32;

/// What a request is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestKind {
    /// The cookbook. `etag` is the device's cached copy's: no copy is sent while it is current.
    Cookbook {
        etag: Option<ETag>,
    },
    /// A recipe, likewise.
    Recipe {
        id: RecipeId,
        etag: Option<ETag>,
    },
    /// A picture a state names. One with an id never changes, so there is no `etag`.
    Picture {
        id: PictureId,
    },
    /// A kitchen timer from a recipe step's chip, which `key` names. `step` is the step's
    /// number as the page shows it, from 1, and `recipe` the start of the recipe's name: the
    /// add-on names the timer after both. The add-on checks `step` and `seconds`: it can
    /// respond, and a message refused here gets no response.
    StartTimer {
        key: u32,
        step: u8,
        seconds: u32,
        recipe: ShortName,
    },
    /// The timer `id` stops counting and keeps its time left.
    Pause {
        id: u16,
    },
    Resume {
        id: u16,
    },
    /// The timer `id` goes away.
    Dismiss {
        id: u16,
    },
    /// The weather page's data, as it is now.
    WeatherPage,
    /// The to-do item with this [`Todo::id`](crate::Todo::id) is done, or open again.
    SetTodo {
        id: u32,
        done: bool,
    },
    /// The switch with this [`Switch::id`](crate::Switch::id) goes on, or off.
    SetSwitch {
        id: u32,
        on: bool,
    },
    /// The thermostat's set point becomes `temperature` in `unit`. The add-on refuses a unit
    /// that is not the house's.
    SetThermostat {
        setpoint: Setpoint,
        temperature: Temperature,
        unit: TemperatureScale,
    },
    /// A kind this build does not know, kept so the add-on can say so.
    Unknown,
}

/// The start of a name, at most [`TIMER_NAME_MAX`] bytes, held in place: a request is `Copy`.
/// On the wire it is text.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ShortName {
    len: u8,
    bytes: [u8; TIMER_NAME_MAX],
}

impl ShortName {
    /// `name`, cut after its last whole character that fits.
    pub fn cut(name: &str) -> ShortName {
        let mut len = name.len().min(TIMER_NAME_MAX);
        while !name.is_char_boundary(len) {
            len -= 1;
        }
        let mut bytes = [0; TIMER_NAME_MAX];
        bytes[..len].copy_from_slice(&name.as_bytes()[..len]);
        ShortName {
            len: len as u8,
            bytes,
        }
    }

    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..usize::from(self.len)]).unwrap_or_default()
    }
}

impl core::fmt::Debug for ShortName {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        self.as_str().fmt(f)
    }
}

impl<'b, C> Decode<'b, C> for ShortName {
    fn decode(d: &mut Decoder<'b>, _: &mut C) -> Result<Self, decode::Error> {
        let name = d.str()?;
        if name.len() > TIMER_NAME_MAX {
            return Err(decode::Error::message("name is too long"));
        }
        Ok(ShortName::cut(name))
    }
}

impl<C> Encode<C> for Request {
    fn encode<W: Write>(
        &self,
        e: &mut Encoder<W>,
        _: &mut C,
    ) -> Result<(), encode::Error<W::Error>> {
        let (kind, fields) = match self.kind {
            RequestKind::Cookbook { .. } => (K_COOKBOOK, 1),
            RequestKind::Recipe { .. } => (K_RECIPE, 2),
            RequestKind::Picture { .. } => (K_PICTURE, 1),
            RequestKind::StartTimer { .. } => (K_START_TIMER, 4),
            RequestKind::Pause { .. } => (K_PAUSE, 1),
            RequestKind::Resume { .. } => (K_RESUME, 1),
            RequestKind::Dismiss { .. } => (K_DISMISS, 1),
            RequestKind::SetTodo { .. } => (K_SET_TODO, 2),
            RequestKind::SetSwitch { .. } => (K_SET_SWITCH, 2),
            RequestKind::SetThermostat { .. } => (K_SET_THERMOSTAT, 3),
            RequestKind::WeatherPage => (K_WEATHER_PAGE, 0),
            RequestKind::Unknown => (K_UNKNOWN, 0),
        };
        e.array(2 + fields)?.u8(self.seq)?.u64(kind)?;
        match self.kind {
            RequestKind::Unknown | RequestKind::WeatherPage => {}
            RequestKind::Cookbook { etag } => {
                e.encode(etag)?;
            }
            RequestKind::Recipe { id, etag } => {
                e.encode(id)?.encode(etag)?;
            }
            RequestKind::Picture { id } => {
                e.encode(id)?;
            }
            RequestKind::StartTimer {
                key,
                step,
                seconds,
                recipe,
            } => {
                e.u32(key)?.u8(step)?.u32(seconds)?.str(recipe.as_str())?;
            }
            RequestKind::Pause { id }
            | RequestKind::Resume { id }
            | RequestKind::Dismiss { id } => {
                e.u16(id)?;
            }
            RequestKind::SetTodo { id, done: on } | RequestKind::SetSwitch { id, on } => {
                e.u32(id)?.bool(on)?;
            }
            RequestKind::SetThermostat {
                setpoint,
                temperature,
                unit,
            } => {
                e.encode(setpoint)?.encode(temperature)?.encode(unit)?;
            }
        }
        Ok(())
    }
}

impl<'b, C> Decode<'b, C> for Request {
    fn decode(d: &mut Decoder<'b>, _: &mut C) -> Result<Self, decode::Error> {
        let mut f = Fields::open(d, SHORT)?;
        let seq = f.read(d)?;
        let kind = match f.read::<u64>(d)? {
            K_COOKBOOK => RequestKind::Cookbook { etag: f.read(d)? },
            K_RECIPE => RequestKind::Recipe {
                id: f.read(d)?,
                etag: f.read(d)?,
            },
            K_PICTURE => RequestKind::Picture { id: f.read(d)? },
            K_START_TIMER => RequestKind::StartTimer {
                key: f.read(d)?,
                step: f.read(d)?,
                seconds: f.read(d)?,
                recipe: f.read(d)?,
            },
            K_PAUSE => RequestKind::Pause { id: f.read(d)? },
            K_RESUME => RequestKind::Resume { id: f.read(d)? },
            K_DISMISS => RequestKind::Dismiss { id: f.read(d)? },
            K_SET_TODO => RequestKind::SetTodo {
                id: f.read(d)?,
                done: f.read(d)?,
            },
            K_WEATHER_PAGE => RequestKind::WeatherPage,
            K_SET_SWITCH => RequestKind::SetSwitch {
                id: f.read(d)?,
                on: f.read(d)?,
            },
            K_SET_THERMOSTAT => RequestKind::SetThermostat {
                setpoint: f.read(d)?,
                temperature: f.read(d)?,
                unit: f.read(d)?,
            },
            _ => RequestKind::Unknown,
        };
        f.close(d)?;
        Ok(Request { seq, kind })
    }
}

/// The response to a [`Request`]: `[seq, result]`. With a known result it is at most eight bytes
/// with the envelope.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Response {
    /// The [`Request::seq`] this responds to.
    pub seq: u8,
    pub result: RequestResult,
}

/// How a request ended, as the number sent. Only `Done` is success, and it means the change is
/// already visible: the add-on has sent the response's data message or a state made after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestResult {
    Done = 0,
    /// The add-on will not do it, such as a change to the home over a link without TLS.
    NotAllowed = 1,
    /// The add-on does not know the kind.
    Unknown = 2,
    /// What the request meant is no longer so: a pause after the timer's end.
    Changed = 3,
    /// The home refused or failed.
    Home = 4,
    TimedOut = 5,
    /// The request may have reached the home, but the change did not show in time.
    Unconfirmed = 6,
    /// A result a later minor added: a failure. No reader knows its number, so it reads back
    /// as `Other`.
    Other = u16::MAX as isize,
}

impl RequestResult {
    fn from_number(n: u64) -> RequestResult {
        use RequestResult::*;
        let known = [
            Done,
            NotAllowed,
            Unknown,
            Changed,
            Home,
            TimedOut,
            Unconfirmed,
        ];
        let found = known.into_iter().find(|result| *result as u64 == n);
        found.unwrap_or(Other)
    }
}

impl<C> Encode<C> for Response {
    fn encode<W: Write>(
        &self,
        e: &mut Encoder<W>,
        _: &mut C,
    ) -> Result<(), encode::Error<W::Error>> {
        e.array(2)?.u8(self.seq)?.u64(self.result as u64)?;
        Ok(())
    }
}

impl<'b, C> Decode<'b, C> for Response {
    fn decode(d: &mut Decoder<'b>, _: &mut C) -> Result<Self, decode::Error> {
        let mut f = Fields::open(d, SHORT)?;
        let seq = f.read(d)?;
        let result = RequestResult::from_number(f.read(d)?);
        f.close(d)?;
        Ok(Response { seq, result })
    }
}

/// The text of the error for an array short of a field.
const SHORT: &str = "request is missing a field";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FRAME_TARGET, FromDevice, Read, ToDevice, decode, encode};

    const ID: RecipeId = RecipeId([0xAB; 16]);

    fn encoded(kind: RequestKind) -> Vec<u8> {
        encode(&FromDevice::Request(Request { seq: 0x34, kind }))
    }

    fn read_request(bytes: &[u8]) -> Result<Read<FromDevice<'_>>, crate::Error> {
        decode(bytes)
    }

    #[test]
    fn every_request_fits_one_small_frame_and_round_trips() {
        let kinds = [
            RequestKind::Cookbook {
                etag: Some(u32::MAX),
            },
            RequestKind::Recipe {
                id: ID,
                etag: Some(u32::MAX),
            },
            RequestKind::Picture {
                id: PictureId(u32::MAX),
            },
            RequestKind::StartTimer {
                key: u32::MAX,
                step: u8::MAX,
                seconds: u32::MAX,
                // Cut inside its last character, which has two bytes.
                recipe: ShortName::cut(&"é".repeat(TIMER_NAME_MAX)),
            },
            RequestKind::Pause { id: u16::MAX },
            RequestKind::Resume { id: u16::MAX },
            RequestKind::Dismiss { id: u16::MAX },
            RequestKind::SetTodo {
                id: u32::MAX,
                done: true,
            },
            RequestKind::WeatherPage,
            RequestKind::SetSwitch {
                id: u32::MAX,
                on: true,
            },
            RequestKind::SetThermostat {
                setpoint: Setpoint::Cool,
                temperature: Temperature(i16::MIN),
                unit: TemperatureScale::Fahrenheit,
            },
            RequestKind::Unknown,
        ];
        for kind in kinds {
            let sent = Request { seq: u8::MAX, kind };
            let bytes = encode(&FromDevice::Request(sent));
            assert!(bytes.len() <= FRAME_TARGET, "{kind:?}");
            assert_eq!(
                read_request(&bytes).unwrap(),
                Read::Message(FromDevice::Request(sent))
            );
        }
    }

    #[test]
    fn requests_encode_to_these_bytes() {
        // [1, 0, 4, [seq, kind, ...]]
        let head = [0x84, 0x01, 0x00, 0x04];
        let recipe = [&[0x84, 0x18, 0x34, 0x02, 0x50][..], &[0xAB; 16], &[0xF6]].concat();
        let cases: [(RequestKind, &[u8]); 11] = [
            (
                RequestKind::Cookbook { etag: Some(7) },
                &[0x83, 0x18, 0x34, 0x01, 0x07],
            ),
            (RequestKind::Recipe { id: ID, etag: None }, &recipe),
            (
                RequestKind::Picture { id: PictureId(9) },
                &[0x83, 0x18, 0x34, 0x03, 0x09],
            ),
            (
                RequestKind::StartTimer {
                    key: 0xAABB_CCDD,
                    step: 2,
                    seconds: 600,
                    recipe: ShortName::cut("Soup"),
                },
                &[
                    0x86, 0x18, 0x34, 0x04, 0x1A, 0xAA, 0xBB, 0xCC, 0xDD, 0x02, 0x19, 0x02, 0x58,
                    0x64, b'S', b'o', b'u', b'p',
                ],
            ),
            (
                RequestKind::Pause { id: 3 },
                &[0x83, 0x18, 0x34, 0x05, 0x03],
            ),
            (
                RequestKind::Resume { id: 3 },
                &[0x83, 0x18, 0x34, 0x06, 0x03],
            ),
            (
                RequestKind::Dismiss { id: 3 },
                &[0x83, 0x18, 0x34, 0x07, 0x03],
            ),
            (
                RequestKind::SetTodo { id: 3, done: true },
                &[0x84, 0x18, 0x34, 0x00, 0x03, 0xF5],
            ),
            (RequestKind::WeatherPage, &[0x82, 0x18, 0x34, 0x08]),
            (
                RequestKind::SetSwitch { id: 3, on: true },
                &[0x84, 0x18, 0x34, 0x09, 0x03, 0xF5],
            ),
            (
                RequestKind::SetThermostat {
                    setpoint: Setpoint::Cool,
                    temperature: Temperature(720),
                    unit: TemperatureScale::Fahrenheit,
                },
                &[0x85, 0x18, 0x34, 0x0A, 0x01, 0x19, 0x02, 0xD0, 0x01],
            ),
        ];
        for (kind, body) in cases {
            assert_eq!(encoded(kind), [&head[..], body].concat(), "{kind:?}");
        }
    }

    #[test]
    fn an_unknown_kind_and_a_later_field_are_skipped() {
        // Kind 99 with a text and a map after it.
        let unknown = [
            0x84, 0x01, 0x00, 0x04, 0x84, 0x01, 0x18, 0x63, 0x61, b'x', 0xA1, 0x01, 0x02,
        ];
        // A pause with a text after its id, in an array of no set length.
        let later = [
            0x84, 0x01, 0x00, 0x04, 0x9F, 0x01, 0x05, 0x03, 0x61, b'x', 0xFF,
        ];
        for (bytes, kind) in [
            (&unknown[..], RequestKind::Unknown),
            (&later[..], RequestKind::Pause { id: 3 }),
        ] {
            assert_eq!(
                read_request(bytes).unwrap(),
                Read::Message(FromDevice::Request(Request { seq: 1, kind }))
            );
        }
    }

    #[test]
    fn a_request_missing_a_field_is_refused() {
        let head = [0x84, 0x01, 0x00, 0x04];
        let with_id = |len: u8, kind: u8| [&[len, 0x01, kind, 0x50][..], &[0xAB; 16]].concat();
        let cases: [(&str, Vec<u8>); 7] = [
            ("empty", vec![0x80]),
            ("no kind", vec![0x81, 0x01]),
            ("cookbook without etag", vec![0x82, 0x01, 0x01]),
            ("pause without id", vec![0x82, 0x01, 0x05]),
            ("recipe without etag", with_id(0x83, 0x02)),
            ("photo without etag", with_id(0x83, 0x03)),
            ("timer without seconds", vec![0x84, 0x01, 0x04, 0x01, 0x02]),
        ];
        for (what, body) in cases {
            assert!(
                read_request(&[&head[..], &body].concat()).is_err(),
                "{what}"
            );
        }
    }

    #[test]
    fn each_result_round_trips_with_its_bytes_pinned() {
        let results = [
            (RequestResult::Done, 0),
            (RequestResult::NotAllowed, 1),
            (RequestResult::Unknown, 2),
            (RequestResult::Changed, 3),
            (RequestResult::Home, 4),
            (RequestResult::TimedOut, 5),
            (RequestResult::Unconfirmed, 6),
        ];
        for (result, number) in results {
            let sent = ToDevice::Response(Response { seq: 0x34, result });
            let bytes = encode(&sent);
            assert_eq!(bytes, [0x84, 0x01, 0x00, 0x05, 0x82, 0x18, 0x34, number]);
            assert_eq!(decode::<ToDevice>(&bytes).unwrap(), Read::Message(sent));
        }
    }

    #[test]
    fn a_result_this_build_does_not_know_reads_as_other() {
        // Result 0x40, with a text after it.
        let bytes = [0x84, 0x01, 0x00, 0x05, 0x83, 0x01, 0x18, 0x40, 0x61, b'x'];
        let other = Response {
            seq: 1,
            result: RequestResult::Other,
        };
        assert_eq!(
            decode::<ToDevice>(&bytes).unwrap(),
            Read::Message(ToDevice::Response(other))
        );
        let sent = encode(&ToDevice::Response(other));
        assert_eq!(
            decode::<ToDevice>(&sent).unwrap(),
            Read::Message(ToDevice::Response(other))
        );
    }
}
