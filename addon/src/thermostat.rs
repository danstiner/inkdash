//! The thermostat's card: what it shows, from its entity's state.

use std::time::Duration;

use protocol::{
    RequestResult, Setpoint, Temperature, TemperatureScale, Thermostat, ThermostatState,
};
use serde_json::{Map, Value, json};
use tokio::sync::watch;
use tokio::time::{Instant, sleep_until};

use crate::ha::Home;
use crate::ha::call::{CallError, Client};
use crate::ha::states::{EntityId, States};
use crate::server::Encoded;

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
    /// none, and has none. The room's temperature is to the whole degree Fahrenheit or the
    /// half degree Celsius: a finer change draws nothing on the card.
    fn of(mode: &str, attributes: &Map<String, Value>, unit: TemperatureScale) -> Shown {
        let degrees = |name: &str| attributes.get(name)?.as_f64();
        let tenths = |name: &str| Some(Temperature((degrees(name)? * 10.0).round() as i16));
        let room = degrees("current_temperature").map(|degrees| match unit {
            TemperatureScale::Fahrenheit => Temperature(degrees.round() as i16 * 10),
            TemperatureScale::Celsius => Temperature((degrees * 2.0).round() as i16 * 5),
        });
        let (one, cools) = (tenths("temperature"), mode == "cool");
        Shown {
            temperature: room,
            heat_setpoint: tenths("target_temp_low").or(one.filter(|_| !cools)),
            cool_setpoint: tenths("target_temp_high").or(one.filter(|_| cools)),
            state: match attributes.get("hvac_action").and_then(Value::as_str) {
                Some("heating" | "preheating") => ThermostatState::Heating,
                Some("cooling") => ThermostatState::Cooling,
                _ => ThermostatState::Idle,
            },
        }
    }

    fn setpoint(&self, which: Setpoint) -> Option<Temperature> {
        match which {
            Setpoint::Heat => self.heat_setpoint,
            Setpoint::Cool => self.cool_setpoint,
        }
    }

    /// What `climate.set_temperature` takes to make the set point `which` be `to`; none when
    /// the thermostat has no such set point. One that holds a range takes its two ends
    /// together.
    fn change(&self, which: Setpoint, to: Temperature) -> Option<Value> {
        let degrees = |t: Temperature| f64::from(t.0) / 10.0;
        self.setpoint(which)?;
        let ends = match which {
            Setpoint::Heat => (to, self.cool_setpoint),
            Setpoint::Cool => (to, self.heat_setpoint),
        };
        Some(match (which, ends) {
            (Setpoint::Heat, (low, Some(high))) | (Setpoint::Cool, (high, Some(low))) => {
                json!({ "target_temp_low": degrees(low), "target_temp_high": degrees(high) })
            }
            (_, (one, None)) => json!({ "temperature": degrees(one) }),
        })
    }

    /// The card. Its dial's scale has what the thermostat heats to a quarter of the way round
    /// and what it cools to three quarters, so the card draws them in the same two places
    /// whatever they are and only the room's ink moves. With one of them the dial is 20°
    /// Fahrenheit or 12° Celsius wide, and with none it is from 60° or from 15°.
    pub fn widget(&self, scale: TemperatureScale) -> Thermostat<'static> {
        let (from, wide) = match scale {
            TemperatureScale::Fahrenheit => (600, 200),
            TemperatureScale::Celsius => (150, 120),
        };
        let (low, wide) = match (self.heat_setpoint, self.cool_setpoint) {
            (Some(Temperature(heat)), Some(Temperature(cool))) => {
                // Set points a degree apart at the least, so the dial has a width.
                let wide = 2 * (cool - heat).max(10);
                (heat - wide / 4, wide)
            }
            (Some(Temperature(heat)), None) => (heat - wide / 4, wide),
            (None, Some(Temperature(cool))) => (cool - wide / 4 * 3, wide),
            (None, None) => (from, wide),
        };
        Thermostat {
            temperature: self.temperature,
            scale_low: Temperature(low),
            scale_high: Temperature(low + wide),
            heat_setpoint: self.heat_setpoint,
            cool_setpoint: self.cool_setpoint,
            state: self.state,
            readings: [].as_slice().into(),
        }
    }
}

