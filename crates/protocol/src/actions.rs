//! What the device asks the add-on to do, and the answer.
//!
//! An [`Act`] is one small message with a number, which [`Acted`] repeats. Each action
//! names its target in its own fields: a recipe, a timer. A kind this build does not know
//! still decodes, so the add-on can answer that it is [`Unknown`](ActResult::Unknown) (its
//! handlers come in a later change), and a
//! result this build does not know reads as a failure. Arrays may have no set length, and
//! items after the last known are skipped, which a later minor may add.

use minicbor::decode::{self, Decoder};
use minicbor::encode::{self, Encoder, Write};
use minicbor::{Decode, Encode};

use crate::cooking::{DURATION_MAX_S, DURATION_MIN_S, RecipeId};
use crate::state::{has_item, skip_rest};

// Kind 0 is kept for the todo list's tick.
const K_COOKBOOK: u64 = 1;
const K_RECIPE: u64 = 2;
const K_PHOTO: u64 = 3;
const K_START_TIMER: u64 = 4;
const K_PAUSE: u64 = 5;
const K_RESUME: u64 = 6;
const K_DISMISS: u64 = 7;

const K_LAST_RESULT: u64 = 6;

/// One request from the device. The device numbers its requests; the add-on's [`Acted`]
/// carries the number back.
///
/// Encoded as `[seq, kind, ...the action's fields]`. Over the envelope it is at most 31 bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Act {
    pub seq: u16,
    pub action: Action,
}

/// What is asked. Each kind's fields follow the kind on the wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// The cookbook, unless the device already holds this `rev`.
    Cookbook {
        held: Option<u32>,
    },
    /// A recipe, unless the device already holds this `rev`.
    Recipe {
        id: RecipeId,
        held: Option<u32>,
    },
    /// A recipe's photo, unless the device already holds this `rev`; 0 says it holds none, and
    /// no photo's rev is 0. The answer `Changed` means the recipe has no picture, so the zone
    /// stays empty; it is not a failure.
    Photo {
        id: RecipeId,
        rev: u32,
    },
    /// A kitchen timer from a recipe step's chip. `key` names the chip; `seconds` is from
    /// [`DURATION_MIN_S`] to [`DURATION_MAX_S`].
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
    Unknown {
        kind: u64,
    },
}

impl Action {
    fn check(&self) -> Result<(), &'static str> {
        match self {
            Action::StartTimer { seconds, .. }
                if !(DURATION_MIN_S..=DURATION_MAX_S).contains(seconds) =>
            {
                Err("timer outside a minute to a day")
            }
            Action::Unknown { kind } if (K_COOKBOOK..=K_DISMISS).contains(kind) => {
                Err("a known kind sent as unknown")
            }
            _ => Ok(()),
        }
    }
}

impl<C> Encode<C> for Act {
    fn encode<W: Write>(
        &self,
        e: &mut Encoder<W>,
        _: &mut C,
    ) -> Result<(), encode::Error<W::Error>> {
        self.action.check().map_err(encode::Error::message)?;
        let held = |e: &mut Encoder<W>, held: &Option<u32>| match held {
            Some(rev) => e.u32(*rev).map(drop),
            None => e.null().map(drop),
        };
        match &self.action {
            Action::Cookbook { held: h } => {
                e.array(3)?.u16(self.seq)?.u64(K_COOKBOOK)?;
                held(e, h)?;
            }
            Action::Recipe { id, held: h } => {
                e.array(4)?.u16(self.seq)?.u64(K_RECIPE)?.encode(id)?;
                held(e, h)?;
            }
            Action::Photo { id, rev } => {
                e.array(4)?
                    .u16(self.seq)?
                    .u64(K_PHOTO)?
                    .encode(id)?
                    .u32(*rev)?;
            }
            Action::StartTimer { key, step, seconds } => {
                e.array(5)?
                    .u16(self.seq)?
                    .u64(K_START_TIMER)?
                    .u32(*key)?
                    .u8(*step)?
                    .u32(*seconds)?;
            }
            Action::Pause { id } => {
                e.array(3)?.u16(self.seq)?.u64(K_PAUSE)?.u16(*id)?;
            }
            Action::Resume { id } => {
                e.array(3)?.u16(self.seq)?.u64(K_RESUME)?.u16(*id)?;
            }
            Action::Dismiss { id } => {
                e.array(3)?.u16(self.seq)?.u64(K_DISMISS)?.u16(*id)?;
            }
            Action::Unknown { kind } => {
                e.array(2)?.u16(self.seq)?.u64(*kind)?;
            }
        }
        Ok(())
    }
}

