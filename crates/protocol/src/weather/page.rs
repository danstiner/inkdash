//! The weather page's data: the hours' temperatures and conditions, five days, the
//! precipitation steps and their scale, the readings and the alerts. Numbers and short texts,
//! shaped by the add-on; the device places and draws them.

use minicbor::bytes::ByteSlice;
use minicbor::decode::{self, Decoder};
use minicbor::encode::{self, Encoder, Write};
use minicbor::{Decode, Encode};

use super::Condition;
use crate::list::Fields;
use crate::state::has_item;
use crate::time::UtcSeconds;

/// The most hours a page holds: five days.
pub const HOURS_MAX: usize = 120;
/// The most precipitation steps.
pub const STEPS_MAX: usize = 120;
/// The page's day columns: today and the next four.
pub const PAGE_DAYS: usize = 5;
/// The most flags on a day.
pub const FLAGS_MAX: usize = 2;
pub const READINGS_MAX: usize = 6;
pub const ALERTS_MAX: usize = 3;
/// An hour with no condition, in [`Page::conditions`].
pub const NO_CONDITION: u8 = 255;

/// The bounds of the page's texts, in bytes.
pub const LABEL_MAX: usize = 16;
pub const VALUE_MAX: usize = 12;
pub const FLAG_MAX: usize = 12;
pub const TOTAL_MAX: usize = 16;
pub const CAPTION_MAX: usize = 24;
pub const RULE_LABEL_MAX: usize = 8;
pub const ALERT_NAME_MAX: usize = 48;
pub const ALERT_TEXT_MAX: usize = 600;

/// The page. Sending one that breaks a bound is refused ([`Page::check`]), and so is reading
/// one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Page<'a> {
    /// The start of the first hour held; hour *i* starts *i* hours after it.
    pub first_hour: UtcSeconds,
    /// Whole degrees an hour, in the house's unit.
    pub degrees: Degrees<'a>,
    /// One byte an hour: the [`Condition`]'s number, or [`NO_CONDITION`]. As many as
    /// `degrees`.
    pub conditions: &'a [u8],
    pub days: [PageDay<'a>; PAGE_DAYS],
    /// The start of the first step; each step starts where the one before it ends.
    pub first_step: UtcSeconds,
    pub steps: Steps<'a>,
    pub scale: Scale<'a>,
    /// Where water freezes in the house's unit: 32 or 0.
    pub freezing: i16,
    pub readings: Readings<'a>,
    /// The most severe first, then the soonest.
    pub alerts: Alerts<'a>,
}

/// The fields a page has on the wire. A reader passes any after them.
const FIELDS: u64 = 10;

impl Page<'_> {
    /// The condition of hour `i`, if it has one.
    pub fn condition(&self, i: usize) -> Option<Condition> {
        Condition::from_number(u64::from(*self.conditions.get(i)?))
    }

    /// Every bound of the page.
    pub fn check(&self) -> Result<(), &'static str> {
        let long = |text: &str, max: usize| text.len() > max;
        if self.degrees.len() > HOURS_MAX {
            return Err("too many hours");
        }
        if self.conditions.len() != self.degrees.len() {
            return Err("conditions and hours differ in number");
        }
        if (0..self.conditions.len())
            .any(|i| self.conditions[i] != NO_CONDITION && self.condition(i).is_none())
        {
            return Err("unknown condition");
        }
        for day in &self.days {
            if day.chance.is_some_and(|c| c > 100) {
                return Err("a chance over 100");
            }
            if long(day.total, TOTAL_MAX) || day.flags.iter().any(|f| long(f, FLAG_MAX)) {
                return Err("a day's text is too long");
            }
        }
        if self.steps.len() > STEPS_MAX {
            return Err("too many steps");
        }
        self.steps.iter().try_for_each(|step| step.check())?;
        if long(self.scale.caption, CAPTION_MAX)
            || long(self.scale.low, RULE_LABEL_MAX)
            || long(self.scale.high, RULE_LABEL_MAX)
        {
            return Err("the scale's text is too long");
        }
        if self.readings.len() > READINGS_MAX {
            return Err("too many readings");
        }
        if self
            .readings
            .iter()
            .any(|r| long(r.label, LABEL_MAX) || long(r.value, VALUE_MAX))
        {
            return Err("a reading's text is too long");
        }
        if self.alerts.len() > ALERTS_MAX {
            return Err("too many alerts");
        }
        if self
            .alerts
            .iter()
            .any(|a| long(a.name, ALERT_NAME_MAX) || long(a.text, ALERT_TEXT_MAX))
        {
            return Err("an alert's text is too long");
        }
        Ok(())
    }
}

