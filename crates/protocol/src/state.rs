use minicbor::decode::{self, Decoder};
use minicbor::encode::{self, Encoder, Write};
use minicbor::{Decode, Encode};

/// An instant in milliseconds since the Unix epoch, never a local time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Encode, Decode)]
#[cbor(transparent)]
pub struct UtcMillis(#[n(0)] pub i64);

/// The house's offset from UTC, and the next time it changes.
#[derive(Clone, Debug, PartialEq, Eq, Encode, Decode)]
pub struct Zone {
    #[n(0)]
    pub offset_s: i32,
    #[n(1)]
    pub next: Option<ZoneChange>,
}

#[derive(Clone, Debug, PartialEq, Eq, Encode, Decode)]
pub struct ZoneChange {
    #[n(0)]
    pub at: UtcMillis,
    #[n(1)]
    pub offset_s: i32,
}

/// One local day: when it starts and how to write it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct Day<'a> {
    #[n(0)]
    pub starts: UtcMillis,
    #[n(1)]
    pub weekday: &'a str,
    #[n(2)]
    pub date: &'a str,
}

/// A list of days: built in memory to send, or left encoded in the received bytes.
///
/// Reading checks every day once, then walks the bytes again on demand, so a received
/// state allocates nothing.
///
/// The encoded form can only come from `decode`, which checks every day, so walking it
/// never meets a fault.
#[derive(Clone)]
pub struct Days<'a>(Repr<'a>);

#[derive(Clone)]
enum Repr<'a> {
    List(Vec<Day<'a>>),
    Wire(&'a [u8]),
}

impl<'a> Days<'a> {
    pub fn iter(&self) -> DaysIter<'a, '_> {
        match &self.0 {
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

/// Walks a [`Days`]. Reading checked the bytes already, so it stops at the first fault
/// rather than reporting one.
pub enum DaysIter<'a, 'l> {
    List(std::slice::Iter<'l, Day<'a>>),
    Wire {
        d: Decoder<'a>,
        /// Items to go; `None` when the array has no set length.
        left: Option<u64>,
    },
}

impl<'a> Iterator for DaysIter<'a, '_> {
    type Item = Day<'a>;

    fn next(&mut self) -> Option<Day<'a>> {
        match self {
            DaysIter::List(days) => days.next().copied(),
            DaysIter::Wire { d, left } => {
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

impl<'a> From<Vec<Day<'a>>> for Days<'a> {
    fn from(days: Vec<Day<'a>>) -> Self {
        Days(Repr::List(days))
    }
}

impl<'b, C> Decode<'b, C> for Days<'b> {
    fn decode(d: &mut Decoder<'b>, _: &mut C) -> Result<Self, decode::Error> {
        let start = d.position();
        d.skip()?;
        let bytes = &d.input()[start..d.position()];
        let mut items = Decoder::new(bytes);
        match items.array()? {
            Some(n) => {
                for _ in 0..n {
                    items.decode::<Day<'b>>()?;
                }
            }
            None => {
                while items.datatype()? != minicbor::data::Type::Break {
                    items.decode::<Day<'b>>()?;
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

/// The days the device can show without hearing from the add-on, today first.
#[derive(Clone, Debug, PartialEq, Eq, Encode, Decode)]
pub struct Masthead<'a> {
    #[b(0)]
    pub days: Days<'a>,
}

impl<'a> Masthead<'a> {
    /// Expects `days` sorted by start.
    /// The day holding `now`: the first before the list, the last after it.
    pub fn day_at(&self, now: UtcMillis) -> Option<Day<'a>> {
        let mut days = self.days.iter();
        let first = days.next()?;
        Some(
            std::iter::once(first)
                .chain(days)
                .take_while(|d| d.starts <= now)
                .last()
                .unwrap_or(first),
        )
    }

    /// Expects `days` sorted by start.
    /// The first day start after `now`.
    pub fn next_start(&self, now: UtcMillis) -> Option<UtcMillis> {
        self.days.iter().map(|d| d.starts).find(|&s| s > now)
    }
}

/// Everything the screen shows, as the add-on last saw it.
#[derive(Clone, Debug, PartialEq, Eq, Encode, Decode)]
pub struct DashState<'a> {
    #[n(0)]
    pub zone: Zone,
    #[b(1)]
    pub masthead: Masthead<'a>,
}
