use minicbor::decode::{self, Decoder};
use minicbor::encode::{self, Encoder, Write};
use minicbor::{Decode, Encode};

use crate::locale::Locale;
use crate::weather::Forecast;

/// An instant in milliseconds since the Unix epoch, never a local time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Encode, Decode)]
#[cbor(transparent)]
pub struct UtcMillis(#[n(0)] pub i64);

impl UtcMillis {
    /// The start of the minute after the one holding this instant. An instant at the start of
    /// a minute gives the start of the next one. It stops at the end of the range.
    ///
    /// Zones are a whole number of minutes from UTC, and in practice of quarter hours, so a
    /// minute of UTC is a local minute too.
    pub fn next_minute(self) -> UtcMillis {
        UtcMillis((self.0.div_euclid(MINUTE_MS) + 1).saturating_mul(MINUTE_MS))
    }
}

const MINUTE_MS: i64 = 60_000;

/// As `2026-12-12T08:42:57.250Z`, for logs.
impl std::fmt::Display for UtcMillis {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write_instant(f, self.0.div_euclid(1000), Some(self.0.rem_euclid(1000)))
    }
}

/// Writes seconds since the epoch as a UTC date and time, with milliseconds when given.
pub(crate) fn write_instant(
    f: &mut std::fmt::Formatter<'_>,
    seconds: i64,
    millis: Option<i64>,
) -> std::fmt::Result {
    let days = seconds.div_euclid(86_400);
    let s = seconds.rem_euclid(86_400);
    // Civil date from days since the epoch (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    write!(
        f,
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}",
        s / 3600,
        s / 60 % 60,
        s % 60
    )?;
    match millis {
        Some(ms) => write!(f, ".{ms:03}Z"),
        None => write!(f, "Z"),
    }
}

/// The house's offset from UTC, and the next time it changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct TimeZone {
    /// Seconds to add to UTC for local time.
    #[n(0)]
    pub offset_s: i32,
    /// `None` when the add-on knows of no change. Otherwise its offset holds from `at` on,
    /// and nothing is known past it.
    #[n(1)]
    pub next: Option<TimeZoneChange>,
}

impl TimeZone {
    /// The offset in force at `now`: the change's from its `at` on, else `offset_s`.
    pub fn offset_s_at(&self, now: UtcMillis) -> i32 {
        match self.next {
            Some(change) if now >= change.at => change.offset_s,
            _ => self.offset_s,
        }
    }
}

/// A change of offset, such as the clocks going forward.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct TimeZoneChange {
    /// When it takes effect.
    #[n(0)]
    pub at: UtcMillis,
    /// The offset from then on, in seconds to add to UTC.
    #[n(1)]
    pub offset_s: i32,
}

/// One local day: when it starts and how the clock writes it. The add-on writes the labels
/// in full; the device never computes a date.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct Day<'a> {
    #[n(0)]
    pub starts: UtcMillis,
    #[n(1)]
    pub weekday: &'a str,
    #[n(2)]
    pub date: &'a str,
}

/// Today's labels, and tomorrow's with the instant they take over.
///
/// The add-on must send `tomorrow.starts > today.starts`; nothing checks it, and a wrong
/// value only shows wrong labels. `today.starts` is when today's labels start to apply;
/// `showing` does not need it, but a reader may.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct Clock<'a> {
    #[b(0)]
    pub today: Day<'a>,
    #[b(1)]
    pub tomorrow: Day<'a>,
}

impl<'a> Clock<'a> {
    /// The labels to show at `now`: today's before tomorrow's start, tomorrow's from then on.
    ///
    /// It does not know when tomorrow ends. Past that the labels are stale, and the caller
    /// must stop showing them.
    pub fn showing(&self, now: UtcMillis) -> Day<'a> {
        if now < self.tomorrow.starts {
            self.today
        } else {
            self.tomorrow
        }
    }
}

/// What a slot shows. A kind this build does not know reads as `Unknown`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Widget<'a> {
    Clock(Clock<'a>),
    Weather(Forecast),
    Unknown,
}

const KIND_CLOCK: u64 = 0;
const KIND_WEATHER: u64 = 1;
/// What `Unknown` is written as. No reader knows it, so it reads back as `Unknown`.
const KIND_UNKNOWN: u64 = u16::MAX as u64;

/// Whether the array of length `len` has an item left after `read` items.
fn has_item(d: &mut Decoder<'_>, len: Option<u64>, read: u64) -> Result<bool, decode::Error> {
    match len {
        Some(n) => Ok(read < n),
        None => Ok(d.datatype()? != minicbor::data::Type::Break),
    }
}

