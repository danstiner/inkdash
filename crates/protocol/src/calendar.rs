//! The calendar: a few days of events, as the add-on read them.

use std::cmp::Ordering;

use minicbor::decode::{self, Decoder};
use minicbor::encode::{self, Encoder, Write};
use minicbor::{Decode, Encode};

use crate::state::{has_item, skip_rest};
use crate::time::{Date, TimeZone, UtcSeconds};

/// The calendar widget: the events of the house's local days from `date`, one count for each
/// day.
///
/// Encoded as `[date, event_counts, events]`. Reading checks every bound, so a received
/// calendar is always within them; building one that is not is refused when it is encoded.
/// The array may have no set length, and a reader skips items after the third, which a later
/// minor may add.
///
/// A day's events follow one rule. A timed event belongs to every local day it overlaps, one
/// of no length to the day of its start. An all-day event belongs to each of its dates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Calendar<'a> {
    /// The house's local date of the first day, as the forecast's. Day *i* is `date` plus
    /// *i*.
    pub date: Date,
    /// How many events each day has, from 1 to [`DAYS_MAX`] days; the length is the number of
    /// days the calendar covers. A count is the day's total, including any events the add-on
    /// left out of [`Calendar::events`] because a day sends at most [`DAY_EVENTS_MAX`]. The
    /// add-on keeps the first ones in wire order.
    ///
    /// A reader splits the events into days itself and takes a day's left-out events as its
    /// count less the events it has for that day, at least 0. The wire cannot check the counts
    /// against the events, as that needs the house's time zone.
    pub event_counts: EventCounts<'a>,
    /// The events of all the days in one list, in the order of [`Event`].
    pub events: Events<'a>,
}

/// How many days a calendar covers at most: the three the page shows, today first, and one spare
/// for a missed contact.
pub const DAYS_MAX: usize = 4;

/// How many events of one day the add-on sends. Telling the days apart needs the house's time
/// zone, so the wire checks only the total, [`EVENTS_TOTAL_MAX`].
pub const DAY_EVENTS_MAX: usize = 20;

/// The most events a calendar carries.
pub const EVENTS_TOTAL_MAX: usize = DAYS_MAX * DAY_EVENTS_MAX;

/// The longest title an event carries, in bytes. The add-on cuts a longer one at a character.
pub const TITLE_MAX: usize = 40;

impl<'a> Calendar<'a> {
    /// The events on day `i`, which is the date `date` plus `i`, in the order of
    /// [`Event`]. Nothing is allocated.
    pub fn day_events(
        &self,
        i: usize,
        zone: TimeZone,
    ) -> impl Iterator<Item = Event<'a>> + use<'a> {
        let date = self.date.saturating_add(i as i64);
        self.events
            .iter()
            .filter(move |event| event.is_on(date, zone))
    }

    /// How many events day `i` left out of [`Calendar::events`]: its count less the events
    /// on it, at least 0. A day past the counts has none.
    pub fn left_out(&self, i: usize, zone: TimeZone) -> usize {
        let count = self.event_counts.iter().nth(i).map_or(0, usize::from);
        count.saturating_sub(self.day_events(i, zone).count())
    }
}

impl<C> Encode<C> for Calendar<'_> {
    fn encode<W: Write>(
        &self,
        e: &mut Encoder<W>,
        _: &mut C,
    ) -> Result<(), encode::Error<W::Error>> {
        e.array(3)?
            .encode(self.date)?
            .encode(self.event_counts)?
            .encode(self.events)?;
        Ok(())
    }
}

impl<'b, C> Decode<'b, C> for Calendar<'b> {
    fn decode(d: &mut Decoder<'b>, _: &mut C) -> Result<Self, decode::Error> {
        let start = d.position();
        let len = d.array()?;
        let short = || decode::Error::message("calendar is short").at(start);
        if !has_item(d, len, 0)? {
            return Err(short());
        }
        let date = d.decode()?;
        if !has_item(d, len, 1)? {
            return Err(short());
        }
        let event_counts = d.decode()?;
        if !has_item(d, len, 2)? {
            return Err(short());
        }
        let events = d.decode()?;
        skip_rest(d, len, 3)?;
        Ok(Calendar {
            date,
            event_counts,
            events,
        })
    }
}

/// A calendar's event counts, built in memory to send or left encoded in the received bytes.
///
/// Reading checks the length and each count once, then walks the bytes again on demand, so a
/// received calendar allocates nothing. It is a list of 1 to [`DAYS_MAX`] counts, each within
/// 16 bits; encoding a list that is not is refused. The array may have no set length.
#[derive(Clone, Copy)]
pub struct EventCounts<'a>(CountsRepr<'a>);

