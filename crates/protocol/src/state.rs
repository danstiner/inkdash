use minicbor::decode::{self, Decoder};
use minicbor::encode::{self, Encoder, Write};
use minicbor::{Decode, Encode};

use crate::calendar::Calendar;
use crate::kitchen::Kitchen;
use crate::locale::Locale;
use crate::time::{TimeZone, UtcMillis, UtcSeconds};
use crate::weather::Forecast;

/// One local day: when it starts and how the clock writes it. The add-on writes the labels
/// in full; the device never computes a date.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct Day<'a> {
    #[n(0)]
    pub starts: UtcSeconds,
    #[n(1)]
    pub weekday: &'a str,
    #[n(2)]
    pub date: &'a str,
}

/// Today's labels, and tomorrow's with the instant they take over.
///
/// The add-on must send `tomorrow.starts > today.starts`; nothing checks it, and a wrong
/// value only shows wrong labels. `today.starts` is when today's labels start to apply, and
/// tomorrow's take over at `tomorrow.starts`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct Clock<'a> {
    #[b(0)]
    pub today: Day<'a>,
    #[b(1)]
    pub tomorrow: Day<'a>,
}

/// What a slot shows. A kind this build does not know reads as `Unknown`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Widget<'a> {
    Clock(Clock<'a>),
    Weather(Forecast),
    Calendar(Calendar<'a>),
    /// The Cook button. It has no data: the timers ride in the state's [`Kitchen`].
    Cook,
    Unknown,
}

const KIND_CLOCK: u64 = 0;
const KIND_WEATHER: u64 = 1;
const KIND_CALENDAR: u64 = 2;
// 3 is left for the todo list.
const KIND_COOK: u64 = 4;
/// What `Unknown` is written as. No reader knows it, so it reads back as `Unknown`.
const KIND_UNKNOWN: u64 = u16::MAX as u64;

/// Whether the array of length `len` has an item left after `read` items.
pub(crate) fn has_item(
    d: &mut Decoder<'_>,
    len: Option<u64>,
    read: u64,
) -> Result<bool, decode::Error> {
    match len {
        Some(n) => Ok(read < n),
        None => Ok(d.datatype()? != minicbor::data::Type::Break),
    }
}

/// Skips the items of the array of length `len` after the first `read`, and the break that
/// ends an array of no set length.
pub(crate) fn skip_rest(
    d: &mut Decoder<'_>,
    len: Option<u64>,
    read: u64,
) -> Result<(), decode::Error> {
    match len {
        Some(n) => {
            for _ in read..n {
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
    Ok(())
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
        } else if kind == i128::from(KIND_CALENDAR) {
            Widget::Calendar(d.decode()?)
        } else if kind == i128::from(KIND_COOK) {
            // The body is null for now; anything else is a fault, as for the known kinds.
            d.null()?;
            Widget::Cook
        } else {
            d.skip()?;
            Widget::Unknown
        };
        // Anything a later minor added after the body.
        skip_rest(d, len, 2)?;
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
            Widget::Calendar(calendar) => e.u64(KIND_CALENDAR)?.encode(calendar)?,
            Widget::Cook => e.u64(KIND_COOK)?.null()?,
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
    /// The kitchen timers. Left out when there are none, so a state without timers is the
    /// bytes it always was; a reader that does not know the field skips it.
    #[b(4)]
    #[cbor(skip_if = "no_timers")]
    pub kitchen: Option<Kitchen<'a>>,
}

impl DashState<'_> {
    /// What the layout of the bytes cannot check: a running timer ends no later than
    /// [`TIMER_WIRE_MAX_S`](crate::TIMER_WIRE_MAX_S) after the state's own `now`.
    pub(crate) fn check(&self) -> Result<(), &'static str> {
        let Some(kitchen) = &self.kitchen else {
            return Ok(());
        };
        let now = self.context.now.0.div_euclid(1000);
        let latest = now.saturating_add(i64::from(crate::TIMER_WIRE_MAX_S));
        for timer in kitchen.timers.iter() {
            if matches!(timer.state, crate::TimerState::Running { ends } if ends.0 > latest) {
                return Err("timer ends over two days from now");
            }
        }
        Ok(())
    }
}

fn no_timers(kitchen: &Option<Kitchen<'_>>) -> bool {
    kitchen.is_none_or(|k| k.timers.is_empty())
}
