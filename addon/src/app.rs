//! The add-on's tasks, joined: Home Assistant (or a fixed home), the shaping and the device server.

use std::path::PathBuf;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use protocol::Secret;
use tokio::net::TcpListener;
use tokio::sync::watch;

use crate::capture::Captures;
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
    pub timing: Timing,
    /// The images to offer, if any.
    pub offering: Option<Offering>,
    /// Where capture requests are found and captures are saved; none for no captures.
    pub captures: Option<PathBuf>,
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
        timing,
        offering,
        captures,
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
    let captures = captures.map(Captures::new);
    let watching = {
        let captures = captures.clone();
        async move {
            match captures {
                Some(captures) => captures.watch().await,
                None => std::future::pending().await,
            }
        }
    };
    let serving = server::serve(
        listener,
        move |_, given| server::token_matches(&token, given),
        state_rx,
        move || shape::context(&zone_rx.borrow(), context_now()),
        timing,
        offering,
        captures,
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
        never = watching => match never {},
        () = shaping => "the shaping ended".into(),
    }
}
