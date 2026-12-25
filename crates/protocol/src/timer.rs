//! The kitchen timers the add-on holds, as the state carries them.
//!
//! A timer's values are not checked when it is read: a refused timer would refuse the whole
//! state, the clock and the calendar with it, so the device guards each value where it uses it.

use minicbor::decode::{self, Decoder};
use minicbor::encode::{self, Encoder, Write};
use minicbor::{Decode, Encode};

use crate::list::{Fields, List};
use crate::time::UtcSeconds;

/// The most timers at once: the four rows of the cook page.
pub const TIMERS_MAX: usize = 4;

/// The timers of a state.
pub type Timers<'a> = List<'a, Timer, TIMERS_MAX>;

/// One timer: `[id, place, key, step, ends, left_s]`. A running timer writes `ends` and no
/// `left_s`; a paused one writes `null` for `ends` and then `left_s`. Index 5 is `left_s`'s
/// either way, so a later minor adds at index 6.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timer {
    /// Names the timer for pause, resume and dismiss.
    pub id: u16,
    /// Its row. The add-on gives the lowest free one and keeps it until the timer is
    /// dismissed, so no row moves.
    pub place: u8,
    /// The chip that started it: the `key` of its [`StartTimer`](crate::RequestKind::StartTimer).
    pub key: u32,
    /// The recipe step that offered it.
    pub step: u8,
    pub state: TimerState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimerState {
    Running {
        ends: UtcSeconds,
    },
    /// Stopped with this many seconds left.
    Paused {
        left_s: u32,
    },
}

impl<C> Encode<C> for Timer {
    fn encode<W: Write>(
        &self,
        e: &mut Encoder<W>,
        _: &mut C,
    ) -> Result<(), encode::Error<W::Error>> {
        let len = match self.state {
            TimerState::Running { .. } => 5,
            TimerState::Paused { .. } => 6,
        };
        e.array(len)?
            .u16(self.id)?
            .u8(self.place)?
            .u32(self.key)?
            .u8(self.step)?;
        match self.state {
            TimerState::Running { ends } => e.encode(ends)?,
            TimerState::Paused { left_s } => e.null()?.u32(left_s)?,
        };
        Ok(())
    }
}

impl<'b, C> Decode<'b, C> for Timer {
    fn decode(d: &mut Decoder<'b>, _: &mut C) -> Result<Self, decode::Error> {
        let mut f = Fields::open(d, "timer is short")?;
        let id = f.read(d)?;
        let place = f.read(d)?;
        let key = f.read(d)?;
        let step = f.read(d)?;
        let state = match f.read::<Option<UtcSeconds>>(d)? {
            Some(ends) => TimerState::Running { ends },
            None => TimerState::Paused { left_s: f.read(d)? },
        };
        f.close(d)?;
        Ok(Timer {
            id,
            place,
            key,
            step,
            state,
        })
    }
}
