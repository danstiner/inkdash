//! How the house writes a time, as the add-on sends it, and the formatter that writes one.

use core::fmt;

use minicbor::decode::{self, Decoder};
use minicbor::encode::{self, Encoder, Write};
use minicbor::{Decode, Encode};

/// From which minute of the day a label applies, such as "PM" from 720.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct Period<'a> {
    /// The minute of the day, `0..1440`.
    #[n(0)]
    pub from: u16,
    #[n(1)]
    pub label: &'a str,
}

/// The periods of a day, in order of `from`. Built in memory to send, or left encoded in the
/// received bytes, as [`Slots`](crate::Slots) is: reading checks every period once, and
/// `iter` walks the bytes again, so a received list allocates nothing.
#[derive(Clone, Copy)]
pub struct Periods<'a>(Repr<'a>);

#[derive(Clone, Copy)]
enum Repr<'a> {
    List(&'a [Period<'a>]),
    Wire(&'a [u8]),
}

impl<'a> Periods<'a> {
    /// No periods: `{p}` writes nothing.
    pub const EMPTY: Periods<'static> = Periods(Repr::List(&[]));

    pub fn iter(&self) -> impl Iterator<Item = Period<'a>> + '_ {
        match self.0 {
            Repr::List(periods) => PeriodsIter::List(periods.iter()),
            Repr::Wire(bytes) => {
                let mut d = Decoder::new(bytes);
                match d.array() {
                    Ok(left) => PeriodsIter::Wire { d, left },
                    Err(_) => PeriodsIter::List([].iter()),
                }
            }
        }
    }
}

/// Walks a [`Periods`]. Reading checked the bytes already, so it stops at the first fault.
enum PeriodsIter<'a, 'l> {
    List(core::slice::Iter<'l, Period<'a>>),
    Wire {
        d: Decoder<'a>,
        /// Items to go; `None` when the array has no set length.
        left: Option<u64>,
    },
}

impl<'a> Iterator for PeriodsIter<'a, '_> {
    type Item = Period<'a>;

    fn next(&mut self) -> Option<Period<'a>> {
        match self {
            PeriodsIter::List(periods) => periods.next().copied(),
            PeriodsIter::Wire { d, left } => {
                match left {
                    Some(0) => return None,
                    Some(n) => *n -= 1,
                    None if d.datatype().ok()? == minicbor::data::Type::Break => return None,
                    None => {}
                }
                d.decode().ok()
            }
        }
    }
}

impl PartialEq for Periods<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.iter().eq(other.iter())
    }
}

impl Eq for Periods<'_> {}

impl fmt::Debug for Periods<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

impl<'a> From<&'a [Period<'a>]> for Periods<'a> {
    fn from(periods: &'a [Period<'a>]) -> Self {
        Periods(Repr::List(periods))
    }
}

impl<'b, C> Decode<'b, C> for Periods<'b> {
    fn decode(d: &mut Decoder<'b>, _: &mut C) -> Result<Self, decode::Error> {
        let start = d.position();
        d.skip()?;
        let bytes = &d.input()[start..d.position()];
        let mut items = Decoder::new(bytes);
        match items.array()? {
            Some(n) => {
                for _ in 0..n {
                    items.decode::<Period<'b>>()?;
                }
            }
            None => {
                while items.datatype()? != minicbor::data::Type::Break {
                    items.decode::<Period<'b>>()?;
                }
            }
        }
        Ok(Periods(Repr::Wire(bytes)))
    }
}

impl<C> Encode<C> for Periods<'_> {
    fn encode<W: Write>(
        &self,
        e: &mut Encoder<W>,
        _: &mut C,
    ) -> Result<(), encode::Error<W::Error>> {
        e.array(self.iter().count() as u64)?;
        for period in self.iter() {
            e.encode(period)?;
        }
        Ok(())
    }
}

/// Patterns for writing a time. Besides literal text they use these tokens:
///
/// | token  | writes                          |
/// |--------|---------------------------------|
/// | `{H}`  | hour, 0 to 23                   |
/// | `{HH}` | hour, 00 to 23                  |
/// | `{h}`  | hour, 1 to 12                   |
/// | `{hh}` | hour, 01 to 12                  |
/// | `{K}`  | hour, 0 to 11                   |
/// | `{k}`  | hour, 1 to 24                   |
/// | `{mm}` | minute, 00 to 59                |
/// | `{p}`  | the label of the last period whose `from` is at or before the minute |
/// | `{E}`  | the weekday (`with_weekday` only; nothing in `pattern`) |
///
/// Any other text is copied as it is, a `{` that starts no token too.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct TimeFormat<'a> {
    /// A time of day.
    #[n(0)]
    pub pattern: &'a str,
    /// A weekday and a time of day.
    #[n(1)]
    pub with_weekday: &'a str,
    #[n(2)]
    pub periods: Periods<'a>,
}

/// How the house writes times and weekdays. Sent with full states only.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct Locale<'a> {
    #[b(0)]
    pub time: TimeFormat<'a>,
    /// Short weekday names, Monday first (ISO 8601).
    #[b(1)]
    pub weekdays: [&'a str; 7],
    /// What to write for 0 to 9; `None` for ASCII digits.
    #[b(2)]
    pub digits: Option<[&'a str; 10]>,
}
