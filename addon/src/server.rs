//! The device's WebSocket endpoint, `/live`.
//!
//! The token, the host and the peer address never reach this module's logs or errors; a device
//! is logged by the `device` of its hello. tungstenite traces the upgrade request, token
//! included, so the add-on's release log cap keeps trace out.

use std::convert::Infallible;
use std::future::{self, Future};
use std::hint::black_box;
use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use protocol::{
    ADDON_HEADER, CURRENT, Context, FromDevice, Hello, Read, Report, RequestResult, Secret, Slot,
    ToDevice, Widget, decode, encode,
};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpListener;
use tokio::sync::{Notify, Semaphore, watch};
use tokio::time::{
    Instant, MissedTickBehavior, interval_at, sleep, sleep_until, timeout, timeout_at,
};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::http::{self, StatusCode};
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{Bytes, Message};

use crate::devicelog::DeviceLogs;
use crate::requests::{self, Handler};
use crate::timers::{self, TimerList};
use crate::update::{Offering, Reply, Session};

const PATH: &str = "/live";
const MAX_CONNECTIONS: usize = 16;
/// How long `serve` waits after an `accept` error that isn't one connection's.
const ACCEPT_RETRY_AFTER: Duration = Duration::from_millis(100);
/// Refused tokens, and accept errors, are logged at most this often; tokens with how many there
/// were.
const REFUSALS_LOGGED_EVERY: Duration = Duration::from_secs(60);
/// What the device may send: pings, log lines and the like.
const MAX_INCOMING: usize = 4 * 1024;
// The upgrade request is bounded by tungstenite itself: 124 headers, 64 KiB and 512 reads
// (0.30.0, `handshake`), so only its time needs a limit here.

/// The encoded `ToDevice::State` message to send, once the house is known. Its context is
/// when it was shaped; the server sends it with the time of sending.
pub type Encoded = Option<Arc<[u8]>>;

#[derive(Clone, Copy, Debug)]
pub struct Timing {
    /// A `Heartbeat` and a WebSocket ping go out this often.
    pub heartbeat_every: Duration,
    /// A connection on which nothing arrives for this long is closed. Any frame counts,
    /// pongs and the device's own pings included.
    pub quiet_limit: Duration,
    /// The whole upgrade, from accept to the answer, gets this long, so idle half-open
    /// connections cannot hold the connection slots.
    pub upgrade_within: Duration,
}

/// Whether `given` is `expected`, taking the same time wherever they differ, so the time
/// taken does not tell a guess how much of it was right.
/// An empty `expected` matches nothing: a missing option must not let anyone in.
pub fn token_matches(expected: &Secret, given: &Secret) -> bool {
    let (a, b) = (expected.expose().as_bytes(), given.expose().as_bytes());
    let mut diff = a.len() ^ b.len();
    for i in 0..a.len().max(b.len()) {
        let x = usize::from(a.get(i).copied().unwrap_or(0) ^ b.get(i).copied().unwrap_or(0));
        diff = black_box(diff | x);
    }
    !a.is_empty() && black_box(diff) == 0
}

/// The token of an `Authorization: Bearer <token>` header; the scheme ignores case.
fn bearer_token(headers: &http::HeaderMap) -> Option<Secret> {
    headers
        .get(http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split_once(' '))
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"))
        .map(|(_, token)| Secret::new(token))
}

/// Refused tokens since the last log line, and the last period logged. Periods are
/// [`REFUSALS_LOGGED_EVERY`] long, counted from 1 at server start, so 0 means none yet; a line
/// is logged once per period. Nothing names the client. Atomics, not a lock: a race can only
/// merge two counts into one line.
#[derive(Default)]
struct Refusals {
    count: AtomicU32,
    logged: AtomicU64,
}

/// Whether an `accept` error is one connection's, not the listener's.
fn per_connection(kind: io::ErrorKind) -> bool {
    use io::ErrorKind::*;
    matches!(
        kind,
        ConnectionAborted | ConnectionReset | Interrupted | WouldBlock | TimedOut
    )
}

/// The period, counted from 1, that `elapsed` since the server started falls in.
fn period_at(elapsed: Duration) -> u64 {
    (elapsed.as_millis() / REFUSALS_LOGGED_EVERY.as_millis()) as u64 + 1
}

