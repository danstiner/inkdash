//! The add-on's tasks, joined: Home Assistant (or a fixed home), the shaping and the device server.

use jiff::Timestamp;
use jiff::tz::TimeZone;
use protocol::Secret;
use tokio::net::TcpListener;
use tokio::sync::watch;

use crate::actions::Actions;
use crate::ha::calendar::Answers;
use crate::ha::states::States;
use crate::ha::{self, Home};
use crate::photo::MealieUrl;
use crate::server::{self, Timing};
use crate::update::Offering;
use crate::widgets::Widgets;
use crate::{cook, home, photo, shape};

/// Where the home's time zone comes from.
pub enum Source {
    HomeAssistant {
        url: String,
        token: Secret,
        /// What fills the screen's slots.
        widgets: Widgets,
        /// Where recipe pictures come from; without it there are none.
        mealie: Option<MealieUrl>,
    },
    /// No Home Assistant: the home stays as given, and the screen shows the clock if `widgets`
    /// has one. It has no weather or calendars to show.
    Fixed { home: Home, widgets: Widgets },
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
        Source::Fixed { home, .. } => home.clone(),
        Source::HomeAssistant { .. } => Home::default(),
    });
    let (zone_tx, zone_rx) = watch::channel(TimeZone::UTC);
    let (state_tx, state_rx) = watch::channel(None);
    let (periods_tx, periods_rx) = watch::channel(None);
    let (states_tx, states_rx) = watch::channel(States::default());
    let (answers_tx, answers_rx) = watch::channel(Answers::new());
    let (client, calls) = ha::call::channel();
    let widgets = match &source {
        Source::HomeAssistant { widgets, .. } => home::Sources {
            clock: widgets.clock,
            cook: widgets.cook,
            weather: widgets.weather.clone().map(|entity| home::WeatherSource {
                entity,
                periods: periods_rx,
                states: states_rx,
            }),
            calendars: (!widgets.calendars.is_empty()).then(|| home::CalendarSource {
                widgets: widgets.calendars.clone(),
                answers: answers_rx,
            }),
        },
        Source::Fixed { widgets, .. } => home::Sources {
            clock: widgets.clock,
            cook: widgets.cook,
            ..home::Sources::clock_only()
        },
    };
    let context_now = now.clone();
    // A fixed home has canned handlers; the link has no TLS yet.
    let (today_home, today_now) = (home_rx.clone(), now.clone());
    let actions = match &source {
        Source::Fixed { .. } => Actions::canned(false),
        Source::HomeAssistant {
            widgets, mealie, ..
        } if widgets.cook.is_some() => {
            let reads = cook::reads(Actions::new(false), client, move || {
                // Until Home Assistant gives the zone there is no date to plan for.
                let name = today_home.borrow().time_zone.clone()?;
                let zone = TimeZone::get(&name).ok()?;
                Some(shape::date_at(&zone, today_now()))
            });
            match mealie {
                Some(url) => photo::reads(reads, url.clone()),
                None => reads,
            }
        }
        Source::HomeAssistant { .. } => Actions::new(false),
    };
    let serving = server::serve_actions(
        listener,
        move |_, given| server::token_matches(&token, given),
        state_rx,
        move || shape::context(&zone_rx.borrow(), context_now()),
        timing,
        offering,
        actions,
    );
    let wall = now.clone();
    let shaping = home::run(home_rx, zone_tx, state_tx, widgets, now);
    let client = async {
        match source {
            Source::HomeAssistant {
                url,
                token,
                widgets,
                ..
            } => {
                let weather = widgets.weather.clone().map(|entity| ha::Weather {
                    entity,
                    out: periods_tx,
                    retry_first: ha::session::FORECAST_RETRY_FIRST,
                });
                let followed = widgets.calendar_entities();
                let calendars = (!followed.is_empty()).then(|| ha::Calendars {
                    entities: followed,
                    out: answers_tx,
                    retry_first: ha::session::CALENDAR_RETRY_FIRST,
                    wall: Box::new(wall),
                });
                let ended = ha::run(
                    &url,
                    token,
                    home_tx,
                    states_tx,
                    Vec::new(),
                    weather,
                    calendars,
                    Some(calls),
                )
                .await;
                format!("the Home Assistant client ended: {ended:?}")
            }
            // The sender stays, so the fixed home stays the home.
            Source::Fixed { .. } => std::future::pending().await,
        }
    };
    tokio::select! {
        ended = client => ended,
        // The server never ends.
        never = serving => match never {},
        () = shaping => "the shaping ended".into(),
    }
}
