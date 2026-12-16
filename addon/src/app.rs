//! The add-on's tasks, joined: Home Assistant (or a fixed home), the shaping and the device server.

use jiff::Timestamp;
use jiff::tz::TimeZone;
use protocol::Secret;
use tokio::net::TcpListener;
use tokio::sync::watch;

use crate::ha::states::{EntityId, States};
use crate::ha::{self, Home};
use crate::server::{self, Timing};
use crate::update::Offering;
use crate::{home, shape};

/// Where the home's time zone comes from.
pub enum Source {
    HomeAssistant {
        url: String,
        token: Secret,
        /// The weather entity whose forecast the screen shows; none for no weather.
        weather_entity: Option<EntityId>,
    },
    /// No Home Assistant: the home stays as given.
    Fixed(Home),
}

pub struct Parts<N> {
    pub listener: TcpListener,
    /// What a device must present.
    pub token: Secret,
    pub home: Source,
    /// The wall clock.
    pub now: N,
    /// Seconds added to the time every context is made for, so a device's clock and zone offset
    /// move together. The home's dates, the weather and the day labels stay on the real clock:
    /// with a negative skew the device shows the new day's date while its clock is still before
    /// midnight, and past a day either way its dates and clock disagree.
    pub clock_skew_s: i64,
    pub timing: Timing,
    /// The images to offer, if any.
    pub offering: Option<Offering>,
}

/// Runs until a task ends, and says which.
pub async fn run<N>(parts: Parts<N>) -> String
where
    N: Fn() -> Timestamp + Clone + Send + Sync + 'static,
{
    let Parts {
        listener,
        token,
        home: source,
        now,
        clock_skew_s,
        timing,
        offering,
    } = parts;
    let (home_tx, home_rx) = watch::channel(match &source {
        Source::Fixed(home) => home.clone(),
        Source::HomeAssistant { .. } => Home::default(),
    });
    let (zone_tx, zone_rx) = watch::channel(TimeZone::UTC);
    let (state_tx, state_rx) = watch::channel(None);
    let (periods_tx, periods_rx) = watch::channel(None);
    let (states_tx, states_rx) = watch::channel(States::default());
    let weather_source = match &source {
        Source::HomeAssistant {
            weather_entity: Some(entity),
            ..
        } => Some(home::WeatherSource {
            entity: entity.clone(),
            periods: periods_rx,
            states: states_rx,
        }),
        _ => None,
    };
    let context_now = now.clone();
    let serving = server::serve(
        listener,
        move |_, given| server::token_matches(&token, given),
        state_rx,
        move || shape::skewed_context(&zone_rx.borrow(), context_now(), clock_skew_s),
        timing,
        offering,
    );
    let shaping = home::run(home_rx, zone_tx, state_tx, weather_source, now);
    let client = async {
        match source {
            Source::HomeAssistant {
                url,
                token,
                weather_entity,
            } => {
                let weather = weather_entity.map(|entity| ha::Weather {
                    entity,
                    out: periods_tx,
                    retry_first: ha::session::FORECAST_RETRY_FIRST,
                });
                let ended = ha::run(&url, token, home_tx, states_tx, Vec::new(), weather).await;
                format!("the Home Assistant client ended: {ended:?}")
            }
            // The sender stays, so the fixed home stays the home.
            Source::Fixed(_) => std::future::pending().await,
        }
    };
    tokio::select! {
        ended = client => ended,
        // The server never ends.
        never = serving => match never {},
        () = shaping => "the shaping ended".into(),
    }
}