/// The least time between two changes of the room's temperature in what is shown: a room at
/// the edge of a degree would otherwise send a state, and draw, at each flicker.
const TEMPERATURE_EVERY: Duration = Duration::from_secs(5 * 60);

/// Keeps `out` at what the thermostat `entity` shows, in the unit of `home`, until `states`
/// ends; with no thermostat it never ends. It stays as it last was while Home Assistant is
/// away. A set point or what the system does changes at once; the room's temperature, once it
/// has changed, keeps for [`TEMPERATURE_EVERY`].
pub async fn follow(
    entity: Option<EntityId>,
    mut states: watch::Receiver<States>,
    home: watch::Receiver<Home>,
    out: watch::Sender<Option<Shown>>,
) {
    let Some(entity) = entity else {
        return std::future::pending().await;
    };
    // When the room's temperature may change next, and whether a change waits for then.
    let (mut free_at, mut waits) = (Instant::now(), false);
    loop {
        let unit = home.borrow().temperature_scale;
        let latest = {
            let states = states.borrow_and_update();
            let state = states.get(&entity);
            state.map(|s| Shown::of(&s.state, &s.attributes, unit))
        };
        if let Some(mut latest) = latest {
            let now = Instant::now();
            out.send_if_modified(|shown| {
                let was = shown.and_then(|s| s.temperature);
                waits = was.is_some() && latest.temperature != was && now < free_at;
                if waits {
                    latest.temperature = was;
                } else if latest.temperature != was {
                    free_at = now + TEMPERATURE_EVERY;
                }
                shown.replace(latest) != Some(latest)
            });
        }
        tokio::select! {
            changed = states.changed() => if changed.is_err() {
                return;
            },
            () = sleep_until(free_at), if waits => {}
        }
    }
}

/// What a device's change to a set point needs: the thermostat, what it shows, the house
/// (for its unit), and the state made from what the thermostat shows.
#[derive(Clone)]
pub struct Writes {
    pub entity: EntityId,
    pub shown: Followed,
    pub home: watch::Receiver<Home>,
    pub state: watch::Receiver<Encoded>,
}

/// How long a change waits to be seen, once Home Assistant has taken the call. This ends
/// before a request is given up on.
const SEEN_WITHIN: Duration = Duration::from_secs(5);

