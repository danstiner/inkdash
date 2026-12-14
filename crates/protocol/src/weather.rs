//! The forecast: up to five days, each with a condition and a high and a low.

use minicbor::data::Type;
use minicbor::decode::{self, Decoder};
use minicbor::encode::{self, Encoder, Write};
use minicbor::{Decode, Encode};

use crate::state::write_instant;

/// The forecast widget.
///
/// Degrees are in the house's unit, as Home Assistant reports them. The device draws `°`
/// with no unit letter, so it never needs to know the unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct Forecast<'a> {
    /// When Home Assistant gave the add-on this forecast, never when it was sent.
    #[n(0)]
    pub as_of: UtcSeconds,
    /// The house's local date of the first day. The device names each day from it, so it
    /// needs no time zone for the past.
    #[n(1)]
    pub date: Date,
    #[b(2)]
    pub days: Days<'a>,
    /// The temperature now, if Home Assistant has one; left off the wire when not. Shown
    /// only while it is recent.
    #[n(3)]
    pub current: Option<Reading>,
}

/// An instant in whole seconds since the Unix epoch, never a local time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Encode, Decode)]
#[cbor(transparent)]
pub struct UtcSeconds(#[n(0)] pub i64);

/// As `2026-12-12T08:42:57Z`, for logs.
impl std::fmt::Display for UtcSeconds {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write_instant(f, self.0, None)
    }
}

/// A local calendar date, as days since 1970-01-01.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Encode, Decode)]
#[cbor(transparent)]
pub struct Date(#[n(0)] pub i32);

impl Date {
    /// The weekday, 0 for Monday: an index into [`Locale::weekdays`](crate::Locale).
    pub fn weekday(self) -> usize {
        // Day 0 of the epoch was a Thursday, which is 3 from Monday.
        (i64::from(self.0) + 3).rem_euclid(7) as usize
    }
}

/// The most days a forecast carries: today, the three shown, and one spare for a missed
/// contact.
pub const DAYS_MAX: usize = 5;

/// Why days are not a forecast.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadDays {
    /// More than [`DAYS_MAX`].
    TooMany,
}

/// The days of a forecast, at most [`DAYS_MAX`], consecutive from the forecast's `date`.
///
/// Built from a slice to send, or left encoded in the received bytes, which `decode` has
/// checked, so a received forecast allocates nothing.
#[derive(Clone, Copy)]
pub struct Days<'a>(Repr<'a>);

#[derive(Clone, Copy)]
enum Repr<'a> {
    List(&'a [Day]),
    Wire(&'a [u8]),
}

impl<'a> Days<'a> {
    pub fn new(days: &'a [Day]) -> Result<Self, BadDays> {
        if days.len() > DAYS_MAX {
            return Err(BadDays::TooMany);
        }
        Ok(Days(Repr::List(days)))
    }

    pub fn iter(&self) -> impl Iterator<Item = Day> + '_ {
        match self.0 {
            Repr::List(days) => DaysIter::List(days.iter()),
            Repr::Wire(bytes) => {
                let mut d = Decoder::new(bytes);
                match d.array() {
                    Ok(left) => DaysIter::Wire { d, left },
                    Err(_) => DaysIter::List([].iter()),
                }
            }
        }
    }
}

/// Walks [`Days`]; the bytes were checked, so it stops at the first fault.
enum DaysIter<'a, 'l> {
    List(std::slice::Iter<'l, Day>),
    Wire {
        d: Decoder<'a>,
        /// Days to go; `None` when the array has no set length.
        left: Option<u64>,
    },
}

impl<'a> Iterator for DaysIter<'a, '_> {
    type Item = Day;

    fn next(&mut self) -> Option<Day> {
        match self {
            DaysIter::List(days) => days.next().copied(),
            DaysIter::Wire { d, left } => {
                match left {
                    Some(0) => return None,
                    Some(n) => *n -= 1,
                    None if d.datatype().ok()? == Type::Break => return None,
                    None => {}
                }
                let day = d.decode().ok();
                if day.is_none() {
                    *left = Some(0);
                }
                day
            }
        }
    }
}

impl PartialEq for Days<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.iter().eq(other.iter())
    }
}

impl Eq for Days<'_> {}

impl std::fmt::Debug for Days<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

