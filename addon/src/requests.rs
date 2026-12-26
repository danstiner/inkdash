//! A device's requests: what handles one, and by when its response goes.

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use protocol::cooking::{Cookbook, Entry, RecipeId};
use protocol::{ETag, Request, RequestKind, RequestResult, Response, ToDevice, encode};
use tokio::time::{Instant, timeout_at};

/// What a handler makes of a request: its result, and a read's frame.
pub struct Handled {
    /// A read's encoded cookbook or recipe, written before the response. None when the device's
    /// copy is current.
    pub frame: Option<Vec<u8>>,
    pub result: RequestResult,
}

impl From<RequestResult> for Handled {
    fn from(result: RequestResult) -> Handled {
        Handled {
            frame: None,
            result,
        }
    }
}

/// Handles a request of any kind; one it has nothing for is `Unknown`. Its future is dropped at
/// the request's deadline, with the connection, or when the device makes another request.
pub type Handler =
    Box<dyn Fn(RequestKind) -> Pin<Box<dyn Future<Output = Handled> + Send>> + Send + Sync>;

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
    let Handled { frame, result } = timeout_at(arrived + RESPOND_WITHIN, handler(kind))
        .await
        .unwrap_or(late.into());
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
                } => RequestResult::Done.into(),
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
                    Handled {
                        frame: Some(encode(&ToDevice::Cookbook(cookbook))),
                        result: RequestResult::Done,
                    }
                }
                _ => RequestResult::Unknown.into(),
            }
        })
    })
}
