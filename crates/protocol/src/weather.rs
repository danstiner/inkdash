//! The forecast: up to five days, each with a condition and a high and a low.

use minicbor::data::Type;
use minicbor::decode::{self, Decoder};
use minicbor::encode::{self, Encoder, Write};
use minicbor::{Decode, Encode};

use crate::state::write_instant;

/// The most days a forecast carries: today, the three shown, and one spare for a missed
/// contact.
pub const DAYS_MAX: usize = 5;

/// How far ahead of the device's clock a reading may be dated and still count as current:
/// clocks drift, and a station's stamp and the device's are never quite in step. Anything
/// further ahead is a wrong stamp, and the device shows a dash.
pub const CURRENT_SKEW_S: i64 = 5 * 60;

/// How old a current reading may be and still be shown. NWS stations report about hourly,
/// so two hours tolerates one missed report. Past it the device shows a dash, never an old
/// value as if it were current.
pub const CURRENT_MAX_AGE_S: i64 = 2 * 60 * 60;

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
    fn from_number(n: i128) -> Option<Condition> {
        use Condition::*;
        const ALL: [Condition; 15] = [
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
        ];
        ALL.get(usize::try_from(n).ok()?).copied()
    }
}

/// A day's condition on the wire: a number, or null for none. A number this build does not
/// know reads as none, so a later minor can add conditions and an older device draws no icon.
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
        Ok(Condition::from_number(i128::from(d.int()?)))
    }
}

/// One local day's forecast. The device names the day itself, from `starts`, the time zone
/// and the locale's weekdays ([`TimeZone::day_of`](crate::TimeZone::day_of)).
/// A missing condition is null on the wire. A missing high or low is null too, unless
/// nothing follows it, when it is left off and the array is shorter. The device never
/// guesses one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct Day {
    /// The local midnight that begins the day.
    #[n(0)]
    pub starts: UtcSeconds,
    #[n(1)]
    #[cbor(with = "condition")]
    pub condition: Option<Condition>,
    /// Whole degrees.
    #[n(2)]
    pub high: Option<i16>,
    /// Whole degrees.
    #[n(3)]
    pub low: Option<i16>,
}

/// Why days are not a forecast.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadDays {
    /// More than [`DAYS_MAX`].
    TooMany,
    /// Some day does not start after the one before it.
    OutOfOrder,
}

/// The days of a forecast, at most [`DAYS_MAX`], each starting after the one before.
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
        if days.windows(2).any(|w| w[0].starts >= w[1].starts) {
            return Err(BadDays::OutOfOrder);
        }
        Ok(Days(Repr::List(days)))
    }

    pub fn iter(&self) -> impl Iterator<Item = Day> + '_ {
        match self.0 {
            Repr::List(days) => DaysIter::List(days.iter()),
            Repr::Wire(bytes) => {
                let mut d = Decoder::new(bytes);
                DaysIter::Wire {
                    left: d.array().ok().flatten().unwrap_or(0),
                    d,
                }
            }
        }
    }
}

/// Walks [`Days`]; the bytes were checked, so it stops at the first fault.
enum DaysIter<'a, 'l> {
    List(std::slice::Iter<'l, Day>),
    Wire { d: Decoder<'a>, left: u64 },
}

impl<'a> Iterator for DaysIter<'a, '_> {
    type Item = Day;

    fn next(&mut self) -> Option<Day> {
        match self {
            DaysIter::List(days) => days.next().copied(),
            DaysIter::Wire { d, left } => {
                *left = left.checked_sub(1)?;
                let day = d.decode().ok();
                if day.is_none() {
                    *left = 0;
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

/// On the wire: a definite array of days. Days out of order, or more than [`DAYS_MAX`],
/// do not decode.
impl<'b, C> Decode<'b, C> for Days<'b> {
    fn decode(d: &mut Decoder<'b>, _: &mut C) -> Result<Self, decode::Error> {
        let start = d.position();
        d.skip()?;
        let bytes = &d.input()[start..d.position()];
        let mut items = Decoder::new(bytes);
        let n = items
            .array()?
            .ok_or_else(|| decode::Error::message("days must have a set length"))?;
        if n > DAYS_MAX as u64 {
            return Err(decode::Error::message("too many days"));
        }
        let mut last = None;
        for _ in 0..n {
            let day: Day = items.decode()?;
            if last.is_some_and(|l| l >= day.starts) {
                return Err(decode::Error::message("days out of order"));
            }
            last = Some(day.starts);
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

/// The forecast widget.
///
/// Degrees are in the house's unit, as Home Assistant reports them. The device draws `°`
/// with no unit letter, so it never needs to know the unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct Forecast<'a> {
    /// When Home Assistant gave the add-on this forecast, never when it was sent.
    #[n(0)]
    pub as_of: UtcSeconds,
    #[b(1)]
    pub days: Days<'a>,
    /// The temperature now, if Home Assistant has one; left off the wire when not. Shown
    /// only while it is recent.
    #[n(2)]
    pub current: Option<Reading>,
}