/// On the wire: `[kind, body]`. A kind this build does not know has its body skipped.
///
/// A known kind with a bad body is an error that fails the whole state, on purpose: an
/// add-on bug should show up, not hide behind a placeholder. An array too short to hold
/// a kind and a body is an error too, so it cannot read into the item after it.
impl<'b, C> Decode<'b, C> for Widget<'b> {
    fn decode(d: &mut Decoder<'b>, _: &mut C) -> Result<Self, decode::Error> {
        let len = d.array()?;
        if !has_item(d, len, 0)? {
            return Err(decode::Error::message("widget has no kind"));
        }
        // Any integer, so a negative kind from a later minor is a kind to skip, not a fault.
        let kind = i128::from(d.int()?);
        if !has_item(d, len, 1)? {
            return Err(decode::Error::message("widget has no body"));
        }
        let widget = if kind == i128::from(KIND_CLOCK) {
            Widget::Clock(d.decode()?)
        } else if kind == i128::from(KIND_WEATHER) {
            Widget::Weather(d.decode()?)
        } else {
            d.skip()?;
            Widget::Unknown
        };
        // Anything a later minor added after the body.
        match len {
            Some(n) => {
                for _ in 2..n {
                    d.skip()?;
                }
            }
            None => {
                while d.datatype()? != minicbor::data::Type::Break {
                    d.skip()?;
                }
                d.skip()?;
            }
        }
        Ok(widget)
    }
}

impl<C> Encode<C> for Widget<'_> {
    fn encode<W: Write>(
        &self,
        e: &mut Encoder<W>,
        _: &mut C,
    ) -> Result<(), encode::Error<W::Error>> {
        e.array(2)?;
        match self {
            Widget::Clock(clock) => e.u64(KIND_CLOCK)?.encode(clock)?,
            Widget::Weather(forecast) => e.u64(KIND_WEATHER)?.encode(forecast)?,
            Widget::Unknown => e.u64(KIND_UNKNOWN)?.null()?,
        };
        Ok(())
    }
}

/// A position in the state's layout. The layout gives the number its meaning. This crate
/// names each layout's positions (see [`overview`]) but never checks an id against them; a
/// device's layout code ignores the numbers its layout lacks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SlotId(pub u8);

/// The positions of [`LayoutId::OVERVIEW`], numbered in reading order: the top row (two thirds, then
/// one third), the middle row's three, then the bottom row's four.
pub mod overview {
    use super::SlotId;

    pub const TOP_1: SlotId = SlotId(0);
    pub const TOP_2: SlotId = SlotId(1);
    pub const MIDDLE_1: SlotId = SlotId(2);
    pub const MIDDLE_2: SlotId = SlotId(3);
    pub const MIDDLE_3: SlotId = SlotId(4);
    pub const BOTTOM_1: SlotId = SlotId(5);
    pub const BOTTOM_2: SlotId = SlotId(6);
    pub const BOTTOM_3: SlotId = SlotId(7);
    pub const BOTTOM_4: SlotId = SlotId(8);
}

impl<C> Encode<C> for SlotId {
    fn encode<W: Write>(
        &self,
        e: &mut Encoder<W>,
        _: &mut C,
    ) -> Result<(), encode::Error<W::Error>> {
        e.u8(self.0)?;
        Ok(())
    }
}

/// One slot's widget.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode)]
pub struct Slot<'a> {
    #[n(0)]
    pub id: SlotId,
    #[b(1)]
    pub widget: Widget<'a>,
}

/// Any CBOR integer, negative or beyond 64 bits included.
struct AnyInt(i128);

impl<'b, C> Decode<'b, C> for AnyInt {
    fn decode(d: &mut Decoder<'b>, _: &mut C) -> Result<Self, decode::Error> {
        Ok(AnyInt(i128::from(d.int()?)))
    }
}

/// A slot as read: its id is wide until it is known to fit a `u8`.
#[derive(Decode)]
struct RawSlot<'a> {
    #[n(0)]
    id: AnyInt,
    #[b(1)]
    widget: Widget<'a>,
}

impl<'a> RawSlot<'a> {
    fn known(self) -> Option<Slot<'a>> {
        Some(Slot {
            id: SlotId(u8::try_from(self.id.0).ok()?),
            widget: self.widget,
        })
    }
}

/// The slots a state fills. A state is complete: a position with no slot shows nothing.
/// Built in memory to send, or left encoded in the received bytes.
///
/// Reading checks every slot once, then walks the bytes again on demand, so a received
/// state allocates nothing. A slot whose id is not in `0..=255`, negative included, is passed over: `iter`
/// never yields it. Every id that fits is yielded, whether or not the layout has that
/// position; the layout ignores the ones it lacks.
///
/// The encoded form can only come from `decode`, which checks every slot, so walking it
/// never meets a fault.
#[derive(Clone)]
pub struct Slots<'a>(Repr<'a>);