impl<C> Encode<C> for Page<'_> {
    fn encode<W: Write>(
        &self,
        e: &mut Encoder<W>,
        _: &mut C,
    ) -> Result<(), encode::Error<W::Error>> {
        self.check().map_err(encode::Error::message)?;
        e.array(FIELDS)?
            .encode(self.first_hour)?
            .encode(self.degrees)?
            .bytes(self.conditions)?
            .encode(self.days)?
            .encode(self.first_step)?
            .encode(self.steps)?
            .encode(self.scale)?
            .i16(self.freezing)?
            .encode(self.readings)?
            .encode(self.alerts)?;
        Ok(())
    }
}

impl<'b, C> Decode<'b, C> for Page<'b> {
    fn decode(d: &mut Decoder<'b>, _: &mut C) -> Result<Self, decode::Error> {
        let mut f = Fields::open(d, "page is short")?;
        let at = f.start;
        let page = Page {
            first_hour: f.read(d)?,
            degrees: f.read(d)?,
            conditions: f.read::<&ByteSlice>(d)?,
            days: f.read(d)?,
            first_step: f.read(d)?,
            steps: f.read(d)?,
            scale: f.read(d)?,
            freezing: f.read(d)?,
            readings: f.read(d)?,
            alerts: f.read(d)?,
        };
        f.close(d)?;
        page.check()
            .map_err(|fault| decode::Error::message(fault).at(at))?;
        Ok(page)
    }
}

/// A forecast's page, built in memory to send or left encoded in the received bytes.
///
/// A widget holding a page read out would be over 500 bytes, and the device lays out nine at a
/// time on a stack sized to what it measured; this is three words.
#[derive(Clone, Copy)]
pub struct Packed<'a>(PackedRepr<'a>);

#[derive(Clone, Copy)]
enum PackedRepr<'a> {
    Built(&'a Page<'a>),
    Wire(&'a [u8]),
}

impl<'a> Packed<'a> {
    /// The page. Reading a forecast checked the bytes already, so this is `None` only for a
    /// fault that reading would have refused.
    pub fn read(&self) -> Option<Page<'a>> {
        match self.0 {
            PackedRepr::Built(page) => Some(*page),
            PackedRepr::Wire(bytes) => minicbor::decode(bytes).ok(),
        }
    }
}

impl<'a> From<&'a Page<'a>> for Packed<'a> {
    fn from(page: &'a Page<'a>) -> Self {
        Packed(PackedRepr::Built(page))
    }
}

impl PartialEq for Packed<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.read() == other.read()
    }
}

impl Eq for Packed<'_> {}

impl std::fmt::Debug for Packed<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.read().fmt(f)
    }
}

impl<C> Encode<C> for Packed<'_> {
    fn encode<W: Write>(
        &self,
        e: &mut Encoder<W>,
        _: &mut C,
    ) -> Result<(), encode::Error<W::Error>> {
        let page = self
            .read()
            .ok_or_else(|| encode::Error::message("a page that does not read"))?;
        e.encode(page)?;
        Ok(())
    }
}