#[derive(Clone, Copy)]
enum CountsRepr<'a> {
    List(&'a [u16]),
    Wire(&'a [u8]),
}

impl<'a> EventCounts<'a> {
    pub fn iter(&self) -> impl Iterator<Item = u16> + use<'a> {
        match self.0 {
            CountsRepr::List(counts) => CountsIter::List(counts.iter()),
            CountsRepr::Wire(bytes) => {
                let mut d = Decoder::new(bytes);
                match d.array() {
                    Ok(left) => CountsIter::Wire { d, left },
                    Err(_) => CountsIter::List([].iter()),
                }
            }
        }
    }

    /// The number of days.
    pub fn len(&self) -> usize {
        match self.0 {
            CountsRepr::List(counts) => counts.len(),
            CountsRepr::Wire(bytes) => match Decoder::new(bytes).array() {
                Ok(Some(n)) => n as usize,
                Ok(None) => self.iter().count(),
                Err(_) => 0,
            },
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn check(&self) -> Result<(), &'static str> {
        if (1..=DAYS_MAX).contains(&self.len()) {
            Ok(())
        } else {
            Err("event counts not from 1 to 4 days")
        }
    }
}

/// Walks [`EventCounts`]. Reading checked the bytes already, so it stops at the first fault
/// rather than reporting one.
enum CountsIter<'a> {
    List(std::slice::Iter<'a, u16>),
    Wire {
        d: Decoder<'a>,
        /// Counts to go; `None` when the array has no set length.
        left: Option<u64>,
    },
}

impl Iterator for CountsIter<'_> {
    type Item = u16;

    fn next(&mut self) -> Option<u16> {
        match self {
            CountsIter::List(counts) => counts.next().copied(),
            CountsIter::Wire { d, left } => {
                match left {
                    Some(0) => return None,
                    Some(n) => *n -= 1,
                    None if d.datatype().ok()? == minicbor::data::Type::Break => return None,
                    None => {}
                }
                d.u16().ok()
            }
        }
    }
}

impl PartialEq for EventCounts<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.iter().eq(other.iter())
    }
}

impl Eq for EventCounts<'_> {}

impl std::fmt::Debug for EventCounts<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

impl<'a> From<&'a [u16]> for EventCounts<'a> {
    fn from(counts: &'a [u16]) -> Self {
        EventCounts(CountsRepr::List(counts))
    }
}

impl<'b, C> Decode<'b, C> for EventCounts<'b> {
    fn decode(d: &mut Decoder<'b>, _: &mut C) -> Result<Self, decode::Error> {
        let start = d.position();
        let len = d.array()?;
        let bad = || decode::Error::message("event counts not from 1 to 4 days").at(start);
        // A set length is refused before any count is read.
        if len.is_some_and(|n| !(1..=DAYS_MAX as u64).contains(&n)) {
            return Err(bad());
        }
        let mut read = 0;
        while has_item(d, len, read)? {
            if read == DAYS_MAX as u64 {
                return Err(bad());
            }
            d.u16()?;
            read += 1;
        }
        // The break that ends an array of no set length.
        if len.is_none() {
            d.skip()?;
        }
        if read == 0 {
            return Err(bad());
        }
        Ok(EventCounts(CountsRepr::Wire(
            &d.input()[start..d.position()],
        )))
    }
}

impl<C> Encode<C> for EventCounts<'_> {
    fn encode<W: Write>(
        &self,
        e: &mut Encoder<W>,
        _: &mut C,
    ) -> Result<(), encode::Error<W::Error>> {
        self.check().map_err(encode::Error::message)?;
        e.array(self.len() as u64)?;
        for count in self.iter() {
            e.u16(count)?;
        }
        Ok(())
    }
}

/// One event.
///
/// Events are ordered by this type's `Ord`, which is the order they go in on the wire: all-day
/// events before timed ones; all-day by date, then more days first; timed by start, then
/// longer first; then by the title's bytes; then confirmed before tentative. Two events that
/// are equal in every field are equal in the order, which a wire list does not allow.
///
/// Encoded as `[kind, a, b, title]`. `kind` has bit 0 set for an all-day event and bit 1 for a
/// tentative one. A timed event's `a` is its start and `b` its duration in minutes, both in 32
/// bits; an all-day event's `a` is its date and `b` its days, both in 16.
///
/// A reader takes an array of four or more items and skips those after the fourth, and reads
/// only the two bits of `kind`, so a later minor can add a field or a flag without an older
/// reader refusing the state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Event<'a> {
    pub when: When,
    /// The event is tentative, not yet confirmed.
    pub tentative: bool,
    /// At most [`TITLE_MAX`] bytes.
    pub title: &'a str,
}

