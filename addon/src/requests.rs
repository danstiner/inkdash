//! A device's requests: what handles one, and by when its response goes.

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use protocol::cooking::{Cookbook, Entry, RecipeId};
use protocol::{ETag, Request, RequestKind, RequestResult, Response, ToDevice, UtcSeconds, encode};
use tokio::time::{Instant, timeout_at};

use crate::cooking;
use crate::ha::call::{CallError, Client};
use crate::ha::mealie::Mealie;
use crate::timers::Timers;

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
/// the response.
pub async fn respond(
    handler: &Handler,
    device: &str,
    request: Request,
    arrived: Instant,
) -> (Option<Vec<u8>>, Response) {
    let Request { seq, kind } = request;
    let late = match kind {
        RequestKind::Cookbook { .. }
        | RequestKind::Recipe { .. }
        | RequestKind::Photo { .. }
        | RequestKind::Unknown => RequestResult::TimedOut,
        // A write may already have reached the home.
        RequestKind::StartTimer { .. }
        | RequestKind::Pause { .. }
        | RequestKind::Resume { .. }
        | RequestKind::Dismiss { .. } => RequestResult::Unconfirmed,
    };
    let (frame, result) = timeout_at(arrived + RESPOND_WITHIN, handler(kind))
        .await
        .unwrap_or((None, late));
    log::info!("requests: {device} #{seq} {kind:?}: {result:?}");
    (frame, Response { seq, result })
}

/// `handler`, with the timer requests done on `timers`, the add-on's own, at `now`.
pub fn with_timers(
    timers: Timers,
    now: impl Fn() -> UtcSeconds + Send + Sync + 'static,
    handler: Handler,
) -> Handler {
    Box::new(move |kind| match timers.apply(kind, now()) {
        Some(result) => Box::pin(async move { (None, result) }),
        None => handler(kind),
    })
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

/// A Home Assistant home's handler: its cookbook and recipes are the Mealie integration's.
pub fn home_assistant(client: Client) -> Handler {
    Box::new(move |kind| {
        let client = client.clone();
        Box::pin(async move {
            let held = match kind {
                RequestKind::Cookbook { etag } | RequestKind::Recipe { etag, .. } => etag,
                _ => return (None, RequestResult::Unknown),
            };
            let read = async {
                let Some(mealie) = Mealie::find(client, RESPOND_WITHIN).await? else {
                    return Ok(None);
                };
                Ok(Some(if let RequestKind::Recipe { id, .. } = kind {
                    let recipe = mealie.recipe(&cooking::hyphenated(id)).await?;
                    cooking::recipe(id, &recipe)
                } else {
                    let (listed, more) = mealie.recipes().await?;
                    cooking::cookbook(&listed, more)
                }))
            };
            answer(read.await, held)
        })
    })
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
