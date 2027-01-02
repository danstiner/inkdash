//! A device's requests: what handles one, and by when its response goes.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use protocol::cooking::{Cookbook, Entry, RecipeId};
use protocol::{
    ETag, PictureId, Request, RequestKind, RequestResult, Response, ToDevice, UtcSeconds, encode,
};
use serde_json::json;
use tokio::sync::watch;
use tokio::time::{Instant, timeout_at};

use crate::cooking;
use crate::ha::call::{CallError, Client};
use crate::ha::forecast::{self, Period};
use crate::ha::mealie::Mealie;
use crate::ha::states::{EntityId, States};
use crate::server::Encoded;
use crate::showcase::Pick;
use crate::timers::{self, TimerList};
use crate::weather::alerts;
use crate::weather::figures::{self, FigureOption};
use crate::weather::flags::{self, FlagOption};
use crate::weather::hill::Day;
use crate::weather::page;
use crate::{switches, thermostat, todo};

/// Handles a request of any kind; one it has nothing for is `Unknown`. It gives a read's
/// encoded cookbook or recipe, to write before the response, and the result. The frame is
/// `None` for a write, and when the device's copy is current. Its future is dropped at the
/// request's deadline, with the connection, or when the device makes another request.
pub type Handler = Box<
    dyn Fn(RequestKind) -> Pin<Box<dyn Future<Output = (Option<Vec<u8>>, RequestResult)> + Send>>
        + Send
        + Sync,
>;

// A device gives up on a request 10 s after sending it (`IN_FLIGHT_TIMEOUT` in
// `link::request_slot`). This ends before, so every request gets its response, a failure too,
// with time left to cross.
const RESPOND_WITHIN: Duration = Duration::from_secs(8);

/// What to write for `device`'s `request`, which arrived at `arrived`: the frame, if any, then
/// the response. A timer request is done on `timers` at `now`, and on `timer_list` first when
/// they are Home Assistant's; `handler` has the rest.
pub async fn respond(
    handler: &Handler,
    timers: &watch::Sender<TimerList>,
    timer_list: Option<&timers::Remote>,
    now: UtcSeconds,
    device: &str,
    request: Request,
    arrived: Instant,
) -> (Option<Vec<u8>>, Response) {
    let Request { seq, kind } = request;
    let late = match kind {
        RequestKind::Cookbook { .. }
        | RequestKind::Recipe { .. }
        | RequestKind::Picture { .. }
        | RequestKind::WeatherPage
        | RequestKind::Unknown => RequestResult::TimedOut,
        // A write may already have reached the home.
        RequestKind::StartTimer { .. }
        | RequestKind::Pause { .. }
        | RequestKind::Resume { .. }
        | RequestKind::Dismiss { .. }
        | RequestKind::SetTodo { .. }
        | RequestKind::SetSwitch { .. }
        | RequestKind::SetThermostat { .. } => RequestResult::Unconfirmed,
    };
    let deadline = arrived + RESPOND_WITHIN;
    let timed = match timer_list {
        Some(list) => {
            let applied = timers::apply_on(timers, list, kind, now, RESPOND_WITHIN);
            timeout_at(deadline, applied).await.unwrap_or(Some(late))
        }
        None => timers::apply(timers, kind, now),
    };
    let (frame, result) = match timed {
        Some(result) => (None, result),
        None => timeout_at(deadline, handler(kind))
            .await
            .unwrap_or((None, late)),
    };
    log::info!("requests: {device} #{seq} {kind:?}: {result:?}");
    (frame, Response { seq, result })
}

/// Changes when `SAMPLE` does.
const SAMPLE_ETAG: ETag = 1;
/// In the order shown.
const SAMPLE: [&str; 6] = [
    "Mushroom risotto",
    "Chicken tikka masala",
    "Lentil soup",
    "Banana bread",
    "Fish tacos",
    "Shakshuka",
];

/// A fixed home's handler. It has no recipes, so its cookbook is a sample: the cookbook page
/// can be opened on a device with no Home Assistant behind it.
pub fn sample() -> Handler {
    Box::new(|kind| {
        Box::pin(async move {
            match kind {
                RequestKind::Cookbook {
                    etag: Some(SAMPLE_ETAG),
                } => (None, RequestResult::Done),
                RequestKind::Cookbook { .. } => {
                    let recipes: [Entry; SAMPLE.len()] = std::array::from_fn(|i| Entry {
                        id: RecipeId([i as u8; 16]),
                        name: SAMPLE[i],
                        categories: 0,
                    });
                    let cookbook = Cookbook {
                        etag: SAMPLE_ETAG,
                        categories: [][..].into(),
                        more_categories: 0,
                        recipes: recipes.as_slice().into(),
                        more: 0,
                    };
                    let frame = encode(&ToDevice::Cookbook(cookbook));
                    (Some(frame), RequestResult::Done)
                }
                _ => (None, RequestResult::Unknown),
            }
        })
    })
}

