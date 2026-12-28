//! The weather page's data: the hours' temperatures and conditions, five days, the
//! precipitation steps and their scale, the readings and the alerts. Numbers and short texts,
//! shaped by the add-on; the device places and draws them.

use minicbor::bytes::ByteSlice;
use minicbor::decode::{self, Decoder};
use minicbor::encode::{self, Encoder, Write};
use minicbor::{Decode, Encode};

use super::Condition;
use crate::list::{Fields, List};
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

    /// Every bound of the page but its lists', which they check themselves.
    pub fn check(&self) -> Result<(), &'static str> {
        let long = |text: &str, max: usize| text.len() > max;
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
        self.steps.iter().try_for_each(|step| step.check())?;
        if long(self.scale.caption, CAPTION_MAX)
            || long(self.scale.low, RULE_LABEL_MAX)
            || long(self.scale.high, RULE_LABEL_MAX)
        {
            return Err("the scale's text is too long");
        }
        if self
            .readings
            .iter()
            .any(|r| long(r.label, LABEL_MAX) || long(r.value, VALUE_MAX))
        {
            return Err("a reading's text is too long");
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

/// A forecast's page as its bytes, which were checked when they were read.
///
/// A widget holding a page read out would be over 500 bytes, and the device lays out nine at a
/// time on a stack sized to what it measured; this is two words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Packed<'a>(&'a [u8]);

impl<'a> Packed<'a> {
    /// `page` written to `bytes`; none when it breaks a bound.
    pub fn write(page: &Page<'_>, bytes: &'a mut Vec<u8>) -> Option<Self> {
        bytes.clear();
        minicbor::encode(page, &mut *bytes).ok()?;
        Some(Packed(bytes))
    }

    /// The page: always one, for the bytes read as one before.
    pub fn read(&self) -> Option<Page<'a>> {
        minicbor::decode(self.0).ok()
    }
}

impl<C> Encode<C> for Packed<'_> {
    fn encode<W: Write>(
        &self,
        e: &mut Encoder<W>,
        _: &mut C,
    ) -> Result<(), encode::Error<W::Error>> {
        e.writer_mut()
            .write_all(self.0)
            .map_err(encode::Error::write)
    }
}

impl<'b, C> Decode<'b, C> for Packed<'b> {
    fn decode(d: &mut Decoder<'b>, _: &mut C) -> Result<Self, decode::Error> {
        let start = d.position();
        d.decode::<Page>()?;
        Ok(Packed(&d.input()[start..d.position()]))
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

pub type Degrees<'a> = List<'a, i16, HOURS_MAX>;
pub type Steps<'a> = List<'a, Step, STEPS_MAX>;
pub type Readings<'a> = List<'a, Reading<'a>, READINGS_MAX>;
pub type Alerts<'a> = List<'a, Alert<'a>, ALERTS_MAX>;