impl<'b, C> Decode<'b, C> for Act {
    fn decode(d: &mut Decoder<'b>, _: &mut C) -> Result<Self, decode::Error> {
        let mut f = Fields::open(d)?;
        f.next(d)?;
        let seq = d.u16()?;
        f.next(d)?;
        let kind = d.u64()?;
        let action = match kind {
            K_COOKBOOK => Action::Cookbook { held: f.held(d)? },
            K_RECIPE => {
                f.next(d)?;
                let id = d.decode()?;
                Action::Recipe {
                    id,
                    held: f.held(d)?,
                }
            }
            K_PHOTO => {
                f.next(d)?;
                let id = d.decode()?;
                f.next(d)?;
                Action::Photo { id, rev: d.u32()? }
            }
            K_START_TIMER => {
                f.next(d)?;
                let key = d.u32()?;
                f.next(d)?;
                let step = d.u8()?;
                f.next(d)?;
                Action::StartTimer {
                    key,
                    step,
                    seconds: d.u32()?,
                }
            }
            K_PAUSE | K_RESUME | K_DISMISS => {
                f.next(d)?;
                let id = d.u16()?;
                match kind {
                    K_PAUSE => Action::Pause { id },
                    K_RESUME => Action::Resume { id },
                    _ => Action::Dismiss { id },
                }
            }
            _ => Action::Unknown { kind },
        };
        action
            .check()
            .map_err(|why| decode::Error::message(why).at(f.start))?;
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

/// How an action ended. Only `Done` is success, and it means the change is already visible:
/// the add-on has sent the bulk message or a state made after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActResult {
    Done,
    /// The add-on will not do it, such as a change to the home over a link without TLS.
    NotAllowed,
    /// The add-on does not know the kind.
    Unknown,
    /// What the action meant is no longer so: a pause after the timer's end.
    Changed,
    /// The home refused or failed.
    Home,
    TimedOut,
    /// The home took the request but did not show the change.
    Unconfirmed,
    /// A result a later minor added, a failure. Only a number past the known ones is sent:
    /// `Other(0)` would read as `Done`.
    Other(u64),
}

impl ActResult {
    pub fn is_done(self) -> bool {
        self == ActResult::Done
    }

    fn number(self) -> u64 {
        match self {
            ActResult::Done => 0,
            ActResult::NotAllowed => 1,
            ActResult::Unknown => 2,
            ActResult::Changed => 3,
            ActResult::Home => 4,
            ActResult::TimedOut => 5,
            ActResult::Unconfirmed => 6,
            ActResult::Other(n) => n,
        }
    }

    fn from_number(n: u64) -> ActResult {
        match n {
            0 => ActResult::Done,
            1 => ActResult::NotAllowed,
            2 => ActResult::Unknown,
            3 => ActResult::Changed,
            4 => ActResult::Home,
            5 => ActResult::TimedOut,
            6 => ActResult::Unconfirmed,
            n => ActResult::Other(n),
        }
    }
}

impl<C> Encode<C> for Acted {
    fn encode<W: Write>(
        &self,
        e: &mut Encoder<W>,
        _: &mut C,
    ) -> Result<(), encode::Error<W::Error>> {
        if matches!(self.result, ActResult::Other(n) if n <= K_LAST_RESULT) {
            return Err(encode::Error::message("a known result sent as unknown"));
        }
        e.array(2)?.u16(self.seq)?.u64(self.result.number())?;
        Ok(())
    }
}

impl<'b, C> Decode<'b, C> for Acted {
    fn decode(d: &mut Decoder<'b>, _: &mut C) -> Result<Self, decode::Error> {
        let mut f = Fields::open(d)?;
        f.next(d)?;
        let seq = d.u16()?;
        f.next(d)?;
        let result = ActResult::from_number(d.u64()?);
        f.close(d)?;
        Ok(Acted { seq, result })
    }
}

/// Where a decoder is in an array whose items it must find.
struct Fields {
    start: usize,
    len: Option<u64>,
    read: u64,
}

impl Fields {
    fn open(d: &mut Decoder<'_>) -> Result<Self, decode::Error> {
        let start = d.position();
        let len = d.array()?;
        Ok(Fields {
            start,
            len,
            read: 0,
        })
    }