/// `handler` with the showcase's picture: a request for the picture the slot shows now is
/// answered with it, and one for another picture is told that it has changed.
pub fn with_picture(handler: Handler, pick: watch::Receiver<Option<Pick>>) -> Handler {
    Box::new(move |kind| {
        let RequestKind::Picture { id } = kind else {
            return handler(kind);
        };
        let frame = pick
            .borrow()
            .as_ref()
            .filter(|p| p.id() == id)
            .map(Pick::message);
        let result = match frame {
            Some(_) => RequestResult::Done,
            None => RequestResult::Changed,
        };
        Box::pin(async move { (frame, result) })
    })
}

/// `handler` with the recipes' photos: one of `photos` that is asked for is read from the
/// Mealie at `url` and made ready then.
pub fn with_photos(handler: Handler, photos: Photos, url: Arc<str>) -> Handler {
    Box::new(move |kind| {
        let recipe = match kind {
            RequestKind::Picture { id } => {
                let photos = photos.lock().unwrap_or_else(|e| e.into_inner());
                photos.get(&id).cloned().map(|recipe| (id, recipe))
            }
            _ => None,
        };
        let Some((id, recipe)) = recipe else {
            return handler(kind);
        };
        let url = url.clone();
        Box::pin(async move {
            let read = tokio::task::spawn_blocking(move || cooking::photo(&url, &recipe, id));
            match read.await {
                Ok(Ok(frame)) => (Some(frame), RequestResult::Done),
                Ok(Err(why)) => {
                    log::warn!("cooking: no photo: {why}");
                    (None, RequestResult::Home)
                }
                Err(_) => (None, RequestResult::Home),
            }
        })
    })
}

/// What the weather page is made from: the weather entity, whose state is in `states`, its
/// forecast of days, and the days' hours when they are read.
pub struct PageSource<N> {
    pub entity: EntityId,
    pub hours: Option<watch::Receiver<Vec<Day>>>,
    pub periods: watch::Receiver<Option<Vec<Period>>>,
    pub states: watch::Receiver<States>,
    pub zone: watch::Receiver<TimeZone>,
    pub now: N,
    /// The figures beside the weather now, whose entities' states are in `states` too.
    pub figures: Vec<FigureOption>,
    /// What a day is flagged for, from entities whose states are in `states` too.
    pub flags: Vec<FlagOption>,
    /// The sensor of the weather alerts, whose state is in `states` too.
    pub alerts: Option<EntityId>,
}

/// `handler` with the weather page, made when it is asked for. The home has failed the request
/// while it has no forecast of days.
pub fn with_weather_page<N>(handler: Handler, source: PageSource<N>) -> Handler
where
    N: Fn() -> Timestamp + Send + Sync + 'static,
{
    Box::new(move |kind| {
        if kind != RequestKind::WeatherPage {
            return handler(kind);
        }
        let states = source.states.borrow();
        let zone = source.zone.borrow();
        let figures = source.figures.iter();
        let figures: Vec<_> = figures
            .map(|f| (f.label.as_str(), figures::value(f, &states, &zone)))
            .collect();
        let now = (source.now)();
        let flags = flags::flags(&source.flags, &states, zone.to_datetime(now).date());
        let sensor = source.alerts.as_ref().and_then(|id| states.get(id));
        let alerts = sensor.map_or_else(Vec::new, |sensor| alerts::alerts(sensor, now));
        let entity = states.get(&source.entity);
        let hours = source.hours.as_ref().map(|hours| hours.borrow());
        let frame = source.periods.borrow().as_ref().map(|periods| {
            page::build(&page::Inputs {
                condition: entity.and_then(|entity| forecast::condition(&entity.state)),
                hours: hours.as_ref().map_or(&[], |hours| hours.as_slice()),
                periods,
                zone: &zone,
                now,
                figures: &figures,
                flags: &flags,
                alerts: &alerts,
            })
        });
        let result = match frame {
            Some(_) => RequestResult::Done,
            None => RequestResult::Home,
        };
        Box::pin(async move { (frame, result) })
    })
}

/// The to-do list a device's taps change: its entity, its items as Home Assistant last sent
/// them, and the state made from them.
#[derive(Clone)]
pub struct TodoWrites {
    pub entity: EntityId,
    pub items: watch::Receiver<Option<Vec<todo::Item>>>,
    pub state: watch::Receiver<Encoded>,
}

