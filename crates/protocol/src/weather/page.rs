//! The weather page's data: five days with their hours, the figures and the alerts. Numbers
//! and short texts, shaped by the add-on; the device places and draws them. Sent only in
//! answer to a request.

use super::{Condition, Hours};
use crate::list::{List, record};
use crate::time::{Date, UtcSeconds};

/// The page's days: today and the next four.
pub const PAGE_DAYS: usize = 5;
/// The most flags on a day.
pub const FLAGS_MAX: usize = 2;
pub const FIGURES_MAX: usize = 6;
pub const ALERTS_MAX: usize = 3;

/// The bounds of the page's texts, in bytes.
pub const LABEL_MAX: usize = 16;
pub const VALUE_MAX: usize = 12;
pub const FLAG_MAX: usize = 12;
pub const TOTAL_MAX: usize = 16;
pub const ALERT_NAME_MAX: usize = 48;
pub const ALERT_TEXT_MAX: usize = 600;

/// `[date, now, days, figures, alerts]`. One over a bound is neither written nor read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Page<'a> {
    /// The house's local date of the first day, which is today when the add-on built the page.
    pub date: Date,
    /// The condition when it was built.
    pub now: Option<Condition>,
    pub days: [PageDay<'a>; PAGE_DAYS],
    pub figures: List<'a, Figure<'a>, FIGURES_MAX>,
    /// The most severe first, then the soonest.
    pub alerts: List<'a, Alert<'a>, ALERTS_MAX>,
}

record!(
    Page,
    "page is short",
    [date, now, days, figures, alerts],
    []
);

/// One day: `[hours, chance, total, flags]`. A text that is not there is empty.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageDay<'a> {
    /// The day's hours, from its local midnight to the next; none when the add-on has none.
    pub hours: Option<Hours>,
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
    [hours, chance, total, flags],
    [total: TOTAL_MAX],
    chance_and_flags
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
