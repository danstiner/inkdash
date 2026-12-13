//! How the house writes a time, as the add-on sends it, and the formatter that writes one.

use core::fmt;

use minicbor::decode::{self, Decoder};
use minicbor::encode::{self, Encoder, Write};
use minicbor::{Decode, Encode};

const MINUTES_PER_DAY: u16 = 1440;
/// Bytes scanned for a token's `}`: the longest token, `HH`, and its braces.
const TOKEN_SCAN: usize = 4;

/// From which minute of the day a label applies, such as "PM" from 720.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct Period<'a> {
    /// The minute of the day, `0..1440`.
    #[n(0)]
    pub from: u16,
    #[n(1)]
    pub label: &'a str,
}

/// The periods of a day, in any order. Like [`Slots`](crate::Slots), a received list
/// stays encoded in its bytes: reading checks every period and allocates nothing.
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

/// Reading checked the bytes already, so it stops at the first fault.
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

/// Patterns for writing a time, with these tokens:
///
/// | token  | writes                          |
/// |--------|---------------------------------|
/// | `{H}`  | hour, 0 to 23                   |
/// | `{HH}` | hour, 00 to 23                  |
/// | `{h}`  | hour, 1 to 12                   |
/// | `{hh}` | hour, 01 to 12                  |
/// | `{K}`  | hour, 0 to 11                   |
/// | `{KK}` | hour, 00 to 11                  |
/// | `{k}`  | hour, 1 to 24                   |
/// | `{kk}` | hour, 01 to 24                  |
/// | `{mm}` | minute, 00 to 59                |
/// | `{p}`  | the label of the period with the greatest `from` at or before the minute; a `from` of 1440 or more never matches |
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
    /// How the clock writes the time alone.
    #[b(3)]
    pub clock: ClockFormat<'a>,
}

/// How the hours of the clock are written; the minutes are always two digits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
// The variants are named as the CLDR pattern letters are.
#[allow(non_camel_case_types)]
#[cbor(index_only)]
pub enum HourFormat {
    /// 0 to 23.
    #[n(0)]
    H,
    /// 00 to 23.
    #[n(1)]
    HH,
    /// 1 to 12.
    #[n(2)]
    h,
    /// 01 to 12.
    #[n(3)]
    hh,
    /// 0 to 11.
    #[n(4)]
    K,
    /// 00 to 11.
    #[n(5)]
    KK,
    /// 1 to 24: midnight is 24.
    #[n(6)]
    k,
    /// 01 to 24: midnight is 24.
    #[n(7)]
    kk,
}

impl HourFormat {
    /// Every format, for a device that wants the widest of the hours they can show.
    pub const ALL: [HourFormat; 8] = [
        Self::H,
        Self::HH,
        Self::h,
        Self::hh,
        Self::K,
        Self::KK,
        Self::k,
        Self::kk,
    ];

    /// Writes `hour` of the day (0 to 23; a larger one wraps) in ASCII digits.
    pub fn write(self, out: &mut impl fmt::Write, hour: u16) -> fmt::Result {
        let hour = hour % 24;
        let twelve = match hour % 12 {
            0 => 12,
            h => h,
        };
        let one_to_24 = if hour == 0 { 24 } else { hour };
        let (value, width) = match self {
            Self::H => (hour, 1),
            Self::HH => (hour, 2),
            Self::h => (twelve, 1),
            Self::hh => (twelve, 2),
            Self::K => (hour % 12, 1),
            Self::KK => (hour % 12, 2),
            Self::k => (one_to_24, 1),
            Self::kk => (one_to_24, 2),
        };
        if width == 2 && value < 10 {
            out.write_char('0')?;
        }
        write!(out, "{value}")
    }
}

/// The clock's time: the hours, the separator, then two digits of minutes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct ClockFormat<'a> {
    #[n(0)]
    pub hours: HourFormat,
    /// What stands between the hours and the minutes, at most [`SEPARATOR_MAX`](Self::SEPARATOR_MAX) bytes.
    #[n(1)]
    #[cbor(with = "separator")]
    pub separator: &'a str,
}

