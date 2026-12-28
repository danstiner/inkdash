//! The fake Home Assistant, the add-on's tasks and a device's link client, in one process.
//!
//! The client reads in real time on its own thread; waiting on it in `spawn_blocking` keeps
//! the paused clock from running ahead.

mod fake_ha;
mod fixtures;

use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use addon::app::{self, Parts, Source};
use addon::ha::Home;
use addon::server::Timing;
use addon::weather::PageSources;
use addon::weather::flags::FlagOption;
use addon::weather::readings::ReadingOption;
use addon::widgets::Widgets;
use fake_ha::{Behaviour::Serve, Fake};
use jiff::Timestamp;
use link::{Change, Link};
use protocol::weather::{Condition, Day, Forecast, Reading};
use protocol::{Date, Secret, UtcSeconds, Widget, overview};
use tokio::net::TcpListener;
use tokio::time::{Instant, advance, pause};

const TOKEN: &str = "invented-token-0123456789abcdef0123456789";
// Long enough that the paused clock's jumps never close the connection.
const TIMING: Timing = Timing {
    heartbeat_every: Duration::from_secs(3600),
    quiet_limit: Duration::from_secs(30 * 24 * 3600),
    upgrade_within: Duration::from_secs(10),
};
/// Still the 8th in New York; its midnight is two hours on.
const START: &str = "2025-12-09T03:00:00Z";
const REAL_WAIT: Duration = Duration::from_secs(10);
const QUIET: Duration = Duration::from_millis(300);

struct Rig {
    fake: Fake,
    /// The date the clock calls today, as each state arrives.
    dates: Arc<Mutex<Receiver<String>>>,
    /// The forecast in each state's Top 2, or none, as each state arrives.
    forecasts: Arc<Mutex<Receiver<Option<Forecast<'static>>>>>,
    /// The weather page in each state, in its bytes, or none, as each state arrives.
    pages: Arc<Mutex<Receiver<Option<Vec<u8>>>>>,
    /// Set to make the device ask for a refresh.
    refresh: &'static AtomicBool,
}

/// The paused clock, from `start`.
fn clock(start: &str) -> impl Fn() -> Timestamp + Clone + Send + Sync + 'static {
    let begun = Instant::now();
    let start: Timestamp = start.parse().unwrap();
    move || start + begun.elapsed()
}

/// Runs the add-on as `main` does, and a client that dials it.
async fn run_with(source: impl FnOnce(&Fake) -> Source, fake: Fake, start: &str) -> Rig {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let home = source(&fake);
    tokio::spawn(app::run(Parts {
        listener,
        token: Secret::new(TOKEN),
        home,
        now: clock(start),
        timing: TIMING,
        offering: None,
    }));
    let refresh: &'static AtomicBool = Box::leak(Box::default());
    let (dates, forecasts, pages) = dial(addr, refresh);
    Rig {
        fake,
        dates,
        forecasts,
        pages,
        refresh,
    }
}

async fn start(zone: &str) -> Rig {
    start_at(zone, START, None).await
}

/// Starts the add-on with its clock at `at`, and with the weather entity if one is given.
async fn start_at(zone: &str, at: &str, weather_entity: Option<&str>) -> Rig {
    let fake = Fake::start(vec![Serve]).await;
    fake.set_time_zone(zone);
    fake.set_entities("weather-added");
    run_with(
        |fake| Source::HomeAssistant {
            url: fake.url.clone(),
            token: Secret::new("invented-supervisor"),
            widgets: Widgets {
                weather: weather_entity.map(Into::into),
                ..Widgets::default()
            },
            weather_page: PageSources {
                alerts: Some("sensor.example_alerts".into()),
                readings: vec![ReadingOption {
                    entity: "weather.example".into(),
                    attribute: Some("humidity".into()),
                    label: "Humidity".into(),
                    unit: Some("%".into()),
                }],
                flags: vec![FlagOption {
                    label: "Alerts".into(),
                    threshold: 1,
                    days: vec!["sensor.example_alerts".into()],
                }],
            },
        },
        fake,
        at,
    )
    .await
}

