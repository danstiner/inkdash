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
use crate::pushes::Sent;
use crate::server::Encoded;
use crate::shape::{self, ClockLabels};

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

/// Where the weather comes from: the entity, its forecast's periods and the entities' states.
pub struct Weather {
    pub entity: EntityId,
    pub periods: watch::Receiver<Option<Vec<Period>>>,
    pub states: watch::Receiver<States>,
}

/// Shapes a state when the time zone is first known, when it changes and when the home's
/// day or offset changes, until `home`'s sender is dropped. Each of those carries the whole
/// weather; the first waits for it, up to `ANSWER_WITHIN`. A change of the weather alone goes as `pushes` allows.
///
/// `zone` follows the home's zone, for the heartbeats' context. While Home Assistant is away
/// the last zone stands.
pub async fn run(
    mut home: watch::Receiver<Home>,
    zone: watch::Sender<TimeZone>,
    state: watch::Sender<Encoded>,
    mut weather: Option<Weather>,
    now: impl Fn() -> Timestamp,
) {
    let mut seen: Option<String> = None;
    let mut due: Option<Instant> = None;
    let mut reshape = false;
    let mut look = false;
    // The first state is held for the weather: until when, and whether it is held now.
    let mut settle: Option<Instant> = None;
    let mut waiting = false;
    let mut sent = Sent::default();
    let mut again: Option<Instant> = None;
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
        if look {
            look = false;
            // A whole state in the same pass reads the weather itself.
            if !reshape {
                let (zone, at) = (zone.borrow().clone(), now());
                // Reading the weather marks it seen, even before there is a state to follow.
                let current = weather.as_mut().and_then(|w| weather_now(&zone, at, w));
                if due.is_none() {
                    reshape = waiting && current.is_some();
                } else {
                    again = None;
                    // With no weather the device keeps what it has.
                    if let Some(current) = current {
                        let offer = sent.offer(current, at.as_second());
                        if let Some(forecast) = offer.send {
                            state.send_replace(shaped(&zone, at, Some(forecast)));
                            log::info!(
                                "weather sent: days {}, temperature {}",
                                if offer.days { "changed" } else { "same" },
                                if offer.degree { "changed" } else { "same" },
                            );
                        }
                        again = offer.again.map(|wait| {
                            log::debug!("weather: a change waits {} s", wait.as_secs());
                            Instant::now() + wait + MARGIN
                        });
                    }
                }
            }
        }
        if reshape {
            let (zone, at) = (zone.borrow().clone(), now());
            let current = weather.as_mut().and_then(|w| weather_now(&zone, at, w));
            // The first state waits for the weather, so a restart does not show the panel
            // without it first; Home Assistant has as long as it has to answer anything.
            let until = *settle.get_or_insert_with(|| Instant::now() + ANSWER_WITHIN);
            waiting =
                due.is_none() && weather.is_some() && current.is_none() && Instant::now() < until;
            if !waiting {
                sent.whole(current, at.as_second());
                state.send_replace(shaped(&zone, at, current));
                // The deadline moves only here: a change of `home` must not defer it.
                due = Some(Instant::now() + wait(&zone, at) + MARGIN);
                again = None;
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
            changed = changed(periods) => if changed.is_err() { return } else { look = true },
            changed = changed(states) => if changed.is_err() { return } else { look = true },
            () = sleep_until(again.unwrap_or_else(Instant::now)), if again.is_some() => look = true,
            () = sleep_until(settle.unwrap_or_else(Instant::now)), if waiting => reshape = true,
        }
    }
}

/// The forecast the home has now: none while the periods are none, and none until the
/// entity's state has arrived (after a reconnect they come separately, and a forecast without
/// a reading would cost a push and a dash). Marks both as seen.
fn weather_now(zone: &TimeZone, now: Timestamp, weather: &mut Weather) -> Option<Forecast> {
    let periods = weather.periods.borrow_and_update();
    let states = weather.states.borrow_and_update();
    let entity = states.get(&weather.entity)?;
    Some(shape::forecast(
        zone,
        now,
        periods.as_deref()?,
        Some(entity),
    ))
}

