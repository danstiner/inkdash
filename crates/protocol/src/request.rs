//! What the device asks the add-on to do, and the answer.
//!
//! A kind this build does not know still decodes, so the add-on can answer that it is
//! [`Unknown`](RequestResult::Unknown), and a result this build does not know reads as a
//! failure. Arrays may have no set length, and items after the last known are skipped,
//! which a later minor may add.

use minicbor::decode::{self, Decoder};
use minicbor::encode::{self, Encoder, Write};
use minicbor::{Decode, Encode};

use crate::cooking::{ETag, RecipeId};
use crate::list::Fields;

// Kind 0 is kept for the todo list's tick.
const K_COOKBOOK: u64 = 1;
const K_RECIPE: u64 = 2;
const K_PHOTO: u64 = 3;
const K_START_TIMER: u64 = 4;
const K_PAUSE: u64 = 5;
const K_RESUME: u64 = 6;
const K_DISMISS: u64 = 7;
/// What `Unknown` is written as. No reader knows it, so it reads back as `Unknown`.
const K_UNKNOWN: u64 = u16::MAX as u64;

/// One request from the device.
///
/// Encoded as `[seq, kind, ...the kind's fields]`. Over the envelope it is at most 30 bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Request {
    pub seq: u8,
    pub kind: RequestKind,
}

/// What is asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestKind {
    /// The cookbook, unless `cached_etag`, that of the copy in the device's cache, is still
    /// its own.
    Cookbook {
        cached_etag: Option<ETag>,
    },
    /// A recipe, likewise.
    Recipe {
        id: RecipeId,
        cached_etag: Option<ETag>,
    },
    /// A recipe's photo, likewise.
    Photo {
        id: RecipeId,
        cached_etag: Option<ETag>,
    },
    /// A kitchen timer from a recipe step's chip, which `key` names. The add-on checks `step`
    /// and `seconds`: it can answer, and a message refused here gets no answer.
    StartTimer {
        key: u32,
        step: u8,
        seconds: u32,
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
    /// A kind this build does not know, kept so the add-on can say so.
    Unknown,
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
            RequestKind::Photo { .. } => (K_PHOTO, 2),
            RequestKind::StartTimer { .. } => (K_START_TIMER, 3),
            RequestKind::Pause { .. } => (K_PAUSE, 1),
            RequestKind::Resume { .. } => (K_RESUME, 1),
            RequestKind::Dismiss { .. } => (K_DISMISS, 1),
            RequestKind::Unknown => (K_UNKNOWN, 0),
        };
        e.array(2 + fields)?.u8(self.seq)?.u64(kind)?;
        match self.kind {
            RequestKind::Unknown => {}
            RequestKind::Cookbook { cached_etag } => {
                e.encode(cached_etag)?;
            }
            RequestKind::Recipe { id, cached_etag } | RequestKind::Photo { id, cached_etag } => {
                e.encode(id)?.encode(cached_etag)?;
            }
            RequestKind::StartTimer { key, step, seconds } => {
                e.u32(key)?.u8(step)?.u32(seconds)?;
            }
            RequestKind::Pause { id }
            | RequestKind::Resume { id }
            | RequestKind::Dismiss { id } => {
                e.u16(id)?;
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
            K_COOKBOOK => RequestKind::Cookbook {
                cached_etag: f.read(d)?,
            },
            K_RECIPE => RequestKind::Recipe {
                id: f.read(d)?,
                cached_etag: f.read(d)?,
            },
            K_PHOTO => RequestKind::Photo {
                id: f.read(d)?,
                cached_etag: f.read(d)?,
            },
            K_START_TIMER => RequestKind::StartTimer {
                key: f.read(d)?,
                step: f.read(d)?,
                seconds: f.read(d)?,
            },
            K_PAUSE => RequestKind::Pause { id: f.read(d)? },
            K_RESUME => RequestKind::Resume { id: f.read(d)? },
            K_DISMISS => RequestKind::Dismiss { id: f.read(d)? },
            _ => RequestKind::Unknown,
        };
        f.close(d)?;
        Ok(Request { seq, kind })
    }
}

/// The answer to a [`Request`]: `[seq, result]`. With a known result it is at most eight bytes
/// with the envelope.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Response {
    /// The [`Request::seq`] this answers.
    pub seq: u8,
    pub result: RequestResult,
}

/// How a request ended, as the number sent. Only `Done` is success, and it means the change is
/// already visible: the add-on has sent the bulk message or a state made after it.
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
                cached_etag: Some(u32::MAX),
            },
            RequestKind::Recipe {
                id: ID,
                cached_etag: Some(u32::MAX),
            },
            RequestKind::Photo {
                id: ID,
                cached_etag: Some(u32::MAX),
            },
            RequestKind::StartTimer {
                key: u32::MAX,
                step: u8::MAX,
                seconds: u32::MAX,
            },
            RequestKind::Pause { id: u16::MAX },
            RequestKind::Resume { id: u16::MAX },
            RequestKind::Dismiss { id: u16::MAX },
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
        let cases: [(RequestKind, &[u8]); 7] = [
            (
                RequestKind::Cookbook {
                    cached_etag: Some(7),
                },
                &[0x83, 0x18, 0x34, 0x01, 0x07],
            ),
            (
                RequestKind::Recipe {
                    id: ID,
                    cached_etag: None,
                },
                &recipe,
            ),
            (
                RequestKind::Photo {
                    id: RecipeId([7; 16]),
                    cached_etag: Some(9),
                },
                &[
                    0x84, 0x18, 0x34, 0x03, 0x50, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7,
                    0x09,
                ],
            ),
            (
                RequestKind::StartTimer {
                    key: 0xAABB_CCDD,
                    step: 2,
                    seconds: 600,
                },
                &[
                    0x85, 0x18, 0x34, 0x04, 0x1A, 0xAA, 0xBB, 0xCC, 0xDD, 0x02, 0x19, 0x02, 0x58,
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
        ];
        for (kind, body) in cases {
            assert_eq!(encoded(kind), [&head[..], body].concat(), "{kind:?}");
        }
    }

    #[test]
    fn an_unknown_kind_and_a_later_field_are_skipped() {
        // Kind 9 with a text and a map after it.
        let unknown = [
            0x84, 0x01, 0x00, 0x04, 0x84, 0x01, 0x09, 0x61, b'x', 0xA1, 0x01, 0x02,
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