#[derive(Clone)]
enum Repr<'a> {
    List(Vec<Slot<'a>>),
    Wire(&'a [u8]),
}

impl<'a> Slots<'a> {
    /// A position filled twice is yielded twice; a reader that keeps the last one for each
    /// position lets the later slot win.
    pub fn iter(&self) -> impl Iterator<Item = Slot<'a>> + '_ {
        match &self.0 {
            Repr::List(slots) => SlotsIter::List(slots.iter()),
            Repr::Wire(bytes) => {
                let mut d = Decoder::new(bytes);
                match d.array() {
                    Ok(left) => SlotsIter::Wire { d, left },
                    Err(_) => SlotsIter::List([].iter()),
                }
            }
        }
    }
}

/// Walks a [`Slots`]. Reading checked the bytes already, so it stops at the first fault
/// rather than reporting one.
enum SlotsIter<'a, 'l> {
    List(std::slice::Iter<'l, Slot<'a>>),
    Wire {
        d: Decoder<'a>,
        /// Items to go; `None` when the array has no set length.
        left: Option<u64>,
    },
}

impl<'a> Iterator for SlotsIter<'a, '_> {
    type Item = Slot<'a>;

    fn next(&mut self) -> Option<Slot<'a>> {
        match self {
            SlotsIter::List(slots) => slots.next().copied(),
            SlotsIter::Wire { d, left } => loop {
                match left {
                    Some(0) => return None,
                    Some(n) => *n -= 1,
                    None if d.datatype().ok()? == minicbor::data::Type::Break => return None,
                    None => {}
                }
                if let Some(slot) = d.decode::<RawSlot<'a>>().ok()?.known() {
                    return Some(slot);
                }
            },
        }
    }
}

impl PartialEq for Slots<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.iter().eq(other.iter())
    }
}

impl Eq for Slots<'_> {}

impl std::fmt::Debug for Slots<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

impl<'a> From<Vec<Slot<'a>>> for Slots<'a> {
    fn from(slots: Vec<Slot<'a>>) -> Self {
        Slots(Repr::List(slots))
    }
}

impl<'b, C> Decode<'b, C> for Slots<'b> {
    fn decode(d: &mut Decoder<'b>, _: &mut C) -> Result<Self, decode::Error> {
        let start = d.position();
        d.skip()?;
        let bytes = &d.input()[start..d.position()];
        let mut items = Decoder::new(bytes);
        match items.array()? {
            Some(n) => {
                for _ in 0..n {
                    items.decode::<RawSlot<'b>>()?;
                }
            }
            None => {
                while items.datatype()? != minicbor::data::Type::Break {
                    items.decode::<RawSlot<'b>>()?;
                }
            }
        }
        Ok(Slots(Repr::Wire(bytes)))
    }
}

impl<C> Encode<C> for Slots<'_> {
    fn encode<W: Write>(
        &self,
        e: &mut Encoder<W>,
        _: &mut C,
    ) -> Result<(), encode::Error<W::Error>> {
        // The length comes first, so the slots are walked twice, once to count and once to
        // write. Walking is free: it allocates nothing.
        e.array(self.iter().count() as u64)?;
        for slot in self.iter() {
            e.encode(slot)?;
        }
        Ok(())
    }
}

/// A compiled-in layout, by number. A device that lacks the number shows `HOME`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Encode, Decode)]
#[cbor(transparent)]
pub struct LayoutId(#[n(0)] pub u8);

impl LayoutId {
    /// The only layout so far.
    pub const OVERVIEW: LayoutId = LayoutId(0);
}

/// What every message knows: the add-on's clock and the house's time zone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct Context {
    #[n(0)]
    pub now: UtcMillis,
    #[n(1)]
    pub tz: TimeZone,
}

/// Everything the screen shows, as the add-on last saw it: the whole state, not a change to
/// one.
#[derive(Clone, Debug, PartialEq, Eq, Encode, Decode)]
pub struct DashState<'a> {
    #[n(0)]
    pub context: Context,
    #[n(1)]
    pub layout: LayoutId,
    #[b(2)]
    pub slots: Slots<'a>,
    /// How to write times and weekdays. Only full states carry it; without it the device
    /// writes [`Locale::FALLBACK`](crate::Locale::FALLBACK).
    #[b(3)]
    #[cbor(skip_if = "Option::is_none")]
    pub locale: Option<Locale<'a>>,
}

#[cfg(test)]
mod minute_tests {
    use super::UtcMillis;

    #[test]
    fn the_next_minute_starts_strictly_after_the_instant() {
        let next = |at| UtcMillis(at).next_minute().0;
        // Inside a minute.
        assert_eq!(next(1), 60_000);
        assert_eq!(next(59_999), 60_000);
        assert_eq!(next(90_000), 120_000);
        // At the start of a minute it is the minute after.
        assert_eq!(next(0), 60_000);
        assert_eq!(next(60_000), 120_000);
        // Before 1970.
        assert_eq!(next(-1), 0);
        assert_eq!(next(-60_000), 0);
        assert_eq!(next(-60_001), -60_000);
        // The ends of the range: the first minute that starts in it, and no further than its
        // last instant.
        assert_eq!(next(i64::MIN), (i64::MIN / 60_000) * 60_000);
        assert_eq!(next(i64::MAX), i64::MAX);
    }
}

#[cfg(test)]
mod display_tests {
    use super::UtcMillis;

    #[test]
    fn an_instant_prints_as_utc() {
        assert_eq!(UtcMillis(0).to_string(), "1970-01-01T00:00:00.000Z");
        assert_eq!(
            UtcMillis(1_781_253_777_250).to_string(),
            "2026-06-12T08:42:57.250Z"
        );
        assert_eq!(UtcMillis(-1).to_string(), "1969-12-31T23:59:59.999Z");
    }
}