/// Whether `period` has not been logged yet; records it when so. Exactly one caller wins a period.
fn log_due(logged: &AtomicU64, period: u64) -> bool {
    logged.fetch_max(period, Relaxed) < period
}

/// `state` with `context` in place of its own and with `timers` as they are at its time. While
/// there is a timer, a paused or a late one too, the timers widget takes the showcase's slot,
/// unless another slot has it. Bytes that are not a state go out as they are, with a warning:
/// the device then shows the context they were built with.
fn stamped(state: &[u8], context: Context, timers: &TimerList) -> Vec<u8> {
    match decode::<ToDevice>(state) {
        Ok(Read::Message(ToDevice::State(mut s))) => {
            let timers = timers.shown(context.now.seconds());
            let placed = s.slots.iter().any(|slot| slot.widget == Widget::Timers);
            if !timers.is_empty() && !placed {
                let slots = s.slots.iter().map(|slot| match slot.widget {
                    Widget::Showcase(_) => Slot {
                        widget: Widget::Timers,
                        ..slot
                    },
                    _ => slot,
                });
                s.slots = slots.collect::<Vec<_>>().into();
            }
            s.context = context;
            s.timers = Some(timers.as_slice().into());
            encode(&ToDevice::State(s))
        }
        Ok(_) => {
            log::warn!("server: not a state, sent unstamped");
            state.to_vec()
        }
        Err(e) => {
            log::warn!("server: state did not decode ({e:?}), sent unstamped");
            state.to_vec()
        }
    }
}

/// The line logged for a device's report: its builds and its locale pack, nothing of the house.
/// The report's text is fixed words, hex, a tag the decoder checked, and the battery as a percent
/// and whether it is plugged in, left off when the report has none. The device name and firmware
/// come from request headers, which cannot hold a line break.
fn describe(hello: &Hello, report: &Report) -> String {
    let battery = report
        .battery
        .map_or_else(String::new, |b| format!(", {b}"));
    format!(
        "device {}: firmware {}, {report}{battery}",
        hello.device, hello.firmware
    )
}

/// This add-on's build, `version+commit` (see build.rs), which the device logs.
pub const VERSION: &str = env!("INKDASH_VERSION");

/// Everything a connection needs, shared among connections.
pub struct Server<A, C> {
    allow: A,
    state: watch::Receiver<Encoded>,
    context: C,
    timing: Timing,
    started: Instant,
    refusals: Refusals,
    offering: Option<Offering>,
    logs: DeviceLogs,
    refresh: Arc<Notify>,
    requests: Handler,
    /// The timers: requests change them, and every state carries them.
    timers: watch::Sender<TimerList>,
    /// Home Assistant's timer list, when the timers are its.
    timer_list: Option<timers::Remote>,
}

