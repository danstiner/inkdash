//! Home Assistant's time zone, shaped into the state the device is sent.

use std::time::Duration;

use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};
use protocol::ToDevice;
use protocol::weather::Forecast;
use tokio::sync::watch::{self, error::RecvError};
use tokio::time::{Instant, sleep_until};

use crate::ha::Home;
use crate::ha::forecast::Period;
use crate::ha::session::ANSWER_WITHIN;
use crate::ha::states::{EntityId, States};
use crate::server::Encoded;
use crate::shape::{self, ClockLabels};
use crate::weather::push_limits::PushLimits;

/// A zone that falls back across midnight can have its next change at or before `now`;
/// waiting for that instant would loop.
const LEAST_WAIT: Duration = Duration::from_secs(60);

/// Added to the wait, so a wall clock that slews cannot wake the task just before midnight.
const MARGIN: Duration = Duration::from_secs(1);

/// The home as a file holds it, for a run without Home Assistant: `{"time_zone": "<name>"}`.
pub fn read(text: &str) -> Result<Home, String> {
    let json: serde_json::Value =
        serde_json::from_str(text).map_err(|_| "the home file is not valid JSON".to_string())?;
    let zone = json
        .get("time_zone")
        .and_then(|v| v.as_str())
        .ok_or("the home file has no time_zone")?;
    Ok(Home {
        connected: true,
        time_zone: Some(zone.into()),
    })
}

/// How long to wait after `now` before shaping again.
pub fn wait(zone: &TimeZone, now: Timestamp) -> Duration {
    let until = shape::next_change(zone, now).duration_since(now);
    Duration::try_from(until.max(SignedDuration::ZERO))
        .unwrap_or(LEAST_WAIT)
        .max(LEAST_WAIT)
}

fn shaped(zone: &TimeZone, now: Timestamp, weather: Option<Forecast>) -> Encoded {
    let labels = ClockLabels::at(zone, now);
    let state = shape::state(shape::context(zone, now), labels.clock(), weather);
    Some(protocol::encode(&ToDevice::State(state)).into())
}

/// The weather's inputs: the entity to show, the periods of its forecast, and the entity states
/// that hold its temperature.
pub struct WeatherSource {
    pub entity: EntityId,
    pub periods: watch::Receiver<Option<Vec<Period>>>,
    pub states: watch::Receiver<States>,
}

/// Shapes a state when the time zone is first known, when it changes and when the home's
/// day or offset changes, until `home`'s sender is dropped. Each of those states has the latest
/// forecast in full. The first one waits for the weather to arrive, for at most `ANSWER_WITHIN`.
/// Between them, a change in the weather is sent as often as [`PushLimits`] allows.
///
/// `zone` follows the home's zone, for the heartbeats' context. While Home Assistant is away
/// the last zone stands.
pub async fn run(
    mut home: watch::Receiver<Home>,
    zone: watch::Sender<TimeZone>,
    state: watch::Sender<Encoded>,
    mut weather: Option<WeatherSource>,
    now: impl Fn() -> Timestamp,
) {
    let mut seen: Option<String> = None;
    let mut due: Option<Instant> = None;
    let mut reshape = false;
    // Set when the weather may have changed, and when a change that was held back may be sent.
    let mut check_weather = false;
    // The first state waits for the weather: the deadline, and whether it is waiting now.
    let mut weather_deadline: Option<Instant> = None;
    let mut waiting_for_weather = false;
    let mut limits = PushLimits::default();
    // When a change in the weather that was held back may be sent.
    let mut retry_at: Option<Instant> = None;
    loop {
        let name = home.borrow_and_update().time_zone.clone();
        if name != seen {
            seen = name;
            if let Some(name) = &seen {
                match TimeZone::get(name) {
                    Ok(known) => {
                        zone.send_replace(known);
                        reshape = true;
                    }
                    // The name is not logged: it can say where the home is.
                    Err(_) => log::warn!(
                        "Home Assistant's time zone is not in the tz database; \
                         the previous zone stays (UTC until one is known)"
                    ),
                }
            }
        }
        if check_weather {
            check_weather = false;
            // When this pass shapes a state anyway, that state reads the latest forecast itself.
            if !reshape {
                let (zone, at) = (zone.borrow().clone(), now());
                // Reading the forecast marks the weather as seen, even when no state has been
                // sent yet.
                let latest = weather.as_mut().and_then(|w| latest_forecast(&zone, at, w));
                if due.is_none() {
                    reshape = waiting_for_weather && latest.is_some();
                } else {
                    retry_at = None;
                    // Without a forecast nothing is sent, and the device keeps what it has.
                    if let Some(latest) = latest {
                        let allowed = limits.allow(latest, at.as_second());
                        if let Some(forecast) = allowed.send {
                            state.send_replace(shaped(&zone, at, Some(forecast)));
                            let word = |changed| if changed { "changed" } else { "same" };
                            log::info!(
                                "weather sent: days {}, temperature {}",
                                word(allowed.days_changed),
                                word(allowed.degree_changed),
                            );
                        }
                        retry_at = allowed.retry_after.map(|wait| {
                            log::debug!("weather: a change waits {} s", wait.as_secs());
                            Instant::now() + wait + MARGIN
                        });
                    }
                }
            }
        }
        if reshape {
            let (zone, at) = (zone.borrow().clone(), now());
            let latest = weather.as_mut().and_then(|w| latest_forecast(&zone, at, w));
            // The first state waits for the weather, so that a restart does not draw the panel
            // without it. The wait is as long as Home Assistant has to answer any request.
            let deadline = *weather_deadline.get_or_insert_with(|| Instant::now() + ANSWER_WITHIN);
            waiting_for_weather =
                due.is_none() && weather.is_some() && latest.is_none() && Instant::now() < deadline;
            if !waiting_for_weather {
                limits.record_sent(latest, at.as_second());
                state.send_replace(shaped(&zone, at, latest));
                // The deadline moves only here: a change of `home` must not defer it.
                due = Some(Instant::now() + wait(&zone, at) + MARGIN);
                retry_at = None;
            }
            reshape = false;
        }
        let (periods, states) = match &mut weather {
            Some(w) => (Some(&mut w.periods), Some(&mut w.states)),
            None => (None, None),
        };
        tokio::select! {
            changed = home.changed() => if changed.is_err() { return },
            () = sleep_until(due.unwrap_or_else(Instant::now)), if due.is_some() => reshape = true,
            changed = changed(periods) =>
                if changed.is_err() { return } else { check_weather = true },
            changed = changed(states) =>
                if changed.is_err() { return } else { check_weather = true },
            () = sleep_until(retry_at.unwrap_or_else(Instant::now)),
                if retry_at.is_some() => check_weather = true,
            () = sleep_until(weather_deadline.unwrap_or_else(Instant::now)),
                if waiting_for_weather => reshape = true,
        }
    }
}

