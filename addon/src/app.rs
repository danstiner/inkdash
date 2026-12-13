//! The add-on's tasks, joined: Home Assistant (or a fixed home), the shaping and the device server.

use jiff::Timestamp;
use jiff::tz::TimeZone;
use protocol::Secret;
use tokio::net::TcpListener;
use tokio::sync::watch;

use crate::ha::{self, Home};
use crate::server::{self, Timing};
use crate::update::Offering;
use crate::{home, shape};

/// Where the home's time zone comes from.
pub enum Source {
    HomeAssistant {
        url: String,
        token: Secret,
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
    } = parts;
    let (home_tx, home_rx) = watch::channel(match &source {
        Source::Fixed(home) => home.clone(),
        Source::HomeAssistant { .. } => Home::default(),
    });
    let (zone_tx, zone_rx) = watch::channel(TimeZone::UTC);
    let (state_tx, state_rx) = watch::channel(None);
    let context_now = now.clone();
    let serving = server::serve(
        listener,
        move |_, given| server::token_matches(&token, given),
        state_rx,
        move || shape::context(&zone_rx.borrow(), context_now()),
        timing,
        offering,
    );
    let shaping = home::run(home_rx, zone_tx, state_tx, now);
    let client = async {
        match source {
            Source::HomeAssistant { url, token } => {
                let (states, _entities) = watch::channel(ha::states::States::default());
                // No entity is wanted yet, so there is no subscription.
                let ended = ha::run(&url, token, home_tx, states, Vec::new(), None).await;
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
