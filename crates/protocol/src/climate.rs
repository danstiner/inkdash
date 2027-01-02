//! The thermostat card, as the widget of a slot carries it.

use minicbor::{Decode, Encode};

use crate::list::{List, record};
use crate::weather::page::Figure;

/// The most set points: one to heat to and one to cool to.
pub const TARGETS_MAX: usize = 2;
/// The most readings beside the dial.
pub const READINGS_MAX: usize = 2;

/// `[temperature, low, high, targets, running, readings]`. Degrees are whole, in the house's unit.
/// The add-on reads the thermostat's mode into these: the device knows a dial and its marks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Climate<'a> {
    /// What the thermostat measures, when it has a measure.
    pub temperature: Option<i16>,
    /// The ends of the dial's scale, `low` under `high`. The add-on picks them for the unit.
    pub low: i16,
    pub high: i16,
    /// The set points, the lower first: none while the thermostat holds no temperature, two
    /// while it both heats and cools. [`RequestKind::SetTarget`](crate::RequestKind::SetTarget)
    /// names one by its place here.
    pub targets: List<'a, i16, TARGETS_MAX>,
    pub running: Running,
    /// Ready to draw.
    pub readings: List<'a, Figure<'a>, READINGS_MAX>,
}

impl Climate<'_> {
    fn scale_rises(&self) -> Result<(), &'static str> {
        if self.low < self.high {
            Ok(())
        } else {
            Err("a scale that does not rise")
        }
    }
}

record!(
    Climate,
    "climate is short",
    [temperature, low, high, targets, running, readings],
    [],
    scale_rises
);

/// What the system is doing now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Encode, Decode)]
#[cbor(index_only)]
pub enum Running {
    #[default]
    #[n(0)]
    Idle,
    #[n(1)]
    Heating,
    #[n(2)]
    Cooling,
}
