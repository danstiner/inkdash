//! The buttons of the actions widget.

use minicbor::decode::{self, Decoder};
use minicbor::encode::{self, Encoder, Write};
use minicbor::{Decode, Encode};

use crate::list::{Fields, List};

/// The most buttons in an actions widget: what a bottom slot holds side by side.
pub const ACTIONS_MAX: usize = 3;

/// The buttons of an actions widget, left to right.
pub type Actions<'a> = List<'a, Action, ACTIONS_MAX>;

/// One button: `[kind]`, then the fields a later kind has. A kind this build does not know
/// reads as `Unknown`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Opens the cookbook.
    Cook,
    Unknown,
}

const KIND_COOK: u64 = 0;
/// What `Unknown` is written as. No reader knows it, so it reads back as `Unknown`.
const KIND_UNKNOWN: u64 = u16::MAX as u64;

impl<C> Encode<C> for Action {
    fn encode<W: Write>(
        &self,
        e: &mut Encoder<W>,
        _: &mut C,
    ) -> Result<(), encode::Error<W::Error>> {
        e.array(1)?.u64(match self {
            Action::Cook => KIND_COOK,
            Action::Unknown => KIND_UNKNOWN,
        })?;
        Ok(())
    }
}

impl<'b, C> Decode<'b, C> for Action {
    fn decode(d: &mut Decoder<'b>, _: &mut C) -> Result<Self, decode::Error> {
        let mut f = Fields::open(d, "action has no kind")?;
        let action = match f.read::<u64>(d)? {
            KIND_COOK => Action::Cook,
            _ => Action::Unknown,
        };
        f.close(d)?;
        Ok(action)
    }
}