type Dates = Arc<Mutex<Receiver<String>>>;
type Forecasts = Arc<Mutex<Receiver<Option<Forecast<'static>>>>>;
type Pages = Arc<Mutex<Receiver<Option<Vec<u8>>>>>;

/// A device on its own thread; each new state's date, forecast and page go to the receivers.
fn dial(addr: SocketAddr, refresh: &'static AtomicBool) -> (Dates, Forecasts, Pages) {
    let (tx, rx) = channel();
    let (forecast_tx, forecast_rx) = channel();
    let (page_tx, page_rx) = channel();
    std::thread::spawn(move || {
        let settings = link::Settings {
            host: addr.ip().to_string(),
            port: addr.port(),
            token: Secret::new(TOKEN),
            pin: None,
            device: "test".into(),
            firmware: "0.0.0".into(),
        };
        let timing = link::Timing::default();
        let stream = link::plain(&settings, &timing).unwrap();
        let mut sink = |change: Change, link: &Link| {
            if change != Change::State {
                return;
            }
            let state = link.state().unwrap();
            let (mut forecast, mut page) = (None, None);
            for slot in state.slots.iter() {
                match slot.widget {
                    Widget::Clock(clock) => {
                        let _ = tx.send(clock.today.date.to_string());
                    }
                    // The page goes apart: it borrows the link's bytes.
                    Widget::Weather(f) if slot.id == overview::TOP_2 => {
                        page = f.page.map(|page| minicbor::to_vec(page).unwrap());
                        forecast = Some(Forecast {
                            date: f.date,
                            days: f.days,
                            current: f.current,
                            page: None,
                        })
                    }
                    _ => {}
                }
            }
            let _ = forecast_tx.send(forecast);
            let _ = page_tx.send(page);
        };
        link::session(
            stream,
            &settings,
            &timing,
            None,
            &mut || None,
            &mut link::Idle,
            &mut link::Feed::off(),
            &mut Link::new(8 * 1024).with_refresh(refresh),
            &mut sink,
        );
    });
    (
        Arc::new(Mutex::new(rx)),
        Arc::new(Mutex::new(forecast_rx)),
        Arc::new(Mutex::new(page_rx)),
    )
}

impl Rig {
    async fn next(&self, wait: Duration) -> Option<String> {
        let dates = self.dates.clone();
        tokio::task::spawn_blocking(move || dates.lock().unwrap().recv_timeout(wait).ok())
            .await
            .unwrap()
    }

    /// The forecast in the next state. None when no state arrives within `wait`; `Some(None)`
    /// when the state has no weather.
    async fn next_forecast(&self, wait: Duration) -> Option<Option<Forecast<'static>>> {
        let forecasts = self.forecasts.clone();
        tokio::task::spawn_blocking(move || forecasts.lock().unwrap().recv_timeout(wait).ok())
            .await
            .unwrap()
    }

    /// The page in the next state, as `next_forecast` gives the forecast.
    async fn next_page(&self, wait: Duration) -> Option<Option<Vec<u8>>> {
        let pages = self.pages.clone();
        tokio::task::spawn_blocking(move || pages.lock().unwrap().recv_timeout(wait).ok())
            .await
            .unwrap()
    }

    /// Waits for the first state that has a forecast, and returns that forecast.
    async fn first_forecast(&self) -> Forecast<'static> {
        loop {
            match self.next_forecast(REAL_WAIT).await {
                Some(Some(forecast)) => return forecast,
                Some(None) => {}
                None => panic!("no state carried a forecast"),
            }
        }
    }
}

#[tokio::test]
async fn midnight_sends_the_next_day_once() {
    let rig = start("America/New_York").await;
    assert_eq!(rig.next(REAL_WAIT).await.as_deref(), Some("8 December"));
    pause();
    advance(Duration::from_secs(2 * 3600 + 2)).await;
    assert_eq!(rig.next(REAL_WAIT).await.as_deref(), Some("9 December"));
    assert_eq!(rig.next(QUIET).await, None);
    advance(Duration::from_secs(120)).await;
    assert_eq!(rig.next(QUIET).await, None);
    // The next midnight is a day on.
    advance(Duration::from_secs(23 * 3600)).await;
    assert_eq!(rig.next(QUIET).await, None);
}

