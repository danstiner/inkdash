//! The forecast: up to four days, each with a condition and a high and a low.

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
pub struct Forecast {
    /// The house's local date of the first day, which is today when the add-on built the
    /// forecast. The device names each day from it, so it needs no time zone for the past.
    #[n(0)]
    pub date: Date,
    /// Day *i* is `date` plus *i*; a day the forecast lacks is [`Day::EMPTY`].
    #[n(1)]
    #[cbor(with = "days")]
    pub days: [Day; DAYS_MAX],
    /// The temperature now, if Home Assistant has one; left off the wire when not. Shown
    /// only while it is recent.
    #[n(2)]
    pub current: Option<Reading>,
}

/// An instant in whole seconds since the Unix epoch, never a local time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Encode, Decode)]
#[cbor(transparent)]
pub struct UtcSeconds(#[n(0)] pub i64);

impl UtcSeconds {
    /// The earliest instant.
    pub const MIN: Self = Self(i64::MIN);
}

/// The instant `seconds` later, stopping at the ends of the range.
impl std::ops::Add<i64> for UtcSeconds {
    type Output = Self;

    fn add(self, seconds: i64) -> Self {
        Self(self.0.saturating_add(seconds))
    }
}

/// The instant `seconds` earlier, stopping at the ends of the range.
impl std::ops::Sub<i64> for UtcSeconds {
    type Output = Self;

    fn sub(self, seconds: i64) -> Self {
        Self(self.0.saturating_sub(seconds))
    }
}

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
    /// The date `days` later, or earlier when negative, stopping at the ends of the range.
    pub fn saturating_add(self, days: i64) -> Self {
        let days = i64::from(self.0).saturating_add(days);
        Self(days.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32)
    }

    /// How many days after `earlier` this date is, negative when it is before.
    pub fn days_since(self, earlier: Self) -> i64 {
        i64::from(self.0) - i64::from(earlier.0)
    }

    /// The weekday, 0 for Monday: an index into [`Locale::weekdays`](crate::Locale).
    pub fn weekday(self) -> usize {
        // Day 0 of the epoch was a Thursday, which is 3 from Monday.
        (i64::from(self.0) + 3).rem_euclid(7) as usize
    }
}

/// The most days a forecast carries: today and the three shown.
pub const DAYS_MAX: usize = 4;

/// One local day's forecast, named by its place in the forecast: day *i* is the forecast's
/// `date` plus *i*. A missing condition, high or low is null on the wire, unless nothing
/// follows it, when it is left off and the array is shorter. The device never guesses one.
/// A day with all three missing is empty, [`Day::EMPTY`].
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

impl Day {
    /// Nothing known about the day.
    pub const EMPTY: Day = Day {
        condition: None,
        high: None,
        low: None,
    };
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

/// A forecast's days on the wire: an array of at most [`DAYS_MAX`] days, with trailing empty
/// days left off. A shorter array reads as the rest empty, with or without a set length;
/// more than [`DAYS_MAX`] do not decode.
mod days {
    use super::*;

    pub fn encode<C, W: Write>(
        v: &[Day; DAYS_MAX],
        e: &mut Encoder<W>,
        ctx: &mut C,
    ) -> Result<(), encode::Error<W::Error>> {
        let len = v
            .iter()
            .rposition(|d| *d != Day::EMPTY)
            .map_or(0, |i| i + 1);
        e.array(len as u64)?;
        for day in &v[..len] {
            e.encode_with(day, ctx)?;
        }
        Ok(())
    }

    pub fn decode<C>(d: &mut Decoder<'_>, ctx: &mut C) -> Result<[Day; DAYS_MAX], decode::Error> {
        let at = d.position();
        let too_many = || decode::Error::message("too many days").at(at);
        // A set length is refused before any day is read.
        if d.probe().array()?.is_some_and(|n| n > DAYS_MAX as u64) {
            return Err(too_many());
        }
        let mut days = [Day::EMPTY; DAYS_MAX];
        let mut slots = days.iter_mut();
        for day in d.array_iter_with::<C, Day>(ctx)? {
            // The slot first, so a fifth day is refused before it is read.
            let slot = slots.next().ok_or_else(too_many)?;
            *slot = day?;
        }
        Ok(days)
    }
}

/// How far ahead of the device's clock a reading may be dated and still count as current:
/// clocks drift, and a station's stamp and the device's are never quite in step. Anything
/// further ahead is a wrong stamp, and the device shows a dash.
pub const CURRENT_SKEW_S: i64 = 5 * 60;

/// How old a current reading may be and still be shown. Past it the device shows a dash, never
/// an old value as if it were current. The stamp is when the value last changed, so a
/// temperature that holds steady for longer also becomes a dash.
pub const CURRENT_MAX_AGE_S: i64 = 2 * 60 * 60;

/// The temperature out of doors now, and when its value last changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct Reading {
    /// Whole degrees.
    #[n(0)]
    pub degrees: i16,
    /// When Home Assistant last saw the value change, never when the add-on sent it.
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