/// Makes the set point `which` be `to`, with Home Assistant's `climate.set_temperature`. The
/// thermostat's own limits are Home Assistant's to refuse.
pub async fn set(
    client: &Client,
    writes: Writes,
    (which, to, unit): (Setpoint, Temperature, TemperatureScale),
    within: Duration,
) -> RequestResult {
    let Writes {
        entity,
        mut shown,
        home,
        mut state,
    } = writes;
    // A device that has not heard the house's unit change would set a different warmth.
    if unit != home.borrow().temperature_scale {
        return RequestResult::Changed;
    }
    let is = |shown: &Option<Shown>| shown.and_then(|s| s.setpoint(which)) == Some(to);
    let mut data = {
        let now = shown.borrow();
        if is(&now) {
            return RequestResult::Done;
        }
        match now.and_then(|s| s.change(which, to)) {
            Some(data) => data,
            None => return RequestResult::Changed,
        }
    };
    data["entity_id"] = json!(entity);
    state.borrow_and_update();
    match client
        .perform("climate", "set_temperature", data, within)
        .await
    {
        Ok(()) => {}
        Err(CallError::Refused(code)) => {
            log::warn!("requests: Home Assistant refused a set point's change: {code}");
            return RequestResult::Home;
        }
        Err(_) => return RequestResult::Unconfirmed,
    }
    // `Done` says the change is on the device, as for a switch.
    let seen = async { shown.wait_for(is).await.is_ok() && state.changed().await.is_ok() };
    match tokio::time::timeout(SEEN_WITHIN, seen).await {
        Ok(true) => RequestResult::Done,
        Ok(false) | Err(_) => RequestResult::Unconfirmed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thermostat_that_holds_a_range_is_given_both_ends_and_any_other_the_one() {
        let shown = |heat: Option<i16>, cool: Option<i16>| Shown {
            temperature: None,
            heat_setpoint: heat.map(Temperature),
            cool_setpoint: cool.map(Temperature),
            state: ThermostatState::Idle,
        };
        let (heat, cool, to) = (Setpoint::Heat, Setpoint::Cool, Temperature(695));
        let range = shown(Some(680), Some(740));
        assert_eq!(
            range.change(heat, to),
            Some(json!({"target_temp_low": 69.5, "target_temp_high": 74.0}))
        );
        assert_eq!(
            range.change(cool, to),
            Some(json!({"target_temp_low": 68.0, "target_temp_high": 69.5}))
        );
        let heats = shown(Some(680), None);
        assert_eq!(heats.change(heat, to), Some(json!({"temperature": 69.5})));
        assert_eq!(heats.change(cool, to), None);
        assert_eq!(
            shown(None, Some(740)).change(cool, to),
            Some(json!({"temperature": 69.5}))
        );
        assert_eq!(shown(None, None).change(heat, to), None);
    }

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
            let unit = TemperatureScale::Fahrenheit;
            let shown = Shown::of(mode, attributes.as_object().unwrap(), unit);
            let got = (shown.heat_setpoint, shown.cool_setpoint, shown.state);
            assert_eq!(got, (heat, cool, state), "{mode}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn the_room_s_second_change_waits_five_minutes_and_a_set_point_does_not() {
        const ENTITY: &str = "climate.invented";
        let (states_tx, states_rx) = watch::channel(States::default());
        let home = Home {
            temperature_scale: TemperatureScale::Fahrenheit,
            ..Home::default()
        };
        let (_home_tx, home_rx) = watch::channel(home);
        let (out_tx, mut out) = watch::channel(None);
        tokio::spawn(follow(Some(ENTITY.into()), states_rx, home_rx, out_tx));
        let report = |room: f64, heat: f64| {
            let attributes = json!({"current_temperature": room, "temperature": heat});
            let event = json!({"a": {ENTITY: {"s": "heat", "a": attributes, "lc": 0.0}}});
            states_tx.send_modify(|s| drop(s.apply(&event)));
        };
        let shown = |out: &Followed| {
            let shown = out.borrow().unwrap();
            (shown.temperature.unwrap().0, shown.heat_setpoint.unwrap().0)
        };
        let began = Instant::now();
        report(68.0, 66.0);
        out.changed().await.unwrap();
        assert_eq!(shown(&out), (680, 660));
        report(69.0, 67.0);
        out.changed().await.unwrap();
        assert_eq!((shown(&out), began.elapsed()), ((680, 670), Duration::ZERO));
        out.changed().await.unwrap();
        assert_eq!(
            (shown(&out), began.elapsed()),
            ((690, 670), TEMPERATURE_EVERY)
        );
    }

    #[test]
    fn the_dial_has_the_heating_set_point_a_quarter_round_and_the_cooling_one_three() {
        let scale = |heat: Option<i16>, cool: Option<i16>| {
            let shown = Shown {
                temperature: None,
                heat_setpoint: heat.map(Temperature),
                cool_setpoint: cool.map(Temperature),
                state: ThermostatState::Idle,
            };
            let card = shown.widget(TemperatureScale::Fahrenheit);
            (card.scale_low.0, card.scale_high.0)
        };
        assert_eq!(scale(Some(680), Some(760)), (640, 800));
        assert_eq!(scale(Some(670), None), (620, 820));
        assert_eq!(scale(None, Some(780)), (630, 830));
    }

    #[test]
    fn the_room_is_to_the_whole_degree_fahrenheit_or_the_half_degree_celsius() {
        let room = |degrees: f64, unit| {
            let attributes = json!({ "current_temperature": degrees });
            Shown::of("heat", attributes.as_object().unwrap(), unit).temperature
        };
        use TemperatureScale::{Celsius, Fahrenheit};
        assert_eq!(room(68.4, Fahrenheit), Some(Temperature(680)));
        assert_eq!(room(68.5, Fahrenheit), Some(Temperature(690)));
        assert_eq!(room(20.2, Celsius), Some(Temperature(200)));
        assert_eq!(room(20.3, Celsius), Some(Temperature(205)));
        assert_eq!(room(-0.3, Celsius), Some(Temperature(-5)));
    }
}