    /// Before reading the next item: an error when the array has none.
    fn next(&mut self, d: &mut Decoder<'_>) -> Result<(), decode::Error> {
        if !has_item(d, self.len, self.read)? {
            return Err(decode::Error::message("action is missing a field").at(self.start));
        }
        self.read += 1;
        Ok(())
    }

    /// A revision held, or null for none.
    fn held(&mut self, d: &mut Decoder<'_>) -> Result<Option<u32>, decode::Error> {
        self.next(d)?;
        if d.datatype()? == minicbor::data::Type::Null {
            d.skip()?;
            Ok(None)
        } else {
            d.u32().map(Some)
        }
    }

    /// After the last known item: skips those a later minor added.
    fn close(self, d: &mut Decoder<'_>) -> Result<(), decode::Error> {
        skip_rest(d, self.len, self.read)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FRAME_TARGET, FromDevice, Message, Read, ToDevice, decode, encode, encode_into};

    const ID: RecipeId = RecipeId([0xAB; 16]);

    fn every_action() -> [Action; 9] {
        [
            Action::Cookbook { held: None },
            Action::Cookbook {
                held: Some(u32::MAX),
            },
            Action::Recipe {
                id: ID,
                held: Some(u32::MAX),
            },
            Action::Photo {
                id: ID,
                rev: u32::MAX,
            },
            Action::StartTimer {
                key: u32::MAX,
                step: u8::MAX,
                seconds: DURATION_MAX_S,
            },
            Action::Pause { id: u16::MAX },
            Action::Resume { id: u16::MAX },
            Action::Dismiss { id: u16::MAX },
            Action::Unknown { kind: 8 },
        ]
    }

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
    fn every_action_fits_under_31_bytes_with_its_envelope_and_round_trips() {
        let mut largest = 0;
        for action in every_action() {
            let sent = Act {
                seq: u16::MAX,
                action,
            };
            let bytes = encode(&FromDevice::Act(sent));
            largest = largest.max(bytes.len());
            assert!(
                bytes.len() <= 31 && bytes.len() <= FRAME_TARGET,
                "{action:?}"
            );
            assert_eq!(
                read_act(&bytes).unwrap(),
                Read::Message(FromDevice::Act(sent))
            );
        }
        // A recipe and a photo are the largest.
        assert_eq!(largest, 31);
    }

