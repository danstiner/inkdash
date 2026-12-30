//! The add-on's tasks, joined: Home Assistant (or a fixed home), the shaping and the device server.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use protocol::Secret;
use tokio::net::TcpListener;
use tokio::sync::{Notify, watch};

use crate::ha::calendar::Answers;
use crate::ha::states::{EntityId, States};
use crate::ha::{self, Home};
use crate::server::{self, Server, Timing};
use crate::update::Offering;
use crate::weather::figures::FigureOption;
use crate::weather::flags::FlagOption;
use crate::widgets::Widgets;
use crate::{home, noaa, requests, shape, showcase, timers};

/// Where the home's time zone comes from.
pub enum Source {
    HomeAssistant {
        url: String,
        token: Secret,
        /// What fills the screen's slots.
        widgets: Widgets,
        /// The timer list the timers are, if they are not the add-on's own.
        timer_list: Option<EntityId>,
        /// The figures the weather page shows beside the weather now.
        weather_figures: Vec<FigureOption>,
        /// What the weather page flags a day for.
        weather_flags: Vec<FlagOption>,
        /// The sensor of the alerts the weather page shows.
        weather_alerts: Option<EntityId>,
        /// The NOAA station of the weather page's rain and snow amounts.
        weather_noaa_station: Option<String>,
    },
    /// No Home Assistant: the home stays as given, and the screen shows the clock if `widgets`
    /// has one. It has no weather, calendars or to-do list to show, and its cookbook is a sample.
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
    /// What the showcase's books are asked with; without it a showcase stays empty.
    pub hardcover_token: Option<Secret>,
    /// The folder for what outlasts a restart.
    pub data: PathBuf,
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
        hardcover_token,
        data,
    } = parts;
    let (home_tx, home_rx) = watch::channel(match &source {
        Source::Fixed { home, .. } => home.clone(),
        Source::HomeAssistant { .. } => Home::default(),
    });
    let (zone_tx, zone_rx) = watch::channel(TimeZone::UTC);
    let (state_tx, state_rx) = watch::channel(None);
    let (periods_tx, periods_rx) = watch::channel(None);
    let (hours_tx, hours_rx) = watch::channel(None);
    let (states_tx, states_rx) = watch::channel(States::default());
    let (answers_tx, answers_rx) = watch::channel(Answers::new());
    let (items_tx, items_rx) = watch::channel(None);
    let timer_states = states_rx.clone();
    let todo_writes = match &source {
        Source::HomeAssistant { widgets, .. } => {
            widgets.todo.as_ref().map(|todo| requests::TodoWrites {
                entity: todo.entity.clone(),
                items: items_rx.clone(),
                state: state_rx.clone(),
            })
        }
        Source::Fixed { .. } => None,
    };
    let (pick_tx, pick_rx) = watch::channel(None);
    let pictures = pick_rx.clone();
    let showcase = match &source {
        Source::HomeAssistant { widgets, .. } | Source::Fixed { widgets, .. } => widgets.showcase,
    }
    .map(|slot| home::ShowcaseSource {
        slot,
        pick: pick_rx,
    });
    let hardcover_token = hardcover_token.filter(|_| showcase.is_some());
    let (pick_zone, pick_now) = (zone_rx.clone(), now.clone());
    let picking = async {
        match hardcover_token {
            Some(token) => {
                let pick = move || showcase::pick(&token);
                showcase::follow(pick, pick_zone, pick_now, pick_tx).await
            }
            None => std::future::pending().await,
        }
    };
    // Without a weather widget nothing opens its page, so nothing is fetched for it.
    let station = match &source {
        Source::HomeAssistant {
            widgets,
            weather_noaa_station,
            ..
        } => weather_noaa_station
            .clone()
            .filter(|_| widgets.weather.is_some()),
        Source::Fixed { .. } => None,
    };
    let (amounts_tx, amounts_rx) = watch::channel(Vec::new());
    let amounts_now = now.clone();
    let amounts = async {
        match station {
            Some(station) => {
                noaa::follow(station, data.join("noaa.json"), amounts_now, amounts_tx).await
            }
            None => std::future::pending().await,
        }
    };
    let page = match &source {
        Source::HomeAssistant {
            widgets,
            weather_figures,
            weather_flags,
            weather_alerts,
            ..
        } => widgets.weather.clone().map(|entity| requests::PageSource {
            entity,
            hours: hours_rx,
            periods: periods_rx.clone(),
            states: states_rx.clone(),
            zone: zone_rx.clone(),
            now: now.clone(),
            figures: weather_figures.clone(),
            flags: weather_flags.clone(),
            alerts: weather_alerts.clone(),
            amounts: amounts_rx,
        }),
        Source::Fixed { .. } => None,
    };
    let widgets = match &source {
        Source::HomeAssistant { widgets, .. } => home::Sources {
            clock: widgets.clock,
            weather: widgets.weather.clone().map(|entity| home::WeatherSource {
                entity,
                periods: periods_rx,
                states: states_rx,
            }),
            calendars: (!widgets.calendars.is_empty()).then(|| home::CalendarSource {
                widgets: widgets.calendars.clone(),
                answers: answers_rx,
            }),
            fixed: widgets.fixed.clone(),
            todo: widgets.todo.as_ref().map(|todo| home::TodoSource {
                slot: todo.slot,
                items: items_rx,
            }),
            showcase,
        },
        Source::Fixed { widgets, .. } => home::Sources {
            clock: widgets.clock,
            fixed: widgets.fixed.clone(),
            showcase,
            ..home::Sources::clock_only()
        },
    };
    let refresh = Arc::new(Notify::new());
    let context_now = now.clone();
    let mut server = Server::new(
        move |_, given| server::token_matches(&token, given),
        state_rx,
        move || shape::context(&zone_rx.borrow(), context_now()),
        timing,
    )
    .refresh(refresh.clone());
    if let Some(offering) = offering {
        server = server.offering(offering);
    }
    let (calls_tx, calls) = ha::call::channel();
    let timer_list = match &source {
        Source::HomeAssistant { timer_list, .. } => timer_list.clone(),
        Source::Fixed { .. } => None,
    };
    let list_now = now.clone();
    let following = timer_list.clone().map(|entity| {
        let list = timers::Remote {
            client: calls_tx.clone(),
            entity,
            reread: Arc::default(),
        };
        let held = server.timer_list(list.clone());
        timers::follow(list, timer_states, held, list_now)
    });
    let following = async {
        match following {
            Some(following) => following.await,
            None => std::future::pending().await,
        }
    };
    let handler = match source {
        Source::Fixed { .. } => requests::sample(),
        Source::HomeAssistant { .. } => requests::home_assistant(calls_tx, todo_writes),
    };
    let mut handler = requests::with_picture(handler, pictures);
    if let Some(page) = page {
        handler = requests::with_weather_page(handler, page);
    }
    server = server.requests(handler);
    let serving = server::serve(listener, server);
    let wall = now.clone();
    let shaping = home::run(home_rx, zone_tx, state_tx, widgets, now);
    let client = async {
        match source {
            Source::HomeAssistant {
                url,
                token,
                widgets,
                weather_figures,
                weather_flags,
                weather_alerts,
                ..
            } => {
                // Without a weather widget nothing opens its page, so nothing needs its entities.
                let figures = weather_figures.iter().map(|f| &f.entity);
                let figures = figures.chain(weather_flags.iter().map(|f| &f.entity));
                let figures = figures.chain(&weather_alerts);
                let figures = figures.filter(|_| widgets.weather.is_some());
                let figures: BTreeSet<EntityId> = figures.cloned().collect();
                let weather = widgets.weather.clone().map(|entity| ha::Weather {
                    entity,
                    out: periods_tx,
                    hours: hours_tx,
                    retry_first: ha::session::FORECAST_RETRY_FIRST,
                });
                let followed = widgets.calendar_entities();
                let calendars = (!followed.is_empty()).then(|| ha::Calendars {
                    entities: followed,
                    out: answers_tx,
                    retry_first: ha::session::CALENDAR_RETRY_FIRST,
                    wall: Box::new(wall),
                    refresh,
                });
                let ended = ha::run(
                    &url,
                    token,
                    home_tx,
                    states_tx,
                    // Its state says when the list has changed.
                    timer_list.into_iter().chain(figures).collect(),
                    weather,
                    calendars,
                    widgets.todo.map(|todo| ha::TodoList {
                        entity: todo.entity,
                        out: items_tx,
                    }),
                    calls,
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
        () = following => "the timer list's follower ended".into(),
        () = picking => "the showcase's picking ended".into(),
        never = amounts => match never {},
    }
}
