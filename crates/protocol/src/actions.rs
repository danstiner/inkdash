//! What the device asks the add-on to do, and the answer.
//!
//! A kind this build does not know still decodes, so the add-on can answer that it is
//! [`Unknown`](ActResult::Unknown), and a result this build does not know reads as a
//! failure. Arrays may have no set length, and items after the last known are skipped,
//! which a later minor may add.

use minicbor::decode::{self, Decoder};
use minicbor::encode::{self, Encoder, Write};
use minicbor::{Decode, Encode};

use crate::cooking::RecipeId;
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
/// Encoded as `[seq, kind, ...the action's fields]`. Over the envelope it is at most 31 bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Act {
    pub seq: u16,
    pub action: Action,
}

/// What is asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// The cookbook, unless the device already holds this `hash`.
    Cookbook {
        held: Option<u32>,
    },
    /// A recipe, unless the device already holds this `hash`.
    Recipe {
        id: RecipeId,
        held: Option<u32>,
    },
    /// A recipe's photo, unless the device already holds this `hash`.
    Photo {
        id: RecipeId,
        held: Option<u32>,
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

impl<C> Encode<C> for Act {
    fn encode<W: Write>(
        &self,
        e: &mut Encoder<W>,
        _: &mut C,
    ) -> Result<(), encode::Error<W::Error>> {
        let (kind, fields) = match self.action {
            Action::Cookbook { .. } => (K_COOKBOOK, 1),
            Action::Recipe { .. } => (K_RECIPE, 2),
            Action::Photo { .. } => (K_PHOTO, 2),
            Action::StartTimer { .. } => (K_START_TIMER, 3),
            Action::Pause { .. } => (K_PAUSE, 1),
            Action::Resume { .. } => (K_RESUME, 1),
            Action::Dismiss { .. } => (K_DISMISS, 1),
            Action::Unknown => (K_UNKNOWN, 0),
        };
        e.array(2 + fields)?.u16(self.seq)?.u64(kind)?;
        match self.action {
            Action::Unknown => {}
            Action::Cookbook { held } => {
                e.encode(held)?;
            }
            Action::Recipe { id, held } | Action::Photo { id, held } => {
                e.encode(id)?.encode(held)?;
            }
            Action::StartTimer { key, step, seconds } => {
                e.u32(key)?.u8(step)?.u32(seconds)?;
            }
            Action::Pause { id } | Action::Resume { id } | Action::Dismiss { id } => {
                e.u16(id)?;
            }
        }
        Ok(())
    }
}

impl<'b, C> Decode<'b, C> for Act {
    fn decode(d: &mut Decoder<'b>, _: &mut C) -> Result<Self, decode::Error> {
        let mut f = Fields::open(d, SHORT)?;
        let seq = f.read(d)?;
        let action = match f.read::<u64>(d)? {
            K_COOKBOOK => Action::Cookbook { held: f.read(d)? },
            K_RECIPE => Action::Recipe {
                id: f.read(d)?,
                held: f.read(d)?,
            },
            K_PHOTO => Action::Photo {
                id: f.read(d)?,
                held: f.read(d)?,
            },
            K_START_TIMER => Action::StartTimer {
                key: f.read(d)?,
                step: f.read(d)?,
                seconds: f.read(d)?,
            },
            K_PAUSE => Action::Pause { id: f.read(d)? },
            K_RESUME => Action::Resume { id: f.read(d)? },
            K_DISMISS => Action::Dismiss { id: f.read(d)? },
            _ => Action::Unknown,
        };
        f.close(d)?;
        Ok(Act { seq, action })
    }
}

/// The answer to an [`Act`]: `[seq, result]`. With a known result it is at most nine bytes
/// with the envelope.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Acted {
    /// The [`Act::seq`] this answers.
    pub seq: u16,
    pub result: ActResult,
}

/// How an action ended, as the number sent. Only `Done` is success, and it means the change is
/// already visible: the add-on has sent the bulk message or a state made after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActResult {
    Done = 0,
    /// The add-on will not do it, such as a change to the home over a link without TLS.
    NotAllowed = 1,
    /// The add-on does not know the kind.
    Unknown = 2,
    /// What the action meant is no longer so: a pause after the timer's end.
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

impl ActResult {
    fn from_number(n: u64) -> ActResult {
        use ActResult::*;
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

impl<C> Encode<C> for Acted {
    fn encode<W: Write>(
        &self,
        e: &mut Encoder<W>,
        _: &mut C,
    ) -> Result<(), encode::Error<W::Error>> {
        e.array(2)?.u16(self.seq)?.u64(self.result as u64)?;
        Ok(())
    }
}

impl<'b, C> Decode<'b, C> for Acted {
    fn decode(d: &mut Decoder<'b>, _: &mut C) -> Result<Self, decode::Error> {
        let mut f = Fields::open(d, SHORT)?;
        let seq = f.read(d)?;
        let result = ActResult::from_number(f.read(d)?);
        f.close(d)?;
        Ok(Acted { seq, result })
    }
}

/// The text of the error for an array short of a field.
const SHORT: &str = "action is missing a field";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FRAME_TARGET, FromDevice, Read, ToDevice, decode, encode};

    const ID: RecipeId = RecipeId([0xAB; 16]);

    fn act(action: Action) -> Vec<u8> {
        encode(&FromDevice::Act(Act {
            seq: 0x1234,
            action,
        }))
    }