#[tokio::test]
async fn a_new_time_zone_sends_a_new_state() {
    let rig = start("America/New_York").await;
    assert_eq!(rig.next(REAL_WAIT).await.as_deref(), Some("8 December"));
    // Already the 9th in Kolkata.
    rig.fake.set_time_zone("Asia/Kolkata");
    rig.fake.push_config_change();
    assert_eq!(rig.next(REAL_WAIT).await.as_deref(), Some("9 December"));
}

#[tokio::test]
async fn an_unknown_time_zone_sends_nothing() {
    let rig = start("Not/A_Zone").await;
    // The config was asked for: auth, subscription and config.
    while rig.fake.seen.lock().unwrap().len() < 3 {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(rig.next(QUIET).await, None);
    // The tasks are alive: a zone the database knows is then shaped.
    rig.fake.set_time_zone("America/New_York");
    rig.fake.push_config_change();
    assert_eq!(rig.next(REAL_WAIT).await.as_deref(), Some("8 December"));
}

#[tokio::test]
async fn a_home_change_mid_wait_does_not_move_midnight() {
    let rig = start("America/New_York").await;
    assert_eq!(rig.next(REAL_WAIT).await.as_deref(), Some("8 December"));
    pause();
    advance(Duration::from_secs(3600)).await;
    // The same zone again: Home changes, the day does not.
    rig.fake.push_config_change();
    assert_eq!(rig.next(QUIET).await, None);
    advance(Duration::from_secs(3600 + 2)).await;
    assert_eq!(rig.next(REAL_WAIT).await.as_deref(), Some("9 December"));
}

#[tokio::test]
async fn a_fixed_home_needs_no_home_assistant() {
    let fake = Fake::start(vec![Serve]).await;
    let rig = run_with(
        |_| Source::Fixed {
            home: Home {
                connected: true,
                time_zone: Some("Asia/Kolkata".into()),
            },
            widgets: Widgets::default(),
        },
        fake,
        START,
    )
    .await;
    assert_eq!(rig.next(REAL_WAIT).await.as_deref(), Some("9 December"));
    assert!(rig.fake.seen.lock().unwrap().is_empty());
}

const WEATHER_START: &str = "2026-12-12T15:00:00Z";

/// The days the device receives for the fake's default forecast when the clock starts at
/// `WEATHER_START`.
fn first_days() -> [Day; 4] {
    let day = |condition, high, low| Day {
        condition,
        high,
        low,
    };
    [
        day(Some(Condition::PartlyCloudy), Some(7), Some(1)),
        day(None, Some(6), None),
        Day::EMPTY,
        Day::EMPTY,
    ]
}

async fn start_with_weather() -> Rig {
    start_at("America/New_York", WEATHER_START, Some("weather.example")).await
}

#[tokio::test]
async fn the_forecast_reaches_a_device_in_top_2() {
    let rig = start_with_weather().await;
    let forecast = rig.first_forecast().await;
    assert_eq!(forecast.date, Date(20799));
    assert_eq!(forecast.days, first_days());
    assert_eq!(
        forecast.current,
        Some(Reading {
            degrees: 7,
            observed: UtcSeconds(1797086400)
        })
    );
}

#[tokio::test]
async fn the_page_comes_with_the_first_forecast_and_again_when_asked_for_and_changed() {
    let rig = start_with_weather().await;
    let first = rig.next_page(REAL_WAIT).await.unwrap().expect("no page");
    let page = minicbor::decode::<protocol::weather::page::Page>(&first).unwrap();
    // 15:00 UTC, the hour in progress; the fixture starts an hour before it.
    assert_eq!(page.first_hour, UtcSeconds(1_797_087_600));
    assert_eq!(
        page.degrees.iter().collect::<Vec<_>>(),
        [4, 5, 6, 3, 4, 5, 6]
    );
    let readings: Vec<_> = page.readings.iter().map(|r| (r.label, r.value)).collect();
    assert_eq!(readings, [("Humidity", "61%")]);
    rig.refresh.store(true, Ordering::Relaxed);
    assert_eq!(rig.next_page(QUIET * 3).await, None);
    // A changed forecast waits until a device asks.
    rig.fake.push_hours("forecast_hourly_changed");
    assert_eq!(rig.next_page(QUIET).await, None);
    rig.refresh.store(true, Ordering::Relaxed);
    let next = rig.next_page(REAL_WAIT).await.unwrap().expect("no page");
    let page = minicbor::decode::<protocol::weather::page::Page>(&next).unwrap();
    assert!(
        page.steps
            .iter()
            .all(|step| step.snow && step.height == 163)
    );
}

#[tokio::test]
async fn a_new_alert_and_flag_are_sent_when_a_device_asks() {
    let rig = start_with_weather().await;
    rig.next_page(REAL_WAIT).await.unwrap().expect("no page");
    let subscribed = rig.fake.seen.lock().unwrap().iter().any(|m| {
        m["type"] == "subscribe_entities"
            && m["entity_ids"]
                .as_array()
                .unwrap()
                .contains(&"sensor.example_alerts".into())
    });
    assert!(subscribed);
    rig.fake.push_entities("alerts-added");
    assert_eq!(rig.next_page(QUIET).await, None);
    rig.refresh.store(true, Ordering::Relaxed);
    let next = rig.next_page(REAL_WAIT).await.unwrap().expect("no page");
    let page = minicbor::decode::<protocol::weather::page::Page>(&next).unwrap();
    let names: Vec<_> = page.alerts.iter().map(|a| (a.name, a.text)).collect();
    assert_eq!(names, [("Invented Watch", "Something may happen.")]);
    // The sensor's state is how many there are, which is a flag's figure here.
    assert_eq!(page.days[0].flags, ["Alerts 1", ""]);
}

#[tokio::test]
async fn a_lost_forecast_and_its_return_send_nothing() {
    let rig = start_with_weather().await;
    rig.first_forecast().await;
    // No other state follows the one with the first forecast.
    assert_eq!(rig.next_forecast(QUIET).await, None);
    rig.fake.push_forecast("forecast_null");
    assert_eq!(rig.next_forecast(QUIET).await, None);
    // The hourly check finds no forecast, and the device keeps what it has.
    pause();
    advance(Duration::from_secs(3600 + 2)).await;
    assert_eq!(rig.next_forecast(QUIET).await, None);
    rig.fake.push_forecast("forecast_twice_daily");
    assert_eq!(rig.next_forecast(QUIET).await, None);
}

#[tokio::test]
async fn a_changed_whole_degree_is_sent_at_the_hourly_check() {
    let rig = start_with_weather().await;
    let first = rig.first_forecast().await;
    assert_eq!(rig.next_forecast(QUIET).await, None);
    pause();
    rig.fake.push_entities("weather-same-degree");
    assert_eq!(rig.next_forecast(QUIET).await, None);
    rig.fake.push_entities("weather-warmer");
    assert_eq!(rig.next_forecast(QUIET).await, None);
    advance(Duration::from_secs(3600 + 2)).await;
    let sent = rig.next_forecast(REAL_WAIT).await.unwrap().unwrap();
    assert_eq!(
        sent.current,
        Some(Reading {
            degrees: 9,
            observed: UtcSeconds(1797090600)
        })
    );
    assert_eq!(sent.days, first.days);
    assert_eq!(rig.next_forecast(QUIET).await, None);
}

/// Minutes after `WEATHER_START` as an RFC 3339 time.
fn minutes_after_start(minutes: i64) -> String {
    let start: Timestamp = WEATHER_START.parse().unwrap();
    (start + jiff::SignedDuration::from_mins(minutes)).to_string()
}

/// Moves the clock on by `minutes`, and lets the add-on and the fake answer in real time.
async fn pass(minutes: u64) {
    advance(Duration::from_secs(minutes * 60)).await;
}

#[tokio::test]
async fn a_temperature_stays_current_while_the_integration_keeps_reporting() {
    let rig = start_with_weather().await;
    let first = rig.first_forecast().await;
    assert_eq!(first.current.unwrap().degrees, 7);
    assert_eq!(rig.next_forecast(QUIET).await, None);
    pause();
    // The state last changed at 14:40 and never does again. The integration reports every
    // 31 minutes for three and a half hours: far past the two hours the state's own date allows.
    let mut elapsed = 0;
    for _ in 0..7 {
        elapsed += 31;
        rig.fake.set_reported(&minutes_after_start(elapsed - 1));
        pass(31).await;
        assert_eq!(rig.next_forecast(QUIET).await, None, "at {elapsed} min");
    }
    // The reports stop. A check sends no temperature once the last report is over two hours
    // old, and not before.
    let reported = elapsed - 1;
    let sent = loop {
        elapsed += 31;
        pass(31).await;
        if let Some(sent) = rig.next_forecast(QUIET).await {
            break sent.unwrap();
        }
        assert!(elapsed < reported + 120 + 60, "no state at {elapsed} min");
    };
    assert_eq!(sent.current, None);
    assert!(
        elapsed - reported > 120,
        "sent at {elapsed} min, reported at {reported}"
    );
    assert_eq!(sent.days, first.days);
    // The report time came from the template, never from the states, whose cached answer
    // would keep the first time.
    let seen = rig.fake.seen_types();
    assert!(seen.contains(&"render_template".into()), "{seen:?}");
    assert!(!seen.contains(&"get_states".into()), "{seen:?}");
}

/// Starts the add-on at 17:40 UTC, with Home Assistant answering as it does: the entity
/// first, its last update three hours old at 14:40, and the template's value after it, and
/// after the fixture `before_value` if one is given.
async fn start_after_a_restart(before_value: Option<&str>) -> Rig {
    let fake = Fake::start(vec![Serve]).await;
    fake.set_time_zone("America/New_York");
    fake.set_entities("weather-added");
    fake.render_templates_late(true);
    fake.set_reported("2026-12-12T17:30:00+00:00");
    if let Some(name) = before_value {
        fake.send_before_template_values(name);
    }
    run_with(
        |fake| Source::HomeAssistant {
            url: fake.url.clone(),
            token: Secret::new("invented-supervisor"),
            widgets: Widgets {
                weather: Some("weather.example".into()),
                ..Widgets::default()
            },
            weather_page: PageSources::default(),
        },
        fake,
        "2026-12-12T17:40:00Z",
    )
    .await
}

#[tokio::test]
async fn the_first_state_after_a_restart_has_the_temperature() {
    let rig = start_after_a_restart(None).await;
    let first = rig.next_forecast(REAL_WAIT).await.unwrap().unwrap();
    assert_eq!(
        first.current,
        Some(Reading {
            degrees: 7,
            observed: UtcSeconds(1797096600)
        })
    );
    assert_eq!(rig.next_forecast(QUIET).await, None);
}

#[tokio::test]
async fn a_warning_before_the_value_does_not_end_the_report_read() {
    let rig = start_after_a_restart(Some("template_warning")).await;
    let first = rig.next_forecast(REAL_WAIT).await.unwrap().unwrap();
    assert_eq!(first.current.unwrap().degrees, 7);
}

#[tokio::test]
async fn a_temperature_with_no_report_goes_stale_by_its_last_update() {
    // Home Assistant gives no `last_reported`, as before 2024.3: the entity's last update, at
    // 14:40, dates the reading, and it is gone at the first check after 16:40.
    let rig = start_with_weather().await;
    rig.first_forecast().await;
    assert_eq!(rig.next_forecast(QUIET).await, None);
    pause();
    pass(61).await;
    assert_eq!(rig.next_forecast(QUIET).await, None);
    pass(62).await;
    let sent = rig.next_forecast(REAL_WAIT).await.unwrap().unwrap();
    assert_eq!(sent.current, None);
}

#[tokio::test]
async fn without_a_weather_entity_nothing_is_subscribed_and_no_weather_is_sent() {
    let rig = start("America/New_York").await;
    assert_eq!(rig.next(REAL_WAIT).await.as_deref(), Some("8 December"));
    assert_eq!(rig.next_forecast(REAL_WAIT).await, Some(None));
    let seen = rig.fake.seen_types();
    assert!(!seen.contains(&"subscribe_entities".into()), "{seen:?}");
    assert!(
        !seen.contains(&"weather/subscribe_forecast".into()),
        "{seen:?}"
    );
    assert!(!seen.contains(&"get_states".into()), "{seen:?}");
}
