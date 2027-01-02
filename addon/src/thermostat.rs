//! The thermostat's card: what it shows, from its entity's state.

use protocol::{Temperature, TemperatureScale, Thermostat, ThermostatState};
use serde_json::{Map, Value};
use tokio::sync::watch;

use crate::ha::states::{EntityId, States};

/// What the card shows. Home Assistant gives a thermostat's temperatures in the house's unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shown {
    temperature: Option<Temperature>,
    heat_setpoint: Option<Temperature>,
    cool_setpoint: Option<Temperature>,
    state: ThermostatState,
}

/// What the thermostat shows, as [`follow`] keeps it: none until its entity has a state.
pub type Followed = watch::Receiver<Option<Shown>>;

impl Shown {
    /// What a thermostat in `mode` with these attributes shows. One that holds a range reports
    /// its two ends. Any other reports the one temperature it holds: the one it cools to in
    /// the cooling mode, and otherwise the one it heats to. One that is off or away reports
    /// none, and has none.
    fn of(mode: &str, attributes: &Map<String, Value>) -> Shown {
        let tenths = |name: &str| {
            let degrees = attributes.get(name)?.as_f64()?;
            Some(Temperature((degrees * 10.0).round() as i16))
        };
        let (one, cools) = (tenths("temperature"), mode == "cool");
        Shown {
            temperature: tenths("current_temperature"),
            heat_setpoint: tenths("target_temp_low").or(one.filter(|_| !cools)),
            cool_setpoint: tenths("target_temp_high").or(one.filter(|_| cools)),
            state: match attributes.get("hvac_action").and_then(Value::as_str) {
                Some("heating" | "preheating") => ThermostatState::Heating,
                Some("cooling") => ThermostatState::Cooling,
                _ => ThermostatState::Idle,
            },
        }
    }

    /// The card, its dial from 60° to 80° Fahrenheit or from 15° to 27° Celsius.
    pub fn widget(&self, scale: TemperatureScale) -> Thermostat<'static> {
        let (low, high) = match scale {
            TemperatureScale::Fahrenheit => (600, 800),
            TemperatureScale::Celsius => (150, 270),
        };
        Thermostat {
            temperature: self.temperature,
            scale_low: Temperature(low),
            scale_high: Temperature(high),
            heat_setpoint: self.heat_setpoint,
            cool_setpoint: self.cool_setpoint,
            state: self.state,
            readings: [].as_slice().into(),
        }
    }
}

/// Keeps `out` at what the thermostat `entity` shows, until `states` ends; with no thermostat
/// it never ends. It stays as it last was while Home Assistant is away.
pub async fn follow(
    entity: Option<EntityId>,
    mut states: watch::Receiver<States>,
    out: watch::Sender<Option<Shown>>,
) {
    let Some(entity) = entity else {
        return std::future::pending().await;
    };
    loop {
        let latest = {
            let states = states.borrow_and_update();
            let state = states.get(&entity);
            state.map(|s| Shown::of(&s.state, &s.attributes))
        };
        if latest.is_some() {
            out.send_if_modified(|shown| std::mem::replace(shown, latest) != latest);
        }
        if states.changed().await.is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_set_point_is_the_heating_or_the_cooling_one_by_what_the_thermostat_reports() {
        let degrees = |tenths| Some(Temperature(tenths));
        let (idle, heating) = (ThermostatState::Idle, ThermostatState::Heating);
        for (mode, attributes, heat, cool, state) in [
            // One temperature, as a thermostat that only heats reports it.
            (
                "heat",
                json!({"temperature": 68, "target_temp_low": null, "target_temp_high": null,
                       "hvac_action": "heating"}),
                degrees(680),
                None,
                heating,
            ),
            (
                "cool",
                json!({"temperature": 74.5}),
                None,
                degrees(745),
                idle,
            ),
            (
                "heat_cool",
                json!({"temperature": null, "target_temp_low": 68, "target_temp_high": 74,
                       "hvac_action": "idle"}),
                degrees(680),
                degrees(740),
                idle,
            ),
            ("off", json!({"temperature": null}), None, None, idle),
            ("unavailable", json!({}), None, None, idle),
        ] {
            let shown = Shown::of(mode, attributes.as_object().unwrap());
            let got = (shown.heat_setpoint, shown.cool_setpoint, shown.state);
            assert_eq!(got, (heat, cool, state), "{mode}");
        }
    }
}