/// When an event is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    /// From an instant, for a length. The start is within 32 unsigned bits.
    Timed {
        start: UtcSeconds,
        /// The event's length in whole minutes.
        duration_min: u32,
    },
    /// Whole local days from a date. The date is within 16 unsigned bits, which is up to the
    /// year 2149.
    AllDay { date: Date, days: u16 },
}

const ALL_DAY: u8 = 1;
const TENTATIVE: u8 = 2;

impl Event<'_> {
    /// The first and last local date the event is on, both included.
    ///
    /// A timed event runs from its start for its length, end excluded, so one that ends at
    /// midnight is not on the next day. One of no length is on the day of its start. An
    /// all-day event is on each of its dates, and a day count of 0 is taken as 1.
    pub fn dates(&self, zone: TimeZone) -> (Date, Date) {
        match self.when {
            When::Timed {
                start,
                duration_min,
            } => {
                let first = zone.date_at(start);
                if duration_min == 0 {
                    return (first, first);
                }
                let end = start + i64::from(duration_min) * 60;
                (first, zone.date_at(end - 1))
            }
            When::AllDay { date, days } => (date, date.saturating_add(i64::from(days.max(1)) - 1)),
        }
    }

    /// Whether the event is on `date`, by [`Event::dates`].
    pub fn is_on(&self, date: Date, zone: TimeZone) -> bool {
        let (first, last) = self.dates(zone);
        first <= date && date <= last
    }

    fn check(&self) -> Result<(), &'static str> {
        if self.title.len() > TITLE_MAX {
            return Err("event title too long");
        }
        match self.when {
            When::Timed { start, .. } if u32::try_from(start.0).is_err() => {
                Err("event start does not fit 32 bits")
            }
            When::AllDay { date, .. } if u16::try_from(date.0).is_err() => {
                Err("event date does not fit 16 bits")
            }
            _ => Ok(()),
        }
    }
}

impl Ord for Event<'_> {
    fn cmp(&self, other: &Self) -> Ordering {
        let when = match (self.when, other.when) {
            (When::AllDay { date: a, days: x }, When::AllDay { date: b, days: y }) => {
                a.cmp(&b).then(y.cmp(&x))
            }
            (When::AllDay { .. }, When::Timed { .. }) => Ordering::Less,
            (When::Timed { .. }, When::AllDay { .. }) => Ordering::Greater,
            (
                When::Timed {
                    start: a,
                    duration_min: x,
                },
                When::Timed {
                    start: b,
                    duration_min: y,
                },
            ) => a.cmp(&b).then(y.cmp(&x)),
        };
        when.then_with(|| self.title.as_bytes().cmp(other.title.as_bytes()))
            .then(self.tentative.cmp(&other.tentative))
    }
}

impl PartialOrd for Event<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl<C> Encode<C> for Event<'_> {
    fn encode<W: Write>(
        &self,
        e: &mut Encoder<W>,
        _: &mut C,
    ) -> Result<(), encode::Error<W::Error>> {
        self.check().map_err(encode::Error::message)?;
        let tentative = if self.tentative { TENTATIVE } else { 0 };
        match self.when {
            When::Timed {
                start,
                duration_min,
            } => {
                // Checked above to fit.
                e.array(4)?
                    .u8(tentative)?
                    .u32(start.0 as u32)?
                    .u32(duration_min)?;
            }
            When::AllDay { date, days } => {
                e.array(4)?
                    .u8(ALL_DAY | tentative)?
                    .u16(date.0 as u16)?
                    .u16(days)?;
            }
        }
        e.str(self.title)?;
        Ok(())
    }
}

impl<'b, C> Decode<'b, C> for Event<'b> {
    fn decode(d: &mut Decoder<'b>, _: &mut C) -> Result<Self, decode::Error> {
        let start = d.position();
        let len = d.array()?;
        let short = || decode::Error::message("event is short").at(start);
        if !has_item(d, len, 0)? {
            return Err(short());
        }
        // Only the two known bits are read; the others are for a later minor.
        let kind = d.u64()?;
        let all_day = kind & u64::from(ALL_DAY) != 0;
        if !has_item(d, len, 1)? {
            return Err(short());
        }
        // The second and third items are 16 bits for an all-day event, 32 for a timed one.
        let (a, b) = if all_day {
            let a = u64::from(d.u16()?);
            if !has_item(d, len, 2)? {
                return Err(short());
            }
            (a, u64::from(d.u16()?))
        } else {
            let a = u64::from(d.u32()?);
            if !has_item(d, len, 2)? {
                return Err(short());
            }
            (a, u64::from(d.u32()?))
        };
        if !has_item(d, len, 3)? {
            return Err(short());
        }
        let when = if all_day {
            When::AllDay {
                date: Date(a as i32),
                days: b as u16,
            }
        } else {
            When::Timed {
                start: UtcSeconds(a as i64),
                duration_min: b as u32,
            }
        };
        let event = Event {
            when,
            tentative: kind & u64::from(TENTATIVE) != 0,
            title: d.str()?,
        };
        event
            .check()
            .map_err(|why| decode::Error::message(why).at(start))?;
        skip_rest(d, len, 4)?;
        Ok(event)
    }
}

