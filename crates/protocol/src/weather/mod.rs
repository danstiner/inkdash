//! The forecast: up to four days, each with a condition and a high and a low. And the weather
//! page's data, which is asked for.

pub mod page;

use minicbor::decode::{self, Decoder};
use minicbor::encode::{self, Encoder, Write};
use minicbor::{Decode, Encode};

use crate::time::{Date, UtcSeconds};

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
    /// The first day's hours, which the widget draws as a hill; left off the wire when the
    /// add-on has none.
    #[n(3)]
    pub today: Option<Hours>,
}

/// The hour marks of a day, from its midnight to the next.
pub const HOUR_MARKS: usize = 25;

/// A day's hours, from its local midnight to the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct Hours {
    /// Whole degrees at each hour mark, in the house's unit.
    #[n(0)]
    pub degrees: [i16; HOUR_MARKS],
    /// What falls in each hour: a [`Sky`] packed, or [`Sky::CLEAR`].
    #[n(1)]
    #[cbor(with = "minicbor::bytes")]
    pub sky: [u8; HOUR_MARKS - 1],
    /// The wind in each hour, in km/h; 255 is that or more.
    #[n(2)]
    #[cbor(with = "minicbor::bytes")]
    pub wind: [u8; HOUR_MARKS - 1],
}

/// What falls in an hour. A byte on the wire: 1 for rain or 2 for snow in the low two bits,
/// then two bits of `intensity`, then four of `shade`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sky {
    pub snow: bool,
    /// How hard it falls, 1 to 3.
    pub intensity: u8,
    /// How likely it is, 0 to 9: the chance's tens.
    pub shade: u8,
}

impl Sky {
    /// An hour in which nothing falls.
    pub const CLEAR: u8 = 0;

    pub fn pack(self) -> u8 {
        (if self.snow { 2 } else { 1 })
            | (self.intensity.clamp(1, 3) << 2)
            | (self.shade.min(9) << 4)
    }

    /// None for a clear hour. A byte no build packs reads as the nearest it does.
    pub fn unpack(byte: u8) -> Option<Sky> {
        (byte & 3 != 0).then_some(Sky {
            snow: byte & 3 == 2,
            intensity: (byte >> 2 & 3).max(1),
            shade: (byte >> 4).min(9),
        })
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

    fn from_number(n: u64) -> Option<Condition> {
        Self::ALL.get(usize::try_from(n).ok()?).copied()
    }
}

/// On the wire a condition is its number, and none is null, which the add-on sends for a Home
/// Assistant word it does not know. A number this build does not know does not decode, so an
/// add-on bug shows.
impl<C> Encode<C> for Condition {
    fn encode<W: Write>(
        &self,
        e: &mut Encoder<W>,
        _: &mut C,
    ) -> Result<(), encode::Error<W::Error>> {
        e.u8(*self as u8)?;
        Ok(())
    }
}

impl<'b, C> Decode<'b, C> for Condition {
    fn decode(d: &mut Decoder<'b>, _: &mut C) -> Result<Self, decode::Error> {
        Condition::from_number(d.u64()?).ok_or_else(|| decode::Error::message("unknown condition"))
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
            // The slot first: a fifth day is refused as one too many, whatever its own error.
            let slot = slots.next().ok_or_else(too_many)?;
            *slot = day?;
        }
        Ok(days)
    }
}

/// How far ahead of the device's clock a reading may be dated and still count as current:
/// clocks drift, and a station's stamp and the device's are never quite in step. Anything
/// further ahead is a wrong stamp, and the device shows no temperature.
pub const CURRENT_SKEW_S: i64 = 5 * 60;

/// How long the device shows a current reading, counted from its stamp. After that it shows no
/// temperature, never an old value as if it were current. The add-on takes a reading back much
/// sooner, once Home Assistant's stamp is stale, so this limit is for a device the add-on
/// cannot reach. The add-on sends a newer reading only when its whole degree changed, so a
/// temperature that keeps the same whole degree for this long disappears until it changes.
pub const CURRENT_SHOWN_FOR_S: i64 = 12 * 60 * 60;

/// The temperature out of doors now, and when its entity last changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct Reading {
    /// Whole degrees.
    #[n(0)]
    pub degrees: i16,
    /// When the entity's state last changed in Home Assistant (any of its values, not only the
    /// temperature), never when the add-on sent it.
    #[n(1)]
    pub observed: UtcSeconds,
}
