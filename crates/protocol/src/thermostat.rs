//! The thermostat card, as the widget of a slot carries it.

use minicbor::decode::{self, Decoder};
use minicbor::{Decode, Encode};

use crate::list::{List, record};
use crate::locale::Temperature;
use crate::weather::page::Figure;

/// The most readings beside the dial.
pub const READINGS_MAX: usize = 2;

/// `[temperature, scale_low, scale_high, heat_setpoint, cool_setpoint, state, readings]`. The
/// add-on reads the thermostat's mode into these: the device knows a dial and its marks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Thermostat<'a> {
    /// What the thermostat measures, when it has a measure.
    pub temperature: Option<Temperature>,
    /// The ends of the dial's scale, the low under the high. The add-on picks them for the unit.
    pub scale_low: Temperature,
    pub scale_high: Temperature,
    /// What it heats to and what it cools to, each while the thermostat holds one.
    pub heat_setpoint: Option<Temperature>,
    pub cool_setpoint: Option<Temperature>,
    pub state: ThermostatState,
    /// Ready to draw.
    pub readings: List<'a, Figure<'a>, READINGS_MAX>,
}

impl Thermostat<'_> {
    fn scale_rises(&self) -> Result<(), &'static str> {
        if self.scale_low < self.scale_high {
            Ok(())
        } else {
            Err("a scale that does not rise")
        }
    }
}

record!(
    Thermostat,
    "thermostat is short",
    [
        temperature,
        scale_low,
        scale_high,
        heat_setpoint,
        cool_setpoint,
        state,
        readings
    ],
    [],
    scale_rises
);

/// One of the thermostat's set points.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
#[cbor(index_only)]
pub enum Setpoint {
    #[n(0)]
    Heat,
    #[n(1)]
    Cool,
}

/// What the system is doing now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Encode)]
#[cbor(index_only)]
pub enum ThermostatState {
    #[default]
    #[n(0)]
    Idle,
    #[n(1)]
    Heating,
    #[n(2)]
    Cooling,
}

/// One this build does not know reads as idle: the card draws no mark for it.
impl<'b, C> Decode<'b, C> for ThermostatState {
    fn decode(d: &mut Decoder<'b>, _: &mut C) -> Result<Self, decode::Error> {
        Ok(match d.u32()? {
            1 => ThermostatState::Heating,
            2 => ThermostatState::Cooling,
            _ => ThermostatState::Idle,
        })
    }
}