/// Resolves when `receiver` changes, never when there is none; an error when its sender is gone.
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

    // The weather: the home is New York, and the clock starts at 22:00 on the 8th.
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
    fn weather_of(state: &Encoded) -> Option<Forecast> {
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

    /// The task, started with `periods` and `states`, on a clock that runs with the paused time.
    async fn rig(periods: Option<Vec<Period>>, states: States) -> Rig {
        let (home_tx, home_rx) = watch::channel(new_york());
        let (zone_tx, _) = watch::channel(TimeZone::UTC);
        let (state_tx, state_rx) = watch::channel(None);
        let (periods_tx, periods_rx) = watch::channel(periods);
        let (states_tx, states_rx) = watch::channel(states);
        let (begun, start) = (Instant::now(), at(START));
        let weather = Weather {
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
        /// The forecast of the latest state; marks it seen.
        fn weather(&mut self) -> Option<Forecast> {
            weather_of(&self.state.borrow_and_update())
        }

        /// Whether a state was published since the last look.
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
            let weather = Weather {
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
    async fn no_forecast_sends_nothing_and_its_return_is_not_news() {
        let mut rig = rig(Some(periods()), states(7.4, 0)).await;
        let first = rig.weather();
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
        assert_eq!(rig.weather().unwrap().current.unwrap().degrees, 7);
        sleep(Duration::from_secs(60)).await;
        assert!(!rig.changed());
    }

    #[tokio::test(start_paused = true)]
    async fn the_first_state_goes_without_weather_when_none_comes() {
        let mut rig = rig(Some(periods()), States::default()).await;
        assert!(rig.state.borrow().is_none());
        sleep(ANSWER_WITHIN).await;
        assert!(rig.changed());
        assert_eq!(rig.weather(), None);
        // The weather that arrives later is sent whole.
        rig.states.send_replace(states(7.4, 0));
        sleep(Duration::from_secs(1)).await;
        assert!(rig.changed());
        assert!(rig.weather().is_some());
    }

    #[tokio::test(start_paused = true)]
    async fn midnight_moves_the_date_and_no_periods_leave_no_weather() {
        let mut rig = rig(Some(periods()), states(7.4, 0)).await;
        let before = rig.weather().unwrap();
        sleep(Duration::from_secs(2 * 3600 + 2)).await;
        assert!(rig.changed());
        let after = rig.weather().unwrap();
        assert_eq!(after.date.0, before.date.0 + 1);
        assert_eq!(after.days[0], before.days[1]);
        assert_eq!(after.days[1], before.days[2]);
        sleep(Duration::from_secs(60)).await;
        assert!(!rig.changed());
        // With no periods at the next midnight, that state has no weather.
        rig.periods.send_replace(None);
        sleep(Duration::from_secs(24 * 3600)).await;
        assert!(rig.changed());
        assert_eq!(rig.weather(), None);
    }

    #[tokio::test(start_paused = true)]
    async fn a_reading_goes_on_a_whole_degree_at_most_hourly() {
        let mut rig = rig(Some(periods()), states(7.4, 0)).await;
        let first = rig.weather().unwrap();
        // The same degree, a newer stamp.
        rig.states.send_replace(states(7.3, 600));
        sleep(Duration::from_secs(600)).await;
        assert!(!rig.changed());
        // Another degree, inside the hour.
        rig.states.send_replace(states(8.6, 1200));
        sleep(Duration::from_secs(50 * 60)).await;
        assert!(!rig.changed());
        sleep(Duration::from_secs(15 * 60)).await;
        assert!(rig.changed());
        let sent = rig.weather().unwrap();
        assert_eq!(sent.current.unwrap().degrees, 9);
        assert_eq!(sent.days, first.days);
        // Nothing follows before midnight.
        sleep(Duration::from_secs(30 * 60)).await;
        assert!(!rig.changed());
    }
}