impl<'b, C> Decode<'b, C> for Packed<'b> {
    fn decode(d: &mut Decoder<'b>, _: &mut C) -> Result<Self, decode::Error> {
        let start = d.position();
        d.decode::<Page>()?;
        Ok(Packed(PackedRepr::Wire(&d.input()[start..d.position()])))
    }
}

/// One day column. A text that is not there is empty.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct PageDay<'a> {
    /// The daytime's condition; none once today's daytime is over.
    #[n(0)]
    #[cbor(with = "super::condition")]
    pub day: Option<Condition>,
    /// The condition of the night after it.
    #[n(1)]
    #[cbor(with = "super::condition")]
    pub night: Option<Condition>,
    /// The chance of precipitation, in percent.
    #[n(2)]
    pub chance: Option<u8>,
    /// The day's amount, as text ("0.6 in").
    #[b(3)]
    pub total: &'a str,
    #[b(4)]
    pub flags: [&'a str; FLAGS_MAX],
}

/// A stretch of the precipitation plot. On the wire it is `[hours, height, level]`, with 16
/// added to the level for snow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    /// How long it lasts: 1, 6 or 12.
    pub hours: u8,
    /// Its bar's height; 255 is the plot's height.
    pub height: u8,
    /// Its shade, a panel level from 2 to 11.
    pub level: u8,
    pub snow: bool,
}

/// What is added to a step's level on the wire when it is snow.
const SNOW: u8 = 16;

impl Step {
    fn check(&self) -> Result<(), &'static str> {
        if ![1, 6, 12].contains(&self.hours) {
            return Err("a step of neither 1, 6 nor 12 hours");
        }
        if !(2..=11).contains(&self.level) {
            return Err("a step's level is not 2 to 11");
        }
        Ok(())
    }
}

impl<C> Encode<C> for Step {
    fn encode<W: Write>(
        &self,
        e: &mut Encoder<W>,
        _: &mut C,
    ) -> Result<(), encode::Error<W::Error>> {
        e.array(3)?
            .u8(self.hours)?
            .u8(self.height)?
            .u8(self.level + if self.snow { SNOW } else { 0 })?;
        Ok(())
    }
}

impl<'b, C> Decode<'b, C> for Step {
    fn decode(d: &mut Decoder<'b>, _: &mut C) -> Result<Self, decode::Error> {
        let mut f = Fields::open(d, "step is short")?;
        let at = f.start;
        let (hours, height, last): (u8, u8, u8) = (f.read(d)?, f.read(d)?, f.read(d)?);
        f.close(d)?;
        let step = Step {
            hours,
            height,
            level: last % SNOW,
            snow: last >= SNOW,
        };
        // A level of 32 or more would read as a smaller one.
        if last >= 2 * SNOW {
            return Err(decode::Error::message("a step's level is not 2 to 11").at(at));
        }
        step.check()
            .map_err(|fault| decode::Error::message(fault).at(at))?;
        Ok(step)
    }
}

/// The precipitation plot's caption and the labels of its two rules, which are at two fifths and
/// four fifths of its height: a [`Step::height`] of 102 and of 204.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct Scale<'a> {
    #[b(0)]
    pub caption: &'a str,
    #[b(1)]
    pub low: &'a str,
    #[b(2)]
    pub high: &'a str,
}

/// One of the readings beside the weather now, ready to draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct Reading<'a> {
    #[b(0)]
    pub label: &'a str,
    #[b(1)]
    pub value: &'a str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct Alert<'a> {
    #[b(0)]
    pub name: &'a str,
    #[n(1)]
    pub starts: UtcSeconds,
    #[n(2)]
    pub ends: UtcSeconds,
    #[b(3)]
    pub text: &'a str,
}

pub type Degrees<'a> = Items<'a, i16, HOURS_MAX>;
pub type Steps<'a> = Items<'a, Step, STEPS_MAX>;
pub type Readings<'a> = Items<'a, Reading<'a>, READINGS_MAX>;
pub type Alerts<'a> = Items<'a, Alert<'a>, ALERTS_MAX>;

