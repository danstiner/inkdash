//! The timers of the house, as the state carries them: Home Assistant's and those a recipe
//! started.
//!
//! A timer's times are not checked when it is read: a refused timer would refuse the whole
//! state, the clock and the calendar with it, so the device guards each where it uses it.

use minicbor::decode::{self, Decoder};
use minicbor::encode::{self, Encoder, Write};
use minicbor::{Decode, Encode};

use crate::list::{Fields, List};
use crate::time::UtcSeconds;

/// The most timers in a state.
pub const TIMERS_MAX: usize = 8;

/// The most bytes in a timer's name.
pub const TIMER_NAME_MAX: usize = 32;

/// The timers of a state, in the order to show them.
pub type Timers<'a> = List<'a, Timer<'a>, TIMERS_MAX>;

/// One timer: `[id, name, key, ends, left_s]`. A running timer writes `ends` and no `left_s`;
/// a paused one writes `null` for `ends` and then `left_s`. Index 4 is `left_s`'s either way,
/// so a later minor adds at index 5.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timer<'a> {
    /// Names the timer for pause, resume and dismiss.
    pub id: u16,
    /// At most [`TIMER_NAME_MAX`] bytes.
    pub name: &'a str,
    /// The recipe chip that started it, if one did: the `key` of its
    /// [`StartTimer`](crate::RequestKind::StartTimer).
    pub key: Option<u32>,
    pub state: TimerState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimerState {
    /// Finished once `ends` has passed.
    Running { ends: UtcSeconds },
    /// Stopped with this many seconds left.
    Paused { left_s: u32 },
}

const NAME_LONG: &str = "timer name too long";

impl<C> Encode<C> for Timer<'_> {
    fn encode<W: Write>(
        &self,
        e: &mut Encoder<W>,
        _: &mut C,
    ) -> Result<(), encode::Error<W::Error>> {
        if self.name.len() > TIMER_NAME_MAX {
            return Err(encode::Error::message(NAME_LONG));
        }
        let len = match self.state {
            TimerState::Running { .. } => 4,
            TimerState::Paused { .. } => 5,
        };
        e.array(len)?
            .u16(self.id)?
            .str(self.name)?
            .encode(self.key)?;
        match self.state {
            TimerState::Running { ends } => e.encode(ends)?,
            TimerState::Paused { left_s } => e.null()?.u32(left_s)?,
        };
        Ok(())
    }
}

impl<'b, C> Decode<'b, C> for Timer<'b> {
    fn decode(d: &mut Decoder<'b>, _: &mut C) -> Result<Self, decode::Error> {
        let mut f = Fields::open(d, "timer is short")?;
        let start = f.start;
        let id = f.read(d)?;
        let name: &str = f.read(d)?;
        if name.len() > TIMER_NAME_MAX {
            return Err(decode::Error::message(NAME_LONG).at(start));
        }
        let key = f.read(d)?;
        let state = match f.read::<Option<UtcSeconds>>(d)? {
            Some(ends) => TimerState::Running { ends },
            None => TimerState::Paused { left_s: f.read(d)? },
        };
        f.close(d)?;
        Ok(Timer {
            id,
            name,
            key,
            state,
        })
    }
}