impl ClockFormat<'static> {
    /// What a device writes for a state with no locale: `13:05`.
    pub const FALLBACK: ClockFormat<'static> = ClockFormat {
        hours: HourFormat::HH,
        separator: ":",
    };
}

impl ClockFormat<'_> {
    /// The most bytes a separator may have. The longest in ICU's data is Canadian French's
    /// ` h `, at 3.
    pub const SEPARATOR_MAX: usize = 4;
}

mod separator {
    use super::{ClockFormat, Decoder, Encoder, Write, decode, encode};

    pub fn encode<C, W: Write>(
        s: &&str,
        e: &mut Encoder<W>,
        _: &mut C,
    ) -> Result<(), encode::Error<W::Error>> {
        if s.len() > ClockFormat::SEPARATOR_MAX {
            return Err(encode::Error::message("clock separator too long"));
        }
        e.str(s)?;
        Ok(())
    }

    pub fn decode<'b, C>(d: &mut Decoder<'b>, _: &mut C) -> Result<&'b str, decode::Error> {
        let s = d.str()?;
        if s.len() > ClockFormat::SEPARATOR_MAX {
            return Err(decode::Error::message("clock separator too long"));
        }
        Ok(s)
    }
}

/// How the house writes times and weekdays. Sent with full states only.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct Locale<'a> {
    #[b(0)]
    pub time: TimeFormat<'a>,
    /// Short weekday names, Monday first (ISO 8601), in the stand-alone form, for a label
    /// on its own.
    #[b(1)]
    pub weekdays: [&'a str; 7],
    /// What to write for 0 to 9; `None` for ASCII digits.
    #[b(2)]
    pub digits: Option<[&'a str; 10]>,
    /// The names `{E}` writes beside a time, where the language writes them differently
    /// (German has `Mo.` there and `Mo` alone); `None` when they are `weekdays`.
    #[b(3)]
    pub weekdays_in_time: Option<[&'a str; 7]>,
    /// The minus sign, written directly before the number: 1 to
    /// [`MINUS_MAX`](Self::MINUS_MAX) bytes; `None` for ASCII `-`. That includes a language
    /// that writes its sign elsewhere, which the add-on warns about when it substitutes `-`.
    #[b(4)]
    #[cbor(with = "minus")]
    pub minus: Option<&'a str>,
}

impl Locale<'_> {
    /// The most bytes a minus sign may have. A real sign is a bidi mark (3 bytes)
    /// and a sign (up to 3); 8 leaves room for one more character.
    pub const MINUS_MAX: usize = 8;
}

mod minus {
    use super::{Decoder, Encoder, Locale, Write, decode, encode};

    pub fn encode<C, W: Write>(
        s: &Option<&str>,
        e: &mut Encoder<W>,
        _: &mut C,
    ) -> Result<(), encode::Error<W::Error>> {
        match s {
            Some(s) if s.is_empty() || s.len() > Locale::MINUS_MAX => {
                Err(encode::Error::message("minus sign empty or too long"))
            }
            Some(s) => {
                e.str(s)?;
                Ok(())
            }
            None => {
                e.null()?;
                Ok(())
            }
        }
    }

    pub fn decode<'b, C>(d: &mut Decoder<'b>, _: &mut C) -> Result<Option<&'b str>, decode::Error> {
        if d.datatype()? == minicbor::data::Type::Null {
            d.null()?;
            return Ok(None);
        }
        let s = d.str()?;
        if s.is_empty() || s.len() > Locale::MINUS_MAX {
            return Err(decode::Error::message("minus sign empty or too long"));
        }
        Ok(Some(s))
    }
}

