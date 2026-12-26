//! A device's requests: what answers one, and by when.

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use protocol::cooking::{Cookbook, Entry, RecipeId};
use protocol::{ETag, Request, RequestKind, RequestResult, Response, ToDevice, encode};
use tokio::time::{Instant, timeout_at};

/// How a handler answers a request.
pub struct Answer {
    /// A read's encoded cookbook or recipe, written before the response. None when the device's
    /// copy is current.
    pub frame: Option<Vec<u8>>,
    pub result: RequestResult,
}

impl From<RequestResult> for Answer {
    fn from(result: RequestResult) -> Answer {
        Answer {
            frame: None,
            result,
        }
    }
}

/// Answers a request of any kind; one it has nothing for is `Unknown`. Its future is dropped at
/// the request's deadline, with the connection, or when the device makes another request.
pub type Handler =
    Box<dyn Fn(RequestKind) -> Pin<Box<dyn Future<Output = Answer> + Send>> + Send + Sync>;

// A device gives up on a request 30 s after sending it (`IN_FLIGHT_TIMEOUT` in
// `link::request_slot`). These end well before, so every request gets its response, a failure
// too, with time left to cross. A tap on a timer gets less than a page gets to load.
const READ_WITHIN: Duration = Duration::from_secs(20);
const WRITE_WITHIN: Duration = Duration::from_secs(10);

/// What to write for `device`'s `request`, which arrived at `arrived`: the frame, if any, then
/// the response.
pub async fn answer(
    handler: &Handler,
    device: &str,
    request: Request,
    arrived: Instant,
) -> (Option<Vec<u8>>, Response) {
    let Request { seq, kind } = request;
    let (within, late) = match kind {
        RequestKind::Cookbook { .. }
        | RequestKind::Recipe { .. }
        | RequestKind::Photo { .. }
        | RequestKind::Unknown => (READ_WITHIN, RequestResult::TimedOut),
        // A write may already have reached the home.
        RequestKind::StartTimer { .. }
        | RequestKind::Pause { .. }
        | RequestKind::Resume { .. }
        | RequestKind::Dismiss { .. } => (WRITE_WITHIN, RequestResult::Unconfirmed),
    };
    let Answer { frame, result } = timeout_at(arrived + within, handler(kind))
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
                    Answer {
                        frame: Some(encode(&ToDevice::Cookbook(cookbook))),
                        result: RequestResult::Done,
                    }
                }
                _ => RequestResult::Unknown.into(),
            }
        })
    })
}
