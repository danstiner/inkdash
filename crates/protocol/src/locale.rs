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
/// | `{k}`  | hour, 1 to 24                   |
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

impl Locale<'static> {
    /// What a device writes for a state with no locale: 24 hours, ASCII digits and English
    /// short weekdays, so a time some days old still says which day.
    pub const FALLBACK: Locale<'static> = Locale {
        time: TimeFormat {
            pattern: "{HH}:{mm}",
            with_weekday: "{E} {HH}:{mm}",
            periods: Periods::EMPTY,
        },
        weekdays: ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"],
        digits: None,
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
    let name = weekday.and_then(|day| locale.weekdays.get(day).copied());
    write_pattern(
        out,
        &locale.time,
        minute,
        name,
        locale.digits.as_ref(),
        true,
    )
}

/// Writes the time of day with `locale`'s `pattern` but no day period: `{p}` writes nothing
/// and neither does the white space around it that only set the period apart, nor any
/// trailing white space. A pattern with no `{p}` is written as [`write_time`] writes it.
/// Allocates nothing.
pub fn write_bare_time(
    out: &mut impl fmt::Write,
    locale: Option<&Locale<'_>>,
    minute: u16,
) -> fmt::Result {
    let locale = locale.unwrap_or(&Locale::FALLBACK);
    write_pattern(
        out,
        &locale.time,
        minute,
        None,
        locale.digits.as_ref(),
        false,
    )
}

/// Text on its way out. Without a period, white space that ends a literal is held back, as
/// a slice of the pattern, until something follows it that keeps it.
struct Text<'o, 'a, W> {
    out: &'o mut W,
    period: bool,
    held: &'a str,
    written: bool,
    /// The last thing was a dropped `{p}` with nothing written before it.
    trim_next: bool,
}

impl<'a, W: fmt::Write> Text<'_, 'a, W> {
    fn flush(&mut self) -> fmt::Result {
        let held = std::mem::take(&mut self.held);
        self.out.write_str(held)
    }

    fn text(&mut self, text: &'a str) -> fmt::Result {
        if self.period {
            return self.out.write_str(text);
        }
        let text = if std::mem::take(&mut self.trim_next) {
            text.trim_start()
        } else {
            text
        };
        if text.is_empty() {
            return Ok(());
        }
        self.flush()?;
        let core = text.trim_end();
        if !core.is_empty() {
            self.out.write_str(core)?;
            self.written = true;
        }
        self.held = &text[core.len()..];
        Ok(())
    }

    fn number(&mut self, value: u16, width: usize, digits: Option<&[&str; 10]>) -> fmt::Result {
        self.trim_next = false;
        self.flush()?;
        self.written = true;
        write_number(self.out, value, width, digits)
    }

    fn period(&mut self, label: &'a str) -> fmt::Result {
        if self.period {
            return self.out.write_str(label);
        }
        self.held = "";
        self.trim_next = !self.written;
        Ok(())
    }
}

fn write_pattern(
    out: &mut impl fmt::Write,
    format: &TimeFormat<'_>,
    minute: u16,
    weekday: Option<&str>,
    digits: Option<&[&str; 10]>,
    period: bool,
) -> fmt::Result {
    let mut out = Text {
        out,
        period,
        held: "",
        written: false,
        trim_next: false,
    };
    let minute = minute % MINUTES_PER_DAY;
    let (hour, min) = (minute / 60, minute % 60);
    let mut rest = if weekday.is_some() {
        format.with_weekday
    } else {
        format.pattern
    };
    while let Some(open) = rest.find('{') {
        out.text(&rest[..open])?;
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
            Some("k") => Some((if hour == 0 { 24 } else { hour }, 1)),
            Some("mm") => Some((min, 2)),
            _ => None,
        };
        match (token, number) {
            (_, Some((value, width))) => out.number(value, width, digits)?,
            (Some("p"), _) => {
                let label = format
                    .periods
                    .iter()
                    .filter(|p| p.from <= minute)
                    .max_by_key(|p| p.from)
                    .map_or("", |p| p.label);
                out.period(label)?;
            }
            (Some("E"), _) => out.text(weekday.unwrap_or(""))?,
            _ => {
                // Not a token: the brace is text.
                out.text("{")?;
                rest = &rest[1..];
                continue;
            }
        }
        rest = &rest[token.map_or(0, str::len) + 2..];
    }
    out.text(rest)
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