    #[test]
    fn actions_encode_to_these_bytes() {
        // [1, 0, 4, [seq, kind, ...]]
        let head = [0x84, 0x01, 0x00, 0x04];
        let cases: [(Action, &[u8]); 7] = [
            (
                Action::Cookbook { held: None },
                &[0x83, 0x19, 0x12, 0x34, 0x01, 0xF6],
            ),
            (
                Action::Cookbook {
                    held: Some(0x0102_0304),
                },
                &[0x83, 0x19, 0x12, 0x34, 0x01, 0x1A, 1, 2, 3, 4],
            ),
            (
                Action::Photo {
                    id: RecipeId([7; 16]),
                    rev: 9,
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
    fn a_recipe_request_encodes_to_these_bytes() {
        let mut want = vec![0x84, 0x01, 0x00, 0x04, 0x84, 0x19, 0x12, 0x34, 0x02, 0x50];
        want.extend([0xAB; 16]);
        want.push(0xF6);
        assert_eq!(act(Action::Recipe { id: ID, held: None }), want);
    }

    #[test]
    fn an_unknown_kind_decodes_with_its_fields_skipped() {
        // Kind 9 with a text and a map after it, then the todo list's kind 0.
        let bytes = [
            0x84, 0x01, 0x00, 0x04, 0x84, 0x01, 0x09, 0x61, b'x', 0xA1, 0x01, 0x02,
        ];
        assert_eq!(
            read_act(&bytes).unwrap(),
            Read::Message(FromDevice::Act(Act {
                seq: 1,
                action: Action::Unknown { kind: 9 }
            }))
        );
        let zero = [0x84, 0x01, 0x00, 0x04, 0x82, 0x01, 0x00];
        assert_eq!(
            read_act(&zero).unwrap(),
            Read::Message(FromDevice::Act(Act {
                seq: 1,
                action: Action::Unknown { kind: 0 }
            }))
        );
        assert_eq!(
            act(Action::Unknown { kind: 9 }),
            [0x84, 1, 0, 4, 0x82, 0x19, 0x12, 0x34, 0x09]
        );
    }

    #[test]
    fn a_later_minor_may_add_fields_to_a_known_kind_in_either_array_form() {
        let sized = [0x84, 0x01, 0x00, 0x04, 0x84, 0x01, 0x05, 0x03, 0x61, b'x'];
        let open = [
            0x84, 0x01, 0x00, 0x04, 0x9F, 0x01, 0x05, 0x03, 0x61, b'x', 0xFF,
        ];
        for bytes in [&sized[..], &open[..]] {
            assert_eq!(
                read_act(bytes).unwrap(),
                Read::Message(FromDevice::Act(Act {
                    seq: 1,
                    action: Action::Pause { id: 3 }
                }))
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
            ("pause without id", vec![0x82, 0x01, 0x05]),
            ("recipe without held", with_id(0x83, 0x02)),
            ("photo without rev", with_id(0x83, 0x03)),
            ("timer without seconds", vec![0x84, 0x01, 0x04, 0x01, 0x02]),
            (
                "recipe with a one byte id",
                vec![0x84, 0x01, 0x02, 0x41, 0x00, 0xF6],
            ),
        ];
        for (what, body) in cases {
            assert!(read_act(&[&head[..], &body].concat()).is_err(), "{what}");
        }
    }

    #[test]
    fn a_timer_outside_a_minute_to_a_day_is_refused_both_ways() {
        for seconds in [0, DURATION_MIN_S - 1, DURATION_MAX_S + 1] {
            let action = Action::StartTimer {
                key: 1,
                step: 0,
                seconds,
            };
            let message = FromDevice::Act(Act { seq: 1, action });
            assert_eq!(
                encode_into(&message, &mut [0; 64]),
                Err(crate::EncodeError::Invalid)
            );
            // The same bytes with the number let through.
            let mut bytes = act(Action::StartTimer {
                key: 1,
                step: 0,
                seconds: 600,
            });
            let at = bytes.len() - 3;
            bytes.truncate(at);
            bytes.push(0x1A);
            bytes.extend(seconds.to_be_bytes());
            bytes[4] = 0x85;
            assert!(read_act(&bytes).is_err(), "{seconds}");
        }
        for seconds in [DURATION_MIN_S, DURATION_MAX_S] {
            let action = Action::StartTimer {
                key: 1,
                step: 0,
                seconds,
            };
            assert!(encode_into(&FromDevice::Act(Act { seq: 1, action }), &mut [0; 64]).is_ok());
        }
    }

    #[test]
    fn acted_is_nine_bytes_and_each_result_round_trips_with_its_bytes_pinned() {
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
            assert_eq!(bytes.len(), 9);
            assert_eq!(decode::<ToDevice>(&bytes).unwrap(), Read::Message(sent));
        }
    }

    #[test]
    fn an_unknown_result_decodes_as_a_failure_and_only_done_is_success() {
        let bytes = [0x84, 0x01, 0x00, 0x05, 0x83, 0x01, 0x18, 0x40, 0x61, b'x'];
        let Read::Message(ToDevice::Acted(acted)) = decode::<ToDevice>(&bytes).unwrap() else {
            panic!("not an Acted");
        };
        assert_eq!(
            acted,
            Acted {
                seq: 1,
                result: ActResult::Other(0x40)
            }
        );
        assert!(!acted.result.is_done());
        assert!(ActResult::Done.is_done());
        assert!(
            [
                ActResult::NotAllowed,
                ActResult::Unknown,
                ActResult::Changed,
                ActResult::Home
            ]
            .iter()
            .chain(&[ActResult::TimedOut, ActResult::Unconfirmed])
            .all(|r| !r.is_done())
        );
        // It goes back out as it came.
        assert_eq!(
            encode(&ToDevice::Acted(acted)),
            [0x84, 0x01, 0x00, 0x05, 0x82, 0x01, 0x18, 0x40]
        );
    }

    #[test]
    fn a_known_kind_or_result_is_not_sent_as_unknown() {
        for kind in K_COOKBOOK..=K_DISMISS {
            let message = FromDevice::Act(Act {
                seq: 1,
                action: Action::Unknown { kind },
            });
            assert_eq!(
                encode_into(&message, &mut [0; 64]),
                Err(crate::EncodeError::Invalid)
            );
        }
        for n in 0..=K_LAST_RESULT {
            let message = ToDevice::Acted(Acted {
                seq: 1,
                result: ActResult::Other(n),
            });
            assert_eq!(
                encode_into(&message, &mut [0; 64]),
                Err(crate::EncodeError::Invalid)
            );
        }
        let first_unknown = ToDevice::Acted(Acted {
            seq: 1,
            result: ActResult::Other(K_LAST_RESULT + 1),
        });
        assert!(encode_into(&first_unknown, &mut [0; 64]).is_ok());
    }

    #[test]
    fn the_largest_acted_with_a_known_result_is_nine_bytes() {
        let largest = [ActResult::Unconfirmed, ActResult::Done]
            .map(|result| {
                encode(&ToDevice::Acted(Acted {
                    seq: u16::MAX,
                    result,
                }))
                .len()
            })
            .into_iter()
            .max();
        assert_eq!(largest, Some(9));
    }

    /// A reader as old firmware and an old add-on have it: no types past these.
    struct Today;

    impl<'b> Message<'b> for Today {
        fn type_id(&self) -> u64 {
            unreachable!("only read")
        }
        fn encode_body<W: Write>(&self, _: &mut Encoder<W>) -> Result<(), encode::Error<W::Error>> {
            unreachable!("only read")
        }
        fn decode_body(type_id: u64, d: &mut Decoder<'b>) -> Result<Option<Self>, decode::Error> {
            const LAST_KNOWN: u64 = 4;
            Ok((type_id <= LAST_KNOWN).then(|| {
                d.skip().unwrap();
                Today
            }))
        }
    }

    #[test]
    fn todays_reader_sees_acted_as_unknown() {
        let acted = encode(&ToDevice::Acted(Acted {
            seq: 1,
            result: ActResult::Done,
        }));
        assert!(matches!(decode::<Today>(&acted), Ok(Read::Unknown)));
        // The types it knew still read.
        let logged = encode(&ToDevice::Logged(crate::Logged { store: 0, next: 1 }));
        assert!(matches!(decode::<Today>(&logged), Ok(Read::Message(_))));
    }

    #[test]
    fn todays_add_on_sees_act_as_unknown() {
        struct OldFromDevice;
        impl<'b> Message<'b> for OldFromDevice {
            fn type_id(&self) -> u64 {
                unreachable!("only read")
            }
            fn encode_body<W: Write>(
                &self,
                _: &mut Encoder<W>,
            ) -> Result<(), encode::Error<W::Error>> {
                unreachable!("only read")
            }
            fn decode_body(
                type_id: u64,
                d: &mut Decoder<'b>,
            ) -> Result<Option<Self>, decode::Error> {
                const LAST_KNOWN: u64 = 3;
                Ok((type_id <= LAST_KNOWN).then(|| {
                    d.skip().unwrap();
                    OldFromDevice
                }))
            }
        }
        let bytes = act(Action::Pause { id: 1 });
        assert!(matches!(decode::<OldFromDevice>(&bytes), Ok(Read::Unknown)));
    }
}