/// A calendar's events, built in memory to send or left encoded in the received bytes.
///
/// Reading checks every event and the order once, then walks the bytes again on demand, so a
/// received calendar allocates nothing. It is a list of at most [`EVENTS_TOTAL_MAX`] events in the
/// strict order of [`Event`]; encoding a list that is not is refused. Two equal events are
/// not in order, so the add-on drops exact duplicates before it builds the list: the same
/// event in two calendars is sent once. The array may have no set length.
#[derive(Clone, Copy)]
pub struct Events<'a>(Repr<'a>);

#[derive(Clone, Copy)]
enum Repr<'a> {
    List(&'a [Event<'a>]),
    Wire(&'a [u8]),
}

impl<'a> Events<'a> {
    pub fn iter(&self) -> impl Iterator<Item = Event<'a>> + use<'a> {
        match self.0 {
            Repr::List(events) => EventsIter::List(events.iter()),
            Repr::Wire(bytes) => {
                let mut d = Decoder::new(bytes);
                match d.array() {
                    Ok(left) => EventsIter::Wire { d, left },
                    Err(_) => EventsIter::List([].iter()),
                }
            }
        }
    }

    pub fn len(&self) -> usize {
        match self.0 {
            Repr::List(events) => events.len(),
            Repr::Wire(bytes) => match Decoder::new(bytes).array() {
                Ok(Some(n)) => n as usize,
                Ok(None) => self.iter().count(),
                Err(_) => 0,
            },
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn check(&self) -> Result<(), &'static str> {
        if self.len() > EVENTS_TOTAL_MAX {
            return Err("too many events");
        }
        let mut last: Option<Event<'_>> = None;
        for event in self.iter() {
            event.check()?;
            if last.is_some_and(|last| last >= event) {
                return Err("events out of order");
            }
            last = Some(event);
        }
        Ok(())
    }
}

/// Walks [`Events`]. Reading checked the bytes already, so it stops at the first fault rather
/// than reporting one.
enum EventsIter<'a> {
    List(std::slice::Iter<'a, Event<'a>>),
    Wire {
        d: Decoder<'a>,
        /// Events to go; `None` when the array has no set length.
        left: Option<u64>,
    },
}

impl<'a> Iterator for EventsIter<'a> {
    type Item = Event<'a>;

    fn next(&mut self) -> Option<Event<'a>> {
        match self {
            EventsIter::List(events) => events.next().copied(),
            EventsIter::Wire { d, left } => {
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

impl PartialEq for Events<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.iter().eq(other.iter())
    }
}

impl Eq for Events<'_> {}

impl std::fmt::Debug for Events<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

impl<'a> From<&'a [Event<'a>]> for Events<'a> {
    fn from(events: &'a [Event<'a>]) -> Self {
        Events(Repr::List(events))
    }
}

impl<'b, C> Decode<'b, C> for Events<'b> {
    fn decode(d: &mut Decoder<'b>, _: &mut C) -> Result<Self, decode::Error> {
        let start = d.position();
        let len = d.array()?;
        let too_many = || decode::Error::message("too many events").at(start);
        // A set length is refused before any event is read.
        if len.is_some_and(|n| n > EVENTS_TOTAL_MAX as u64) {
            return Err(too_many());
        }
        let mut last: Option<Event<'b>> = None;
        let mut read = 0;
        while has_item(d, len, read)? {
            if read == EVENTS_TOTAL_MAX as u64 {
                return Err(too_many());
            }
            let at = d.position();
            let event: Event<'b> = d.decode()?;
            if last.is_some_and(|last| last >= event) {
                return Err(decode::Error::message("events out of order").at(at));
            }
            last = Some(event);
            read += 1;
        }
        // The break that ends an array of no set length.
        if len.is_none() {
            d.skip()?;
        }
        Ok(Events(Repr::Wire(&d.input()[start..d.position()])))
    }
}

impl<C> Encode<C> for Events<'_> {
    fn encode<W: Write>(
        &self,
        e: &mut Encoder<W>,
        _: &mut C,
    ) -> Result<(), encode::Error<W::Error>> {
        self.check().map_err(encode::Error::message)?;
        e.array(self.len() as u64)?;
        for event in self.iter() {
            e.encode(event)?;
        }
        Ok(())
    }
}