impl<A, C> Server<A, C>
where
    A: Fn(&Hello, &Secret) -> bool,
    C: Fn() -> Context,
{
    pub fn new(allow: A, state: watch::Receiver<Encoded>, context: C, timing: Timing) -> Self {
        Server {
            allow,
            state,
            context,
            timing,
            started: Instant::now(),
            refusals: Refusals::default(),
            offering: None,
            logs: DeviceLogs::default(),
            refresh: Arc::default(),
            requests: Box::new(|_| Box::pin(async { (None, RequestResult::Unknown) })),
            timers: watch::Sender::default(),
            timer_list: None,
        }
    }

    /// The timers are `list`'s, Home Assistant's, and no longer the add-on's own. Returns the
    /// timers too, for `timers::follow` to keep.
    pub fn timer_list(&mut self, list: timers::Remote) -> watch::Sender<TimerList> {
        self.timer_list = Some(list);
        self.timers.clone()
    }

    /// Offers images to devices that report in.
    pub fn offering(mut self, offering: Offering) -> Self {
        self.offering = Some(offering);
        self
    }

    /// Notifies `refresh` when a device asks for the calendars to be read now.
    pub fn refresh(mut self, refresh: Arc<Notify>) -> Self {
        self.refresh = refresh;
        self
    }

    /// Handles devices' requests with `handler`. Without one every request is `Unknown`.
    pub fn requests(mut self, handler: Handler) -> Self {
        self.requests = handler;
        self
    }

    /// The security check is `authorize`, in the upgrade; nothing reaches a socket without it.
    pub async fn handle<S: AsyncRead + AsyncWrite + Unpin>(&self, stream: S) {
        let mut hello = None;
        let callback =
            |request: &Request, response: Response| self.check(request, response, &mut hello);
        let config = WebSocketConfig::default()
            .max_message_size(Some(MAX_INCOMING))
            .max_frame_size(Some(MAX_INCOMING));
        let upgrade =
            tokio_tungstenite::accept_hdr_async_with_config(stream, callback, Some(config));
        let upgrade = timeout(self.timing.upgrade_within, upgrade).await;
        let (Ok(Ok(ws)), Some(hello)) = (upgrade, hello) else {
            return;
        };
        log::info!(
            "server: {} connected, firmware {}",
            hello.device,
            hello.firmware
        );
        self.talk(ws, &hello).await;
        log::info!("server: {} gone", hello.device);
    }

    /// The upgrade's rules: the path, then the hello, then [`Self::authorize`].
    fn check(
        &self,
        request: &Request,
        response: Response,
        hello: &mut Option<Hello>,
    ) -> Result<Response, ErrorResponse> {
        let reply = |status: StatusCode| -> ErrorResponse {
            http::Response::builder()
                .status(status)
                .body(None)
                .expect("a status makes a response")
        };
        if request.uri().path() != PATH {
            return Err(reply(StatusCode::NOT_FOUND));
        }
        let headers = request.headers();
        let found = Hello::from_headers(|name| headers.get(name).and_then(|v| v.to_str().ok()))
            .ok_or_else(|| reply(StatusCode::BAD_REQUEST))?;
        if !self.authorize(&found, headers) {
            self.refused();
            return Err(reply(StatusCode::UNAUTHORIZED));
        }
        *hello = Some(found);
        let mut response = response;
        response
            .headers_mut()
            .insert(ADDON_HEADER, http::HeaderValue::from_static(VERSION));
        Ok(response)
    }

    /// The token check, and the only one: whether the request's bearer token lets this device
    /// in. `allow` compares in constant time, and a missing or malformed header is refused.
    fn authorize(&self, hello: &Hello, headers: &http::HeaderMap) -> bool {
        bearer_token(headers).is_some_and(|token| (self.allow)(hello, &token))
    }

    /// Logs refused tokens, at most once a minute, so repeated failures show without naming
    /// the client or flooding the log.
    fn refused(&self) {
        let r = &self.refusals;
        r.count.fetch_add(1, Relaxed);
        if log_due(&r.logged, period_at(self.started.elapsed())) {
            log::warn!(
                "server: {} wrong token(s) refused",
                r.count.swap(0, Relaxed)
            );
        }
    }

    async fn talk<S: AsyncRead + AsyncWrite + Unpin>(
        &self,
        mut ws: WebSocketStream<S>,
        hello: &Hello,
    ) {
        let Timing {
            heartbeat_every,
            quiet_limit,
            ..
        } = self.timing;
        let heartbeat =
            |context: Context| Message::Binary(encode(&ToDevice::Heartbeat(context)).into());
        // A device that stops reading must not hold the task: every send, flush and close ends
        // at `last_heard + quiet_limit`, the moment the connection would be dropped anyway.
        async fn send<S: AsyncRead + AsyncWrite + Unpin>(
            ws: &mut WebSocketStream<S>,
            message: Message,
            deadline: Instant,
        ) -> bool {
            timeout_at(deadline, ws.send(message))
                .await
                .is_ok_and(|sent| sent.is_ok())
        }

        if !CURRENT.can_read(hello.protocol) {
            // The device reads our version as "update needed".
            let deadline = Instant::now() + quiet_limit;
            if send(&mut ws, heartbeat((self.context)()), deadline).await {
                let _ = timeout_at(deadline, ws.close(None)).await;
            }
            return;
        }

        let mut state = self.state.clone();
        let mut state_open = true;
        let mut last_sent: Option<Arc<[u8]>> = None;
        let mut last_heard = Instant::now();
        let mut beat = interval_at(last_heard + heartbeat_every, heartbeat_every);
        // A late tick must not be followed by a burst to catch up.
        beat.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut session = self
            .offering
            .as_ref()
            .map(|o| Session::new(o, &hello.device));
        // The request in progress: with none, one that never ends.
        let mut responding: Pin<Box<dyn Future<Output = _> + Send + '_>> =
            Box::pin(future::pending());
        // What ends a request: written after the state, so a timer the request changed is
        // on the device before its response.
        let mut ended: Option<(Option<Vec<u8>>, protocol::Response)> = None;
        let mut timers = self.timers.subscribe();
        // The timers the device has, or with no state yet to carry them, those it connected to.
        let mut timers_sent = timers.borrow().version;
        loop {
            let version = timers.borrow().version;
            let current = state.borrow_and_update().clone();
            if let Some(bytes) = current
                && (timers_sent != version || last_sent.as_deref() != Some(&*bytes))
            {
                let frame = stamped(&bytes, (self.context)(), &timers.borrow()).into();
                if !send(&mut ws, Message::Binary(frame), last_heard + quiet_limit).await {
                    return;
                }
                (last_sent, timers_sent) = (Some(bytes), version);
            }
            // With no state to carry changed timers the response waits for one: the device's
            // own limit ends the request if none comes.
            if timers_sent == version
                && let Some((frame, response)) = ended.take()
            {
                // A read's frame goes before the response that ends its request.
                let response = encode(&ToDevice::Response(response));
                for frame in frame.into_iter().chain([response]) {
                    let frame = Message::Binary(frame.into());
                    if !send(&mut ws, frame, last_heard + quiet_limit).await {
                        return;
                    }
                }
            }
            tokio::select! {
                frame = ws.next() => {
                    let Some(Ok(frame)) = frame else { return };
                    last_heard = Instant::now();
                    match frame {
                        Message::Close(_) => {
                            // The read queued the reply to the close.
                            let _ = timeout_at(last_heard + quiet_limit, ws.flush()).await;
                            return;
                        }
                        Message::Binary(bytes) => {
                            match decode::<FromDevice>(&bytes) {
                                Ok(Read::Message(FromDevice::Report(report))) => {
                                    log::info!("{}", describe(hello, &report));
                                }
                                Ok(Read::Message(FromDevice::Log(batch))) => {
                                    let logged = self.logs.receive(&hello.device, &batch);
                                    let frame = Message::Binary(encode(&ToDevice::Logged(logged)).into());
                                    if !send(&mut ws, frame, last_heard + quiet_limit).await {
                                        return;
                                    }
                                }
                                Ok(Read::Message(FromDevice::Refresh)) => {
                                    log::debug!("server: {} asked for a refresh", hello.device);
                                    self.refresh.notify_one();
                                }
                                Ok(Read::Message(FromDevice::Request(request))) => {
                                    // A device makes one request at a time, so another means it
                                    // gave up on the one in progress and would ignore its
                                    // response: that one is dropped and gets none.
                                    responding = Box::pin(requests::respond(
                                        &self.requests,
                                        &self.timers,
                                        self.timer_list.as_ref(),
                                        (self.context)().now.seconds(),
                                        &hello.device,
                                        request,
                                        last_heard,
                                    ));
                                }
                                _ => log::debug!("server: {} sent a binary frame", hello.device),
                            }
                            let reply = session
                                .as_mut()
                                .map_or(Reply::Nothing, |s| s.heard(&bytes, Instant::now().into_std()));
                            match reply {
                                Reply::Nothing => {}
                                Reply::Send(frame) => {
                                    let sent = send(&mut ws, Message::Binary(frame.into()), last_heard + quiet_limit);
                                    if !sent.await {
                                        return;
                                    }
                                }
                                Reply::End => {
                                    let _ = timeout_at(last_heard + quiet_limit, ws.close(None)).await;
                                    return;
                                }
                            }
                        }
                        Message::Text(_) => {
                            log::debug!("server: {} sent a text frame", hello.device);
                        }
                        Message::Ping(_) | Message::Pong(_) | Message::Frame(_) => {}
                    }
                    // The read queued a pong for any ping.
                    let flushed = timeout_at(last_heard + quiet_limit, ws.flush()).await;
                    if !flushed.is_ok_and(|r| r.is_ok()) {
                        return;
                    }
                }
                done = &mut responding => {
                    responding = Box::pin(future::pending());
                    ended = Some(done);
                }
                // The loop's top sends the state with them.
                _ = timers.changed() => {}
                changed = state.changed(), if state_open => state_open = changed.is_ok(),
                _ = beat.tick() => {
                    let deadline = last_heard + quiet_limit;
                    if !send(&mut ws, heartbeat((self.context)()), deadline).await
                        || !send(&mut ws, Message::Ping(Bytes::new()), deadline).await
                    {
                        return;
                    }
                }
                () = sleep_until(last_heard + quiet_limit) => return,
            }
        }
    }
}

