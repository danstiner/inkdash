//! The weather page's data: the hours' temperatures and conditions, five days, the
//! precipitation steps and their scale, the figures and the alerts. Numbers and short texts,
//! shaped by the add-on; the device places and draws them. Sent only in answer to a request.

use minicbor::bytes::ByteSlice;
use minicbor::{Decode, Encode};

use super::{Condition, Hours};
use crate::list::{List, record};
use crate::time::{Date, UtcSeconds};

/// The most hours a page holds: five days.
pub const HOURS_MAX: usize = 120;
/// The most precipitation steps.
pub const STEPS_MAX: usize = 120;
/// The page's day columns: today and the next four.
pub const PAGE_DAYS: usize = 5;
/// The most flags on a day.
pub const FLAGS_MAX: usize = 2;
pub const FIGURES_MAX: usize = 6;
pub const ALERTS_MAX: usize = 3;
/// An hour with no condition, in [`Page::conditions`].
pub const NO_CONDITION: u8 = 255;
/// A step's height when its bar is as tall as the plot, and when it would be taller.
pub const HEIGHT_FULL: u8 = 254;
pub const HEIGHT_OVER: u8 = 255;
/// A step's darkest shade: ten shades in all.
pub const SHADE_MAX: u8 = 9;

/// The bounds of the page's texts, in bytes.
pub const LABEL_MAX: usize = 16;
pub const VALUE_MAX: usize = 12;
pub const FLAG_MAX: usize = 12;
pub const TOTAL_MAX: usize = 16;
pub const CAPTION_MAX: usize = 24;
pub const RULE_LABEL_MAX: usize = 8;
pub const ALERT_NAME_MAX: usize = 48;
pub const ALERT_TEXT_MAX: usize = 600;

/// `[date, now, first_hour, degrees, conditions, days, first_step, steps, scale, figures,
/// alerts]`. One over a bound is neither written nor read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Page<'a> {
    /// The house's local date of the first day, which is today when the add-on built the page.
    pub date: Date,
    /// The condition when it was built.
    pub now: Option<Condition>,
    /// The start of the first hour held; hour *i* starts *i* hours after it.
    pub first_hour: UtcSeconds,
    /// Whole degrees an hour, in the house's unit.
    pub degrees: List<'a, i16, HOURS_MAX>,
    /// One byte an hour: the [`Condition`]'s number, or [`NO_CONDITION`]. As many as
    /// `degrees`.
    pub conditions: &'a ByteSlice,
    pub days: [PageDay<'a>; PAGE_DAYS],
    /// The start of the first step; each step starts where the one before it ends.
    pub first_step: UtcSeconds,
    pub steps: List<'a, Step, STEPS_MAX>,
    pub scale: Scale<'a>,
    pub figures: List<'a, Figure<'a>, FIGURES_MAX>,
    /// The most severe first, then the soonest.
    pub alerts: List<'a, Alert<'a>, ALERTS_MAX>,
}

impl Page<'_> {
    /// The condition of hour `i`, if it has one.
    pub fn condition(&self, i: usize) -> Option<Condition> {
        Condition::from_number(u64::from(*self.conditions.get(i)?))
    }

    fn hours_and_steps(&self) -> Result<(), &'static str> {
        if self.conditions.len() != self.degrees.len() {
            return Err("conditions and hours differ in number");
        }
        let known = |i| self.conditions[i] == NO_CONDITION || self.condition(i).is_some();
        if !(0..self.conditions.len()).all(known) {
            return Err("unknown condition");
        }
        let drawn = |step: Step| [1, 6, 12].contains(&step.hours) && step.shade <= SHADE_MAX;
        if !self.steps.iter().all(drawn) {
            return Err("a step is not 1, 6 or 12 hours, or is over the darkest shade");
        }
        Ok(())
    }
}

record!(
    Page,
    "page is short",
    [
        date, now, first_hour, degrees, conditions, days, first_step, steps, scale, figures, alerts
    ],
    [],
    hours_and_steps
);

/// One day column: `[hours, day, night, chance, total, flags]`. A text that is not there is
/// empty.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageDay<'a> {
    /// The day's hours, from its local midnight to the next; none when the add-on has none.
    pub hours: Option<Hours>,
    /// The daytime's condition; none once today's daytime is over.
    pub day: Option<Condition>,
    /// The condition of the night after it.
    pub night: Option<Condition>,
    /// The chance of precipitation, in percent.
    pub chance: Option<u8>,
    /// The day's amount, as text ("0.6 in").
    pub total: &'a str,
    pub flags: [&'a str; FLAGS_MAX],
}

impl PageDay<'_> {
    fn chance_and_flags(&self) -> Result<(), &'static str> {
        if self.chance > Some(100) {
            return Err("a chance over 100");
        }
        if self.flags.iter().any(|flag| flag.len() > FLAG_MAX) {
            return Err("flag too long");
        }
        Ok(())
    }
}

record!(
    PageDay,
    "day is short",
    [hours, day, night, chance, total, flags],
    [total: TOTAL_MAX],
    chance_and_flags
);

/// A stretch of the precipitation plot: `[hours, height, shade, snow]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct Step {
    /// How long it lasts: 1, 6 or 12.
    #[n(0)]
    pub hours: u8,
    /// Its bar's height, where [`HEIGHT_FULL`] is the plot's; [`HEIGHT_OVER`] is a bar that
    /// goes over the plot's top, drawn cut off.
    #[n(1)]
    pub height: u8,
    /// How dark its bar is, from 0 to [`SHADE_MAX`], the darkest. The device picks the greys.
    #[n(2)]
    pub shade: u8,
    #[n(3)]
    pub snow: bool,
}

/// The precipitation plot's caption and the labels of its two rules: `[caption, low, high]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scale<'a> {
    pub caption: &'a str,
    pub low: &'a str,
    pub high: &'a str,
}

record!(
    Scale,
    "scale is short",
    [caption, low, high],
    [caption: CAPTION_MAX, low: RULE_LABEL_MAX, high: RULE_LABEL_MAX]
);

/// One of the figures beside the weather now, ready to draw: `[label, value]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Figure<'a> {
    pub label: &'a str,
    pub value: &'a str,
}

record!(
    Figure,
    "figure is short",
    [label, value],
    [label: LABEL_MAX, value: VALUE_MAX]
);

/// `[name, starts, ends, text]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Alert<'a> {
    pub name: &'a str,
    pub starts: UtcSeconds,
    pub ends: UtcSeconds,
    pub text: &'a str,
}

record!(
    Alert,
    "alert is short",
    [name, starts, ends, text],
    [name: ALERT_NAME_MAX, text: ALERT_TEXT_MAX]
);