/// On the wire: an array of days, with or without a set length. More than [`DAYS_MAX`] do not decode.
impl<'b, C> Decode<'b, C> for Days<'b> {
    fn decode(d: &mut Decoder<'b>, _: &mut C) -> Result<Self, decode::Error> {
        let start = d.position();
        d.skip()?;
        let bytes = &d.input()[start..d.position()];
        let mut items = Decoder::new(bytes);
        let mut n = 0;
        match items.array()? {
            Some(len) => {
                if len > DAYS_MAX as u64 {
                    return Err(decode::Error::message("too many days"));
                }
                for _ in 0..len {
                    items.decode::<Day>()?;
                }
            }
            None => {
                while items.datatype()? != Type::Break {
                    n += 1;
                    if n > DAYS_MAX {
                        return Err(decode::Error::message("too many days"));
                    }
                    items.decode::<Day>()?;
                }
            }
        }
        Ok(Days(Repr::Wire(bytes)))
    }
}

impl<C> Encode<C> for Days<'_> {
    fn encode<W: Write>(
        &self,
        e: &mut Encoder<W>,
        _: &mut C,
    ) -> Result<(), encode::Error<W::Error>> {
        e.array(self.iter().count() as u64)?;
        for day in self.iter() {
            e.encode(day)?;
        }
        Ok(())
    }
}

/// One local day's forecast, named by its place in the forecast: day *i* is the forecast's
/// `date` plus *i*. A missing condition, high or low is null on the wire, unless nothing
/// follows it, when it is left off and the array is shorter. The device never guesses one.
/// A day with all three missing is a gap, and the device draws no row for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct Day {
    #[n(0)]
    #[cbor(with = "condition")]
    pub condition: Option<Condition>,
    /// Whole degrees.
    #[n(1)]
    pub high: Option<i16>,
    /// Whole degrees.
    #[n(2)]
    pub low: Option<i16>,
}

/// What the sky does: Home Assistant's fifteen weather conditions, written as numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Condition {
    ClearNight = 0,
    Cloudy = 1,
    Exceptional = 2,
    Fog = 3,
    Hail = 4,
    Lightning = 5,
    LightningRainy = 6,
    PartlyCloudy = 7,
    Pouring = 8,
    Rainy = 9,
    Snowy = 10,
    SnowyRainy = 11,
    Sunny = 12,
    Windy = 13,
    WindyVariant = 14,
}

impl Condition {
    /// Every condition, in the order of its number on the wire.
    pub const ALL: [Condition; 15] = {
        use Condition::*;
        [
            ClearNight,
            Cloudy,
            Exceptional,
            Fog,
            Hail,
            Lightning,
            LightningRainy,
            PartlyCloudy,
            Pouring,
            Rainy,
            Snowy,
            SnowyRainy,
            Sunny,
            Windy,
            WindyVariant,
        ]
    };

    fn from_number(n: i128) -> Option<Condition> {
        Self::ALL.get(usize::try_from(n).ok()?).copied()
    }
}

/// A day's condition on the wire: a number, or null for none, which the add-on sends for a
/// Home Assistant word it does not know. A number this build does not know does not decode,
/// so an add-on bug shows.
mod condition {
    use super::*;

    pub fn encode<C, W: Write>(
        v: &Option<Condition>,
        e: &mut Encoder<W>,
        _: &mut C,
    ) -> Result<(), encode::Error<W::Error>> {
        match v {
            Some(c) => e.u8(*c as u8)?,
            None => e.null()?,
        };
        Ok(())
    }

    pub fn decode<C>(d: &mut Decoder<'_>, _: &mut C) -> Result<Option<Condition>, decode::Error> {
        if d.datatype()? == Type::Null {
            d.null()?;
            return Ok(None);
        }
        Condition::from_number(i128::from(d.int()?))
            .map(Some)
            .ok_or_else(|| decode::Error::message("unknown condition"))
    }
}

/// How far ahead of the device's clock a reading may be dated and still count as current:
/// clocks drift, and a station's stamp and the device's are never quite in step. Anything
/// further ahead is a wrong stamp, and the device shows a dash.
pub const CURRENT_SKEW_S: i64 = 5 * 60;

/// How old a current reading may be and still be shown. NWS stations report about hourly,
/// so two hours tolerates one missed report. Past it the device shows a dash, never an old
/// value as if it were current.
pub const CURRENT_MAX_AGE_S: i64 = 2 * 60 * 60;

/// The temperature out of doors now, and when it was observed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct Reading {
    /// Whole degrees.
    #[n(0)]
    pub degrees: i16,
    /// When the station observed it, never when the add-on sent it.
    #[n(1)]
    pub observed: UtcSeconds,
}

impl Reading {
    /// Whether the device may show it at `now`: observed at most [`CURRENT_MAX_AGE_S`]
    /// ago, or at most [`CURRENT_SKEW_S`] ahead.
    pub fn is_recent(&self, now: UtcSeconds) -> bool {
        let age = now.0.saturating_sub(self.observed.0);
        (-CURRENT_SKEW_S..=CURRENT_MAX_AGE_S).contains(&age)
    }
}