    fn read_act(bytes: &[u8]) -> Result<Read<FromDevice<'_>>, crate::Error> {
        decode(bytes)
    }

    #[test]
    fn every_action_fits_one_small_frame_and_round_trips() {
        let actions = [
            Action::Cookbook {
                held: Some(u32::MAX),
            },
            Action::Recipe {
                id: ID,
                held: Some(u32::MAX),
            },
            Action::Photo {
                id: ID,
                held: Some(u32::MAX),
            },
            Action::StartTimer {
                key: u32::MAX,
                step: u8::MAX,
                seconds: u32::MAX,
            },
            Action::Pause { id: u16::MAX },
            Action::Resume { id: u16::MAX },
            Action::Dismiss { id: u16::MAX },
            Action::Unknown,
        ];
        for action in actions {
            let sent = Act {
                seq: u16::MAX,
                action,
            };
            let bytes = encode(&FromDevice::Act(sent));
            assert!(bytes.len() <= FRAME_TARGET, "{action:?}");
            assert_eq!(
                read_act(&bytes).unwrap(),
                Read::Message(FromDevice::Act(sent))
            );
        }
    }

    #[test]
    fn actions_encode_to_these_bytes() {
        // [1, 0, 4, [seq, kind, ...]]
        let head = [0x84, 0x01, 0x00, 0x04];
        let recipe = [
            &[0x84, 0x19, 0x12, 0x34, 0x02, 0x50][..],
            &[0xAB; 16],
            &[0xF6],
        ]
        .concat();
        let cases: [(Action, &[u8]); 7] = [
            (
                Action::Cookbook { held: Some(7) },
                &[0x83, 0x19, 0x12, 0x34, 0x01, 0x07],
            ),
            (Action::Recipe { id: ID, held: None }, &recipe),
            (
                Action::Photo {
                    id: RecipeId([7; 16]),
                    held: Some(9),
                },
                &[
                    0x84, 0x19, 0x12, 0x34, 0x03, 0x50, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7,
                    7, 7, 0x09,
                ],
            ),
            (
                Action::StartTimer {
                    key: 0xAABB_CCDD,
                    step: 2,
                    seconds: 600,
                },
                &[
                    0x85, 0x19, 0x12, 0x34, 0x04, 0x1A, 0xAA, 0xBB, 0xCC, 0xDD, 0x02, 0x19, 0x02,
                    0x58,
                ],
            ),
            (
                Action::Pause { id: 3 },
                &[0x83, 0x19, 0x12, 0x34, 0x05, 0x03],
            ),
            (
                Action::Resume { id: 3 },
                &[0x83, 0x19, 0x12, 0x34, 0x06, 0x03],
            ),
            (
                Action::Dismiss { id: 3 },
                &[0x83, 0x19, 0x12, 0x34, 0x07, 0x03],
            ),
        ];
        for (action, body) in cases {
            assert_eq!(act(action), [&head[..], body].concat(), "{action:?}");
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
        for (bytes, action) in [
            (&unknown[..], Action::Unknown),
            (&later[..], Action::Pause { id: 3 }),
        ] {
            assert_eq!(
                read_act(bytes).unwrap(),
                Read::Message(FromDevice::Act(Act { seq: 1, action }))
            );
        }
    }

    #[test]
    fn an_action_missing_a_field_is_refused() {
        let head = [0x84, 0x01, 0x00, 0x04];
        let with_id = |len: u8, kind: u8| [&[len, 0x01, kind, 0x50][..], &[0xAB; 16]].concat();
        let cases: [(&str, Vec<u8>); 7] = [
            ("empty", vec![0x80]),
            ("no kind", vec![0x81, 0x01]),
            ("cookbook without held", vec![0x82, 0x01, 0x01]),
            ("pause without id", vec![0x82, 0x01, 0x05]),
            ("recipe without held", with_id(0x83, 0x02)),
            ("photo without held", with_id(0x83, 0x03)),
            ("timer without seconds", vec![0x84, 0x01, 0x04, 0x01, 0x02]),
        ];
        for (what, body) in cases {
            assert!(read_act(&[&head[..], &body].concat()).is_err(), "{what}");
        }
    }

    #[test]
    fn each_result_round_trips_with_its_bytes_pinned() {
        let results = [
            (ActResult::Done, 0),
            (ActResult::NotAllowed, 1),
            (ActResult::Unknown, 2),
            (ActResult::Changed, 3),
            (ActResult::Home, 4),
            (ActResult::TimedOut, 5),
            (ActResult::Unconfirmed, 6),
        ];
        for (result, number) in results {
            let sent = ToDevice::Acted(Acted {
                seq: 0x1234,
                result,
            });
            let bytes = encode(&sent);
            assert_eq!(
                bytes,
                [0x84, 0x01, 0x00, 0x05, 0x82, 0x19, 0x12, 0x34, number]
            );
            assert_eq!(decode::<ToDevice>(&bytes).unwrap(), Read::Message(sent));
        }
    }

    #[test]
    fn a_result_this_build_does_not_know_reads_as_other() {
        // Result 0x40, with a text after it.
        let bytes = [0x84, 0x01, 0x00, 0x05, 0x83, 0x01, 0x18, 0x40, 0x61, b'x'];
        let other = Acted {
            seq: 1,
            result: ActResult::Other,
        };
        assert_eq!(
            decode::<ToDevice>(&bytes).unwrap(),
            Read::Message(ToDevice::Acted(other))
        );
        let sent = encode(&ToDevice::Acted(other));
        assert_eq!(
            decode::<ToDevice>(&sent).unwrap(),
            Read::Message(ToDevice::Acted(other))
        );
    }
}
