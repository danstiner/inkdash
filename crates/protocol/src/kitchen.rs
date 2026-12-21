//! The kitchen timers: what the add-on's timers are doing, in the state.
//!
//! Timers ride in [`DashState`](crate::DashState), so the device holds one truth and an older
//! reader skips the field. A timer ends at a UTC instant; a paused one keeps its time left.
//! Reading checks every bound, so a received kitchen is always within them, and building one
//! that is not is refused when it is encoded. Arrays may have no set length, and a reader
//! skips items after the last it knows, which a later minor may add.

use minicbor::decode::{self, Decoder};
use minicbor::encode::{self, Encoder, Write};
use minicbor::{Decode, Encode};

use crate::cooking::{DURATION_MAX_S, List, RecipeId};
use crate::state::{has_item, skip_rest};
use crate::time::UtcSeconds;

/// The most timers at once: the four places of the cook page.
pub const TIMERS_MAX: usize = 4;

/// The kitchen's timers: `[timers]`. A state with none leaves the kitchen out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kitchen<'a> {
    pub timers: List<'a, Timer, TIMERS_MAX>,
}

/// One timer: `[id, place, key, step, ends, left_s]`. A running timer writes `ends` and no
/// `left_s`; a paused one writes `null` for `ends` and then `left_s`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timer {
    /// Names the timer for pause, resume and dismiss.
    pub id: u16,
    /// Its row, from 0 to 3. The add-on gives the lowest free one and keeps it until the timer
    /// is dismissed, so no row moves.
    pub place: u8,
    /// Which chip it came from: see [`timer_key`].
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
    /// Stopped with this many seconds left, from 1 to [`DURATION_MAX_S`].
    Paused {
        left_s: u32,
    },
}

impl Timer {
    /// A running timer whose end is not after `now` is finished. Both sides use this rule, so
    /// finished is no state of its own.
    pub fn finished(&self, now: UtcSeconds) -> bool {
        matches!(self.state, TimerState::Running { ends } if ends <= now)
    }

    fn check(&self) -> Result<(), &'static str> {
        if usize::from(self.place) >= TIMERS_MAX {
            return Err("timer place not from 0 to 3");
        }
        match self.state {
            TimerState::Paused { left_s } if !(1..=DURATION_MAX_S).contains(&left_s) => {
                Err("timer paused with no time left, or over a day")
            }
            _ => Ok(()),
        }
    }
}

/// The key of the chip that starts a timer: the 32-bit FNV-1a of the recipe's id, the step,
/// and the seconds (big-endian). The device finds the timers a recipe's chips started, and a
/// restart changes no key.
pub fn timer_key(recipe: RecipeId, step: u8, seconds: u32) -> u32 {
    let bytes = recipe
        .0
        .iter()
        .copied()
        .chain([step])
        .chain(seconds.to_be_bytes());
    bytes.fold(0x811c_9dc5, |hash, b| {
        (hash ^ u32::from(b)).wrapping_mul(0x0100_0193)
    })
}

impl<C> Encode<C> for Kitchen<'_> {
    fn encode<W: Write>(
        &self,
        e: &mut Encoder<W>,
        _: &mut C,
    ) -> Result<(), encode::Error<W::Error>> {
        e.array(1)?.encode(self.timers)?;
        Ok(())
    }
}

impl<'b, C> Decode<'b, C> for Kitchen<'b> {
    fn decode(d: &mut Decoder<'b>, _: &mut C) -> Result<Self, decode::Error> {
        let start = d.position();
        let len = d.array()?;
        if !has_item(d, len, 0)? {
            return Err(decode::Error::message("kitchen is short").at(start));
        }
        let timers = d.decode()?;
        skip_rest(d, len, 1)?;
        Ok(Kitchen { timers })
    }
}

impl<C> Encode<C> for Timer {
    fn encode<W: Write>(
        &self,
        e: &mut Encoder<W>,
        _: &mut C,
    ) -> Result<(), encode::Error<W::Error>> {
        self.check().map_err(encode::Error::message)?;
        match self.state {
            TimerState::Running { ends } => {
                e.array(5)?;
                e.u16(self.id)?
                    .u8(self.place)?
                    .u32(self.key)?
                    .u8(self.step)?;
                e.encode(ends)?;
            }
            TimerState::Paused { left_s } => {
                e.array(6)?;
                e.u16(self.id)?
                    .u8(self.place)?
                    .u32(self.key)?
                    .u8(self.step)?;
                e.null()?.u32(left_s)?;
            }
        }
        Ok(())
    }
}

impl<'b, C> Decode<'b, C> for Timer {
    fn decode(d: &mut Decoder<'b>, _: &mut C) -> Result<Self, decode::Error> {
        let start = d.position();
        let len = d.array()?;
        let short = || decode::Error::message("timer is short").at(start);
        let mut fields = 0;
        let mut next = |d: &mut Decoder<'b>| {
            let more = has_item(d, len, fields)?;
            fields += 1;
            Ok::<_, decode::Error>(more)
        };
        if !next(d)? {
            return Err(short());
        }
        let id = d.u16()?;
        if !next(d)? {
            return Err(short());
        }
        let place = d.u8()?;
        if !next(d)? {
            return Err(short());
        }
        let key = d.u32()?;
        if !next(d)? {
            return Err(short());
        }
        let step = d.u8()?;
        if !next(d)? {
            return Err(short());
        }
        let (state, read) = if d.datatype()? == minicbor::data::Type::Null {
            d.null()?;
            if !next(d)? {
                return Err(short());
            }
            (TimerState::Paused { left_s: d.u32()? }, 6)
        } else {
            (TimerState::Running { ends: d.decode()? }, 5)
        };
        skip_rest(d, len, read)?;
        let timer = Timer {
            id,
            place,
            key,
            step,
            state,
        };
        timer
            .check()
            .map_err(|m| decode::Error::message(m).at(start))?;
        Ok(timer)
    }
}