/// At most `MAX` items, built in memory to send or left encoded in the received bytes.
///
/// Reading checks every item once, then walks the bytes again on demand, so a received list
/// allocates nothing. The array may have no set length.
#[derive(Clone, Copy)]
pub struct Items<'a, T, const MAX: usize>(Repr<'a, T>);

#[derive(Clone, Copy)]
enum Repr<'a, T> {
    List(&'a [T]),
    Wire(&'a [u8]),
}

impl<'a, T: Decode<'a, ()> + Copy, const MAX: usize> Items<'a, T, MAX> {
    pub fn iter(&self) -> impl Iterator<Item = T> + use<'a, T, MAX> {
        match self.0 {
            Repr::List(items) => Iter::List(items.iter()),
            Repr::Wire(bytes) => {
                let mut d = Decoder::new(bytes);
                match d.array() {
                    Ok(left) => Iter::Wire { d, left },
                    Err(_) => Iter::List([].iter()),
                }
            }
        }
    }

    pub fn len(&self) -> usize {
        match self.0 {
            Repr::List(items) => items.len(),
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
}

/// Walks [`Items`]. Reading checked the bytes already, so it stops at the first fault rather
/// than reporting one.
enum Iter<'a, T> {
    List(std::slice::Iter<'a, T>),
    Wire {
        d: Decoder<'a>,
        /// Items to go; `None` when the array has no set length.
        left: Option<u64>,
    },
}

impl<'a, T: Decode<'a, ()> + Copy> Iterator for Iter<'a, T> {
    type Item = T;

    fn next(&mut self) -> Option<T> {
        match self {
            Iter::List(items) => items.next().copied(),
            Iter::Wire { d, left } => {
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

impl<'a, T: Decode<'a, ()> + Copy + PartialEq, const MAX: usize> PartialEq for Items<'a, T, MAX> {
    fn eq(&self, other: &Self) -> bool {
        self.iter().eq(other.iter())
    }
}

impl<'a, T: Decode<'a, ()> + Copy + Eq, const MAX: usize> Eq for Items<'a, T, MAX> {}

impl<'a, T: Decode<'a, ()> + Copy + std::fmt::Debug, const MAX: usize> std::fmt::Debug
    for Items<'a, T, MAX>
{
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

impl<'a, T, const MAX: usize> From<&'a [T]> for Items<'a, T, MAX> {
    fn from(items: &'a [T]) -> Self {
        Items(Repr::List(items))
    }
}

impl<'b, C, T: Decode<'b, ()> + Copy, const MAX: usize> Decode<'b, C> for Items<'b, T, MAX> {
    fn decode(d: &mut Decoder<'b>, _: &mut C) -> Result<Self, decode::Error> {
        let start = d.position();
        let len = d.array()?;
        let too_many = || decode::Error::message("too many items").at(start);
        // A set length is refused before any item is read.
        if len.is_some_and(|n| n > MAX as u64) {
            return Err(too_many());
        }
        let mut read = 0;
        while has_item(d, len, read)? {
            if read == MAX as u64 {
                return Err(too_many());
            }
            d.decode::<T>()?;
            read += 1;
        }
        // The break that ends an array of no set length.
        if len.is_none() {
            d.skip()?;
        }
        Ok(Items(Repr::Wire(&d.input()[start..d.position()])))
    }
}

impl<'a, C, T: Decode<'a, ()> + Encode<()> + Copy, const MAX: usize> Encode<C>
    for Items<'a, T, MAX>
{
    fn encode<W: Write>(
        &self,
        e: &mut Encoder<W>,
        _: &mut C,
    ) -> Result<(), encode::Error<W::Error>> {
        if self.len() > MAX {
            return Err(encode::Error::message("too many items"));
        }
        e.array(self.len() as u64)?;
        for item in self.iter() {
            e.encode(item)?;
        }
        Ok(())
    }
}