/// The photos of the recipes sent: each one's id, and its recipe's id as Mealie writes it. A
/// device asks for a recipe before it asks for the photo the recipe names.
pub type Photos = Arc<Mutex<HashMap<PictureId, String>>>;

/// A Home Assistant home's handler: its cookbook and recipes are the Mealie integration's, and
/// a to-do item is set on `todo`, the list the to-do widget shows, a switch among
/// `switches`, the actions widgets', and a set point on `thermostat`. With `photos`, a
/// recipe names its photo, which [`with_photos`] sends.
pub fn home_assistant(
    client: Client,
    todo: Option<TodoWrites>,
    switches: Option<switches::Writes>,
    thermostat: Option<thermostat::Writes>,
    photos: Option<Photos>,
) -> Handler {
    Box::new(move |kind| {
        let client = client.clone();
        let todo = todo.clone();
        let switches = switches.clone();
        let thermostat = thermostat.clone();
        let photos = photos.clone();
        Box::pin(async move {
            if let (RequestKind::SetSwitch { id, on }, Some(switches)) = (kind, switches) {
                let set = switches::set(&client, switches, id, on, RESPOND_WITHIN);
                return (None, set.await);
            }
            if let (
                RequestKind::SetThermostat {
                    setpoint,
                    temperature,
                    unit,
                },
                Some(writes),
            ) = (kind, thermostat)
            {
                let change = (setpoint, temperature, unit);
                let set = thermostat::set(&client, writes, change, RESPOND_WITHIN);
                return (None, set.await);
            }
            let held = match (kind, todo) {
                (RequestKind::Cookbook { etag } | RequestKind::Recipe { etag, .. }, _) => etag,
                (RequestKind::SetTodo { id, done }, Some(todo)) => {
                    return (None, set_todo(&client, todo, id, done).await);
                }
                _ => return (None, RequestResult::Unknown),
            };
            let read = async {
                let Some(mealie) = Mealie::find(client, RESPOND_WITHIN).await? else {
                    return Ok(None);
                };
                Ok(Some(if let RequestKind::Recipe { id, .. } = kind {
                    let name = cooking::hyphenated(id);
                    let recipe = mealie.recipe(&name).await?;
                    let photo = photos.zip(recipe.image.as_deref()).map(|(photos, image)| {
                        let photo = cooking::photo_id(id, image);
                        let mut photos = photos.lock().unwrap_or_else(|e| e.into_inner());
                        photos.insert(photo, name);
                        photo
                    });
                    cooking::recipe(id, &recipe, photo)
                } else {
                    let (listed, more) = mealie.recipes().await?;
                    cooking::cookbook(&listed, more)
                }))
            };
            answer(read.await, held)
        })
    })
}

/// Sets the item `id` names done, or open again, with Home Assistant's `todo.update_item`.
async fn set_todo(client: &Client, todo: TodoWrites, id: u32, done: bool) -> RequestResult {
    let TodoWrites {
        entity,
        items,
        mut state,
    } = todo;
    let uid = {
        let listed = items.borrow();
        match listed.iter().flatten().find(|i| todo::id(&i.uid) == id) {
            None => return RequestResult::Changed,
            Some(item) if item.done == done => return RequestResult::Done,
            Some(item) => item.uid.clone(),
        }
    };
    state.borrow_and_update();
    let status = if done { "completed" } else { "needs_action" };
    let data = json!({ "entity_id": entity, "item": uid, "status": status });
    match client
        .perform("todo", "update_item", data, RESPOND_WITHIN)
        .await
    {
        // `Done` says the change is on the device, so it waits for the state made from the
        // list Home Assistant sends after the change. The server writes a new state before a
        // response.
        Ok(()) => match state.changed().await {
            Ok(()) => RequestResult::Done,
            Err(_) => RequestResult::Unconfirmed,
        },
        Err(CallError::Refused(code)) => {
            log::warn!("requests: Home Assistant refused a to-do change: {code}");
            RequestResult::Home
        }
        Err(_) => RequestResult::Unconfirmed,
    }
}

/// A read's frame and result, for a device that holds `held`: no frame when its copy is
/// current. `None` was read when Home Assistant has no Mealie integration loaded.
fn answer(
    read: Result<Option<(ETag, Vec<u8>)>, CallError>,
    held: Option<ETag>,
) -> (Option<Vec<u8>>, RequestResult) {
    match read {
        Ok(Some((etag, frame))) => {
            let frame = (held != Some(etag)).then_some(frame);
            (frame, RequestResult::Done)
        }
        Ok(None) => {
            log::warn!("requests: Home Assistant has no loaded Mealie integration");
            (None, RequestResult::Home)
        }
        Err(e) => {
            log::warn!("requests: a read from Mealie failed: {e:?}");
            (None, RequestResult::Home)
        }
    }
}
