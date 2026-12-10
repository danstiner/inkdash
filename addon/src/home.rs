//! Home Assistant's time zone, shaped into the state the device is sent.

use std::time::Duration;

use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};
use protocol::ToDevice;
use tokio::sync::watch;
use tokio::time::{Instant, sleep_until};

use crate::ha::Home;
use crate::server::Encoded;
use crate::shape::{self, ClockLabels};

/// The least wait between states. A zone that falls back across midnight can have its next
/// change at or before `now`; waiting for that instant would loop.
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

fn shaped(zone: &TimeZone, now: Timestamp) -> Encoded {
    let labels = ClockLabels::at(zone, now);
    let state = shape::state(shape::context(zone, now), labels.clock());
    Some(protocol::encode(&ToDevice::State(state)).into())
}

/// Shapes a state when the time zone is first known, when it changes and when the home's
/// day or offset changes, until `home`'s sender is dropped.
///
/// `zone` follows the home's zone, for the heartbeats' context. A name the database does not
/// know is logged once and changes neither it nor the state. While Home Assistant is away
/// the last state stands.
pub async fn run(
    mut home: watch::Receiver<Home>,
    zone: watch::Sender<TimeZone>,
    state: watch::Sender<Encoded>,
    now: impl Fn() -> Timestamp,
) {
    let mut seen: Option<String> = None;
    let mut due: Option<Instant> = None;
    let mut reshape = false;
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
                    Err(_) => log::warn!("Home Assistant's time zone is not in the tz database"),
                }
            }
        }
        if reshape {
            let (zone, at) = (zone.borrow().clone(), now());
            state.send_replace(shaped(&zone, at));
            // The deadline moves only here: a change of `home` must not defer it.
            due = Some(Instant::now() + wait(&zone, at) + MARGIN);
            reshape = false;
        }
        tokio::select! {
            changed = home.changed() => if changed.is_err() { return },
            () = sleep_until(due.unwrap_or_else(Instant::now)), if due.is_some() => reshape = true,
        }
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
        let task = tokio::spawn(run(home_rx, zone_tx, state_tx, || {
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
}