impl Locale<'static> {
    /// What a device writes for a state with no locale: 24 hours, ASCII digits and English
    /// short weekdays, so a time some days old still says which day.
    pub const FALLBACK: Locale<'static> = Locale {
        time: TimeFormat {
            pattern: "{HH}:{mm}",
            with_weekday: "{E} {HH}:{mm}",
            periods: Periods::EMPTY,
            clock: ClockFormat::FALLBACK,
        },
        weekdays: ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"],
        digits: None,
        weekdays_in_time: None,
        minus: None,
    };
}

/// Writes `minute` of the day with `locale`'s patterns, or with [`Locale::FALLBACK`]
/// when there is none. A `weekday` (0 is Monday) picks `with_weekday`; out of range, it is
/// the time alone. A `minute` past the day wraps. Allocates nothing.
pub fn write_time(
    out: &mut impl fmt::Write,
    locale: Option<&Locale<'_>>,
    minute: u16,
    weekday: Option<usize>,
) -> fmt::Result {
    let locale = locale.unwrap_or(&Locale::FALLBACK);
    let names = locale.weekdays_in_time.as_ref().unwrap_or(&locale.weekdays);
    let name = weekday.and_then(|day| names.get(day).copied());
    let pattern = if name.is_some() {
        locale.time.with_weekday
    } else {
        locale.time.pattern
    };
    write_pattern(
        out,
        &locale.time,
        pattern,
        minute,
        name,
        locale.digits.as_ref(),
    )
}

fn write_pattern(
    out: &mut impl fmt::Write,
    format: &TimeFormat<'_>,
    pattern: &str,
    minute: u16,
    weekday: Option<&str>,
    digits: Option<&[&str; 10]>,
) -> fmt::Result {
    let minute = minute % MINUTES_PER_DAY;
    let (hour, min) = (minute / 60, minute % 60);
    let mut rest = pattern;
    while let Some(open) = rest.find('{') {
        out.write_str(&rest[..open])?;
        rest = &rest[open..];
        // The scan is bounded, so a pattern of many `{` stays linear.
        let token = rest
            .as_bytes()
            .iter()
            .take(TOKEN_SCAN)
            .position(|&b| b == b'}')
            .map(|close| &rest[1..close]);
        let number = match token {
            Some("H") => Some((hour, 1)),
            Some("HH") => Some((hour, 2)),
            Some("h") => Some((if hour % 12 == 0 { 12 } else { hour % 12 }, 1)),
            Some("hh") => Some((if hour % 12 == 0 { 12 } else { hour % 12 }, 2)),
            Some("K") => Some((hour % 12, 1)),
            Some("KK") => Some((hour % 12, 2)),
            Some("k") => Some((if hour == 0 { 24 } else { hour }, 1)),
            Some("kk") => Some((if hour == 0 { 24 } else { hour }, 2)),
            Some("mm") => Some((min, 2)),
            _ => None,
        };
        match (token, number) {
            (_, Some((value, width))) => write_number(out, value, width, digits)?,
            (Some("p"), _) => {
                let label = format
                    .periods
                    .iter()
                    .filter(|p| p.from <= minute)
                    .max_by_key(|p| p.from)
                    .map_or("", |p| p.label);
                out.write_str(label)?;
            }
            (Some("E"), _) => out.write_str(weekday.unwrap_or(""))?,
            _ => {
                // Not a token: the brace is text.
                out.write_str("{")?;
                rest = &rest[1..];
                continue;
            }
        }
        rest = &rest[token.map_or(0, str::len) + 2..];
    }
    out.write_str(rest)
}

/// Writes `value` (under 100) in at least `width` digits, each through `digits`.
fn write_number(
    out: &mut impl fmt::Write,
    value: u16,
    width: usize,
    digits: Option<&[&str; 10]>,
) -> fmt::Result {
    let mut digit = |d: u16| match digits {
        Some(set) => out.write_str(set[usize::from(d)]),
        None => out.write_char(char::from(b'0' + d as u8)),
    };
    if value >= 10 {
        digit(value / 10)?;
    } else if width == 2 {
        digit(0)?;
    }
    digit(value % 10)
}