/// Accepts devices for `server`, at most `MAX_CONNECTIONS` at once, and never returns: an
/// `accept` error doesn't end the add-on. A per-connection error (the peer gave up) is skipped
/// at once; any other, such as running out of file handles, is logged (once a minute, naming no
/// client) and waited out for 100 ms before trying again.
pub async fn serve<A, C>(listener: TcpListener, server: Server<A, C>) -> Infallible
where
    A: Fn(&Hello, &Secret) -> bool + Send + Sync + 'static,
    C: Fn() -> Context + Send + Sync + 'static,
{
    let server = Arc::new(server);
    let slots = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    let started = Instant::now();
    let logged = AtomicU64::new(0);
    loop {
        let (stream, _) = match listener.accept().await {
            Ok(accepted) => accepted,
            Err(e) if per_connection(e.kind()) => continue,
            Err(e) => {
                if log_due(&logged, period_at(started.elapsed())) {
                    log::warn!("server: accept failed: {e}");
                }
                sleep(ACCEPT_RETRY_AFTER).await;
                continue;
            }
        };
        let Ok(slot) = slots.clone().try_acquire_owned() else {
            continue;
        };
        let server = server.clone();
        tokio::spawn(async move {
            server.handle(stream).await;
            drop(slot);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::{
        AppSlot, Battery, Held, Id, Invalid, SlotState, Tag, TimeZone, Using, UtcMillis, Why,
    };

    #[test]
    fn the_largest_log_fits_the_incoming_limit() {
        let lines = [0; protocol::LOG_MAX];
        let largest = protocol::encode(&FromDevice::Log(protocol::Log {
            store: u32::MAX,
            boot: u32::MAX,
            // The last first number that leaves room for the 2,000 records: as wide as u32::MAX.
            first: u32::MAX - (protocol::LOG_MAX / 2) as u32,
            lost: u32::MAX,
            lines: &lines,
        }));
        assert!(largest.len() <= MAX_INCOMING);
    }

    #[test]
    fn bytes_that_are_not_a_state_go_out_as_they_are() {
        let junk = [0xff, 0x00, 0x13];
        let context = Context {
            now: UtcMillis(0),
            tz: TimeZone {
                offset_s: 0,
                next: None,
            },
        };
        let none = TimerList::default();
        assert_eq!(
            stamped(&junk, context, &none),
            junk,
            "the explicit fallback"
        );
    }

    /// The widget in each slot of `state` as a device reads it.
    fn widgets(state: &[u8]) -> Vec<Widget<'_>> {
        match decode::<ToDevice>(state) {
            Ok(Read::Message(ToDevice::State(s))) => s.slots.iter().map(|s| s.widget).collect(),
            _ => panic!("not a state"),
        }
    }

    #[test]
    fn the_timers_take_the_showcase_s_slot_while_there_is_one() {
        use protocol::overview::{MIDDLE_2, MIDDLE_3};
        use protocol::{DashState, LayoutId, PictureId, RequestKind, Showcase, UtcSeconds};
        let context = Context {
            now: UtcMillis(0),
            tz: TimeZone {
                offset_s: 0,
                next: None,
            },
        };
        let showcase = Widget::Showcase(Showcase {
            picture: PictureId(1),
            width: 504,
            height: 756,
            title: "",
            caption: "",
            note: "",
        });
        let state = |also: Option<Widget<'static>>| {
            let also = also.map(|widget| Slot {
                id: MIDDLE_2,
                widget,
            });
            let showcase = Slot {
                id: MIDDLE_3,
                widget: showcase,
            };
            encode(&ToDevice::State(DashState {
                context,
                layout: LayoutId::OVERVIEW,
                slots: also
                    .into_iter()
                    .chain([showcase])
                    .collect::<Vec<_>>()
                    .into(),
                locale: None,
                timers: None,
            }))
        };
        let timers = watch::Sender::<TimerList>::default();
        let sent = |also| stamped(&state(also), context, &timers.borrow());
        assert_eq!(widgets(&sent(None)), [showcase]);

        let start = RequestKind::StartTimer {
            key: 1,
            step: 1,
            seconds: 60,
            recipe: protocol::ShortName::cut(""),
        };
        timers::apply(&timers, start, UtcSeconds(0));
        assert_eq!(widgets(&sent(None)), [Widget::Timers]);
        // A home with the timers in a slot of their own keeps its showcase.
        let both = sent(Some(Widget::Timers));
        assert_eq!(widgets(&both), [Widget::Timers, showcase]);
    }

    fn hello() -> Hello {
        Hello {
            protocol: CURRENT,
            device: "inkdash-a1b2c3".into(),
            firmware: "0.4.0".into(),
        }
    }

    fn pack_held() -> Held {
        Held::Header {
            format: 1,
            tag: Tag::new("en").unwrap(),
            id: Id::new([0xcd; 16]),
        }
    }

    fn report() -> Report {
        Report {
            slot: AppSlot::Ota1,
            state: SlotState::Confirmed,
            app: Id::new([0xab; 16]),
            locale: pack_held(),
            using: Using::Pack,
            battery: None,
        }
    }

    #[test]
    fn the_report_line_names_the_build_and_the_pack_in_use() {
        assert_eq!(
            describe(&hello(), &report()),
            "device inkdash-a1b2c3: firmware 0.4.0, app abababababababab on ota_1, confirmed; \
             locale en format 1 cdcdcdcdcdcdcdcd, in use"
        );
        let plugged_in = Report {
            battery: Some(Battery {
                soc: None,
                plugged_in: true,
            }),
            ..report()
        };
        assert!(describe(&hello(), &plugged_in).ends_with("in use, battery plugged in"));
        let unplugged = Report {
            battery: Some(Battery {
                soc: Some(72),
                plugged_in: false,
            }),
            ..report()
        };
        assert!(describe(&hello(), &unplugged).ends_with("in use, battery 72 %"));
    }

    #[test]
    fn the_report_line_says_why_the_built_in_is_used_and_what_the_partition_holds() {
        let report = Report {
            state: SlotState::NoRollbackState,
            using: Using::BuiltIn(Why::BadFont),
            ..report()
        };
        assert_eq!(
            describe(&hello(), &report),
            "device inkdash-a1b2c3: firmware 0.4.0, app abababababababab on ota_1, \
             no rollback state; locale built-in (bad font), partition holds en format 1 \
             cdcdcdcdcdcdcdcd"
        );
        let empty = Report {
            locale: Held::Empty,
            using: Using::BuiltIn(Why::NoPack),
            ..report
        };
        assert!(
            describe(&hello(), &empty)
                .ends_with("locale built-in (no pack), partition holds nothing")
        );
        let damaged = Report {
            locale: Held::Invalid(Invalid::Hash),
            ..empty
        };
        assert!(
            describe(&hello(), &damaged).ends_with("partition holds a pack that does not hash")
        );
    }

    #[test]
    fn one_log_per_period() {
        let logged = AtomicU64::new(0);
        let at = |secs| log_due(&logged, period_at(Duration::from_secs(secs)));
        assert!(at(0), "the first refusal ever logs");
        assert!(!at(0));
        assert!(!at(1));
        assert!(!at(59), "several refusals in one period log once");
        assert!(at(60));
        assert!(!at(119));
        assert!(at(120));
        assert!(at(3600), "skipped periods don't block the next");
        assert!(!at(3601));
    }

    #[test]
    fn only_a_connections_own_errors_are_skipped_silently() {
        use io::ErrorKind::*;
        for kind in [
            ConnectionAborted,
            ConnectionReset,
            Interrupted,
            WouldBlock,
            TimedOut,
        ] {
            assert!(per_connection(kind), "{kind}");
        }
        assert!(!per_connection(Other));
        assert!(!per_connection(OutOfMemory));
    }

    #[test]
    fn a_late_straggler_does_not_log_again() {
        let logged = AtomicU64::new(0);
        assert!(log_due(&logged, period_at(Duration::from_secs(70))));
        assert!(!log_due(&logged, period_at(Duration::from_secs(10))));
    }
}