/// The forecast built from the latest periods and the entity's latest state. It marks both as
/// seen. None while either is missing: after a reconnect they arrive separately, and a forecast
/// sent before its reading would spend a push to show a dash for the temperature.
fn latest_forecast(
    zone: &TimeZone,
    now: Timestamp,
    source: &mut WeatherSource,
) -> Option<Forecast> {
    let periods = source.periods.borrow_and_update();
    let states = source.states.borrow_and_update();
    let entity = states.get(&source.entity)?;
    Some(shape::forecast(
        zone,
        now,
        periods.as_deref()?,
        Some(entity),
    ))
}

/// Waits until `receiver` changes, and forever when there is no receiver. Returns an error when
/// the sender is gone.
async fn changed<T>(receiver: Option<&mut watch::Receiver<T>>) -> Result<(), RecvError> {
    match receiver {
        Some(receiver) => receiver.changed().await,
        None => std::future::pending().await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::time::sleep;

    fn at(s: &str) -> Timestamp {
        s.parse().unwrap()
    }

    #[test]
    fn the_file_gives_the_zone() {
        let home = read(r#"{"time_zone": "Asia/Kolkata"}"#).unwrap();
        assert_eq!(home.time_zone.as_deref(), Some("Asia/Kolkata"));
        assert!(read("{}").is_err());
        assert!(read("nonsense").is_err());
    }

    #[test]
    fn the_wait_is_to_midnight() {
        let z = TimeZone::get("America/New_York").unwrap();
        assert_eq!(
            wait(&z, at("2025-12-09T03:00:00Z")),
            Duration::from_secs(2 * 3600)
        );
    }

    #[test]
    fn the_wait_is_at_least_a_minute() {
        // Forward at 00:00, back at 01:00: the days around both changes are odd.
        let z = TimeZone::posix("CST5CDT,M3.2.0/0,M11.1.0/1").unwrap();
        let mut now = at("2025-03-08T00:00:00Z");
        let end = at("2025-03-11T00:00:00Z");
        let mut shortest = Duration::MAX;
        while now < end {
            shortest = shortest.min(wait(&z, now));
            now += SignedDuration::from_secs(30);
        }
        assert!(shortest >= LEAST_WAIT, "{shortest:?}");
        // A midnight 10 s away still waits the minute.
        assert_eq!(wait(&z, at("2025-03-08T04:59:50Z")), LEAST_WAIT);
    }

    #[tokio::test(start_paused = true)]
    async fn an_unknown_zone_after_a_known_one_changes_nothing() {
        let known = |name: &str| Home {
            connected: true,
            time_zone: Some(name.into()),
        };
        let (home_tx, home_rx) = watch::channel(known("America/New_York"));
        let (zone_tx, zone_rx) = watch::channel(TimeZone::UTC);
        let (state_tx, state_rx) = watch::channel(None);
        let task = tokio::spawn(run(home_rx, zone_tx, state_tx, None, || {
            at("2025-12-09T03:00:00Z")
        }));
        sleep(Duration::from_secs(1)).await;
        let (state, zone) = (state_rx.borrow().clone(), zone_rx.borrow().clone());
        assert!(state.is_some());
        assert_ne!(zone, TimeZone::UTC);
        home_tx.send_replace(known("Not/A_Zone"));
        sleep(Duration::from_secs(1)).await;
        assert_eq!(*state_rx.borrow(), state);
        assert_eq!(*zone_rx.borrow(), zone);
        task.abort();
    }

    // In the weather tests the home is in New York, and the clock starts at 22:00 on the 8th
    // there.
    const START: &str = "2025-12-09T03:00:00Z";
    const ENTITY: &str = "weather.example";

    fn new_york() -> Home {
        Home {
            connected: true,
            time_zone: Some("America/New_York".into()),
        }
    }

    fn period(start: &str, daytime: bool, high: i16) -> Period {
        Period {
            start: protocol::UtcMillis(at(start).as_millisecond()),
            daytime,
            temperature: Some(high),
            condition: Some(protocol::weather::Condition::Cloudy),
        }
    }

    /// Three local days of daytime periods, each a degree warmer than the last.
    fn periods() -> Vec<Period> {
        vec![
            period("2025-12-08T13:00:00Z", true, 5),
            period("2025-12-09T13:00:00Z", true, 6),
            period("2025-12-10T13:00:00Z", true, 7),
        ]
    }

    /// The entity's state at `degrees`, last updated `seconds` after the start.
    fn states(degrees: f64, seconds: i64) -> States {
        let updated = at(START).as_second() + seconds;
        let mut states = States::default();
        states.apply(&serde_json::json!({"a": {ENTITY: {
            "s": "cloudy",
            "a": {"temperature": degrees},
            "lc": updated,
            "lu": updated,
        }}}));
        states
    }

    /// The forecast in the state's Top 2, if it has one.
    fn forecast_in(state: &Encoded) -> Option<Forecast> {
        let bytes = state.as_ref()?;
        let Ok(protocol::Read::Message(ToDevice::State(state))) =
            protocol::decode::<ToDevice>(bytes)
        else {
            panic!("not a state");
        };
        let mut found = None;
        for slot in state.slots.iter() {
            match slot.widget {
                protocol::Widget::Weather(forecast) => {
                    assert_eq!(slot.id, protocol::overview::TOP_2);
                    found = Some(forecast);
                }
                _ => assert_eq!(slot.id, protocol::overview::TOP_1),
            }
        }
        found
    }

    struct Rig {
        periods: watch::Sender<Option<Vec<Period>>>,
        states: watch::Sender<States>,
        state: watch::Receiver<Encoded>,
        _home: watch::Sender<Home>,
        task: tokio::task::JoinHandle<()>,
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            self.task.abort();
        }
    }

    /// Starts the task with `periods` and `states`. Its clock follows tokio's paused time.
    async fn rig(periods: Option<Vec<Period>>, states: States) -> Rig {
        let (home_tx, home_rx) = watch::channel(new_york());
        let (zone_tx, _) = watch::channel(TimeZone::UTC);
        let (state_tx, state_rx) = watch::channel(None);
        let (periods_tx, periods_rx) = watch::channel(periods);
        let (states_tx, states_rx) = watch::channel(states);
        let (begun, start) = (Instant::now(), at(START));
        let weather = WeatherSource {
            entity: ENTITY.into(),
            periods: periods_rx,
            states: states_rx,
        };
        let task = tokio::spawn(run(home_rx, zone_tx, state_tx, Some(weather), move || {
            start + begun.elapsed()
        }));
        sleep(Duration::from_secs(1)).await;
        Rig {
            periods: periods_tx,
            states: states_tx,
            state: state_rx,
            _home: home_tx,
            task,
        }
    }

    impl Rig {
        /// The forecast in the latest state. It marks that state as seen.
        fn forecast(&mut self) -> Option<Forecast> {
            forecast_in(&self.state.borrow_and_update())
        }

        /// True when a state was sent since this was last called.
        fn changed(&mut self) -> bool {
            let changed = self.state.has_changed().unwrap();
            self.state.mark_unchanged();
            changed
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_restart_gives_the_same_bytes() {
        let run_once = || async {
            let (_home_tx, home_rx) = watch::channel(new_york());
            let (zone_tx, _) = watch::channel(TimeZone::UTC);
            let (state_tx, state_rx) = watch::channel(None);
            let (_periods_tx, periods_rx) = watch::channel(Some(periods()));
            let (_states_tx, states_rx) = watch::channel(states(7.4, 0));
            let weather = WeatherSource {
                entity: ENTITY.into(),
                periods: periods_rx,
                states: states_rx,
            };
            let task = tokio::spawn(run(home_rx, zone_tx, state_tx, Some(weather), || at(START)));
            sleep(Duration::from_secs(1)).await;
            task.abort();
            state_rx
        };
        let (first, second) = (run_once().await, run_once().await);
        let (first, second) = (first.borrow().clone(), second.borrow().clone());
        let zone = TimeZone::get("America/New_York").unwrap();
        let entity = states(7.4, 0);
        let expected = shaped(
            &zone,
            at(START),
            Some(shape::forecast(
                &zone,
                at(START),
                &periods(),
                entity.get(ENTITY),
            )),
        );
        assert!(first.is_some());
        assert_eq!(first, second);
        assert_eq!(first, expected);
    }

    #[tokio::test(start_paused = true)]
    async fn a_lost_forecast_and_its_return_send_nothing() {
        let mut rig = rig(Some(periods()), states(7.4, 0)).await;
        let first = rig.forecast();
        assert!(first.is_some());
        rig.periods.send_replace(None);
        rig.states.send_replace(States::default());
        sleep(Duration::from_secs(5)).await;
        assert!(!rig.changed());
        rig.periods.send_replace(Some(periods()));
        rig.states.send_replace(states(7.4, 0));
        sleep(Duration::from_secs(5)).await;
        assert!(!rig.changed());
    }

    #[tokio::test(start_paused = true)]
    async fn the_first_state_waits_for_the_weather() {
        // The zone is known at once; the forecast and the entity's state come after.
        let mut rig = rig(None, States::default()).await;
        assert!(rig.state.borrow().is_none());
        rig.periods.send_replace(Some(periods()));
        sleep(Duration::from_secs(1)).await;
        assert!(rig.state.borrow().is_none());
        rig.states.send_replace(states(7.4, 0));
        sleep(Duration::from_secs(1)).await;
        assert!(rig.changed());
        assert_eq!(rig.forecast().unwrap().current.unwrap().degrees, 7);
        sleep(Duration::from_secs(60)).await;
        assert!(!rig.changed());
    }

    #[tokio::test(start_paused = true)]
    async fn the_first_state_is_sent_without_weather_when_none_arrives() {
        let mut rig = rig(Some(periods()), States::default()).await;
        assert!(rig.state.borrow().is_none());
        sleep(ANSWER_WITHIN).await;
        assert!(rig.changed());
        assert_eq!(rig.forecast(), None);
        // The weather that arrives later is sent whole.
        rig.states.send_replace(states(7.4, 0));
        sleep(Duration::from_secs(1)).await;
        assert!(rig.changed());
        assert!(rig.forecast().is_some());
    }

    #[tokio::test(start_paused = true)]
    async fn midnight_shifts_the_days_and_sends_no_weather_without_periods() {
        let mut rig = rig(Some(periods()), states(7.4, 0)).await;
        let before = rig.forecast().unwrap();
        sleep(Duration::from_secs(2 * 3600 + 2)).await;
        assert!(rig.changed());
        let after = rig.forecast().unwrap();
        assert_eq!(after.date.0, before.date.0 + 1);
        assert_eq!(after.days[0], before.days[1]);
        assert_eq!(after.days[1], before.days[2]);
        sleep(Duration::from_secs(60)).await;
        assert!(!rig.changed());
        // With no periods at the next midnight, that state has no weather.
        rig.periods.send_replace(None);
        sleep(Duration::from_secs(24 * 3600)).await;
        assert!(rig.changed());
        assert_eq!(rig.forecast(), None);
    }

    #[tokio::test(start_paused = true)]
    async fn a_changed_whole_degree_is_sent_at_most_hourly() {
        let mut rig = rig(Some(periods()), states(7.4, 0)).await;
        let first = rig.forecast().unwrap();
        // The same degree with a newer time.
        rig.states.send_replace(states(7.3, 600));
        sleep(Duration::from_secs(600)).await;
        assert!(!rig.changed());
        // A different degree, within the hour.
        rig.states.send_replace(states(8.6, 1200));
        sleep(Duration::from_secs(50 * 60)).await;
        assert!(!rig.changed());
        sleep(Duration::from_secs(15 * 60)).await;
        assert!(rig.changed());
        let sent = rig.forecast().unwrap();
        assert_eq!(sent.current.unwrap().degrees, 9);
        assert_eq!(sent.days, first.days);
        // Nothing more is sent before midnight.
        sleep(Duration::from_secs(30 * 60)).await;
        assert!(!rig.changed());
    }
}
