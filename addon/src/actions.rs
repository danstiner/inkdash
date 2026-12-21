//! What a device asks the add-on to do, and the answers.
//!
//! One table maps an action's kind to its handler. A device's actions run side by side, each
//! with its own time from arrival, but one at a time for a target: a second action on a busy
//! target waits its turn, inside its own time. A handler that acts on the home is answered
//! `NotAllowed` on a link without TLS, and never runs.
//!
//! A handler sends its bulk messages through its [`Bulk`]; the connection writes them, and any
//! changed state, before the `Acted`, so `Done` is visible. A write runs to its end even when
//! its time is out or its device is gone; only its answer is dropped. A read is stopped then.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use protocol::cooking::{Cookbook, List};
use protocol::{Act, ActResult, Acted, Action, Date, encode};
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

use protocol::ToDevice;
use tokio::sync::{mpsc, watch};
use tokio::task::{AbortHandle, Id, JoinSet};
use tokio::time::{Instant, timeout_at};

/// How many actions one device may have running; the device itself sends at most eight.
pub const MAX_RUNNING: usize = 8;
/// A write's time from arrival. The device waits twice as long, for the answer to cross.
pub const WRITE_WITHIN: Duration = Duration::from_secs(10);
/// A read's time from arrival.
pub const READ_WITHIN: Duration = Duration::from_secs(30);

/// What a handler returns: the action's answer.
pub type Handled = Pin<Box<dyn Future<Output = ActResult> + Send>>;

/// A handler's way to send a message to its device, ahead of its answer. It belongs to one
/// action: once that action is answered, even `TimedOut`, or its device has gone, sends are
/// dropped at once and never block.
///
/// The connection writes a state published before the answer, and bulk messages sent before
/// it, ahead of `Done`; it does not wait for a state a handler has yet to publish. A handler
/// that changes the house must itself wait until the change shows in the published state before
/// it returns `Done`.
#[derive(Clone)]
pub struct Bulk {
    tx: mpsc::Sender<Vec<u8>>,
    closed: watch::Receiver<bool>,
}

impl Bulk {
    /// Queues `message` for the device; false when it was dropped.
    pub async fn send(&self, message: &ToDevice<'_>) -> bool {
        let mut closed = self.closed.clone();
        tokio::select! {
            biased;
            _ = closed.wait_for(|closed| *closed) => {
                log::debug!("actions: a message was dropped, its action is over");
                false
            }
            sent = self.tx.send(encode(message)) => sent.is_ok(),
        }
    }
}

/// What outlives a device's connections: the line for each target and the count of work
/// still running, since a write is not stopped when the device goes.
#[derive(Default)]
pub struct Device {
    /// For each busy target, closed when its latest action's work has ended.
    tails: Mutex<HashMap<Target, watch::Receiver<()>>>,
    working: AtomicUsize,
}

/// Counts one piece of work while it lives.
struct Working(Arc<Device>);

impl Drop for Working {
    fn drop(&mut self) {
        self.0.working.fetch_sub(1, SeqCst);
    }
}

/// An action's kind, the key of the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Cookbook,
    Recipe,
    Photo,
    StartTimer,
    Pause,
    Resume,
    Dismiss,
}

impl Kind {
    /// `None` for a kind this build does not know.
    pub fn of(action: &Action) -> Option<Kind> {
        Some(match action {
            Action::Cookbook { .. } => Kind::Cookbook,
            Action::Recipe { .. } => Kind::Recipe,
            Action::Photo { .. } => Kind::Photo,
            Action::StartTimer { .. } => Kind::StartTimer,
            Action::Pause { .. } => Kind::Pause,
            Action::Resume { .. } => Kind::Resume,
            Action::Dismiss { .. } => Kind::Dismiss,
            Action::Unknown { .. } => return None,
        })
    }

    fn is_read(self) -> bool {
        matches!(self, Kind::Cookbook | Kind::Recipe | Kind::Photo)
    }

    fn within(self) -> Duration {
        if self.is_read() {
            READ_WITHIN
        } else {
            WRITE_WITHIN
        }
    }
}

/// What an action works on; two actions with the same target never run together.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Target {
    Cookbook,
    Recipe([u8; 16]),
    Photo([u8; 16]),
    /// A recipe step's chip.
    Chip(u32),
    Timer(u16),
}

impl Target {
    fn of(action: &Action) -> Option<Target> {
        Some(match *action {
            Action::Cookbook { .. } => Target::Cookbook,
            Action::Recipe { id, .. } => Target::Recipe(id.0),
            Action::Photo { id, .. } => Target::Photo(id.0),
            Action::StartTimer { key, .. } => Target::Chip(key),
            Action::Pause { id } | Action::Resume { id } | Action::Dismiss { id } => {
                Target::Timer(id)
            }
            Action::Unknown { .. } => return None,
        })
    }
}

struct Handler {
    /// Whether it changes the home, which a link without TLS does not allow.
    home: bool,
    run: Box<dyn Fn(Action, Bulk) -> Handled + Send + Sync>,
}

/// The table of handlers, and whether the link to devices has TLS.
#[derive(Clone, Default)]
pub struct Actions {
    table: Vec<(Kind, Arc<Handler>)>,
    tls: bool,
}

impl Actions {
    pub fn new(tls: bool) -> Self {
        Actions {
            table: Vec::new(),
            tls,
        }
    }

    /// Handles `kind` with `run`. `home` says it changes the home.
    ///
    /// # Panics
    /// When `kind` already has a handler.
    pub fn on(
        mut self,
        kind: Kind,
        home: bool,
        run: impl Fn(Action, Bulk) -> Handled + Send + Sync + 'static,
    ) -> Self {
        assert!(self.handler(kind).is_none(), "{kind:?} has a handler");
        let run = Box::new(run);
        self.table.push((kind, Arc::new(Handler { home, run })));
        self
    }

    /// Handlers with fixed answers, for tests and the bench: a cookbook read sends an empty
    /// cookbook and works, a recipe read fails, and a photo never answers.
    pub fn canned(tls: bool) -> Self {
        Actions::new(tls)
            .on(Kind::Cookbook, false, |_, bulk| {
                Box::pin(async move {
                    let empty = Cookbook {
                        date: Date(0),
                        rev: 1,
                        partial: false,
                        planned: List::from(&[][..]),
                        categories: List::from(&[][..]),
                        more_categories: 0,
                        recipes: List::from(&[][..]),
                        more: 0,
                    };
                    bulk.send(&ToDevice::Cookbook(empty)).await;
                    ActResult::Done
                })
            })
            .on(Kind::Recipe, false, |_, _| {
                Box::pin(async { ActResult::Home })
            })
            .on(Kind::Photo, false, |_, _| Box::pin(std::future::pending()))
    }

    fn handler(&self, kind: Kind) -> Option<&Arc<Handler>> {
        self.table.iter().find(|(k, _)| *k == kind).map(|(_, h)| h)
    }
}

/// What a device's running actions produce.
pub enum Event {
    /// An encoded message for the device, to go out before the answer.
    Bulk(Vec<u8>),
    Answer(Acted),
}

/// One action waiting for its answer.
struct Flight {
    task: Id,
    seq: u16,
    /// Set when the action is answered, which ends its [`Bulk`].
    closed: watch::Sender<bool>,
}

/// Stops a read's task when dropped, which detached a write's would not.
struct StopOnDrop(AbortHandle);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// One device's running actions. Dropping it drops their answers.
pub struct Running<'a> {
    actions: &'a Actions,
    device: &'a str,
    tasks: JoinSet<Acted>,
    flights: Vec<Flight>,
    device_state: Arc<Device>,
    bulk: mpsc::Sender<Vec<u8>>,
    bulks: mpsc::Receiver<Vec<u8>>,
}

impl<'a> Running<'a> {
    pub fn new(actions: &'a Actions, device: &'a str, state: Arc<Device>) -> Self {
        let (tx, bulks) = mpsc::channel(MAX_RUNNING);
        Running {
            actions,
            device,
            tasks: JoinSet::new(),
            flights: Vec::new(),
            device_state: state,
            bulk: tx,
            bulks,
        }
    }

    pub fn is_idle(&self) -> bool {
        self.flights.is_empty()
    }

    /// Takes `act` on, answering at once when it cannot run: a kind with no handler, a home
    /// change without TLS, a ninth action. Otherwise the answer comes from [`Self::answered`].
    pub fn start(&mut self, act: Act) -> Option<Acted> {
        let Act { seq, action } = act;
        let answer = |result| Some(Acted { seq, result });
        let (Some(kind), Some(target)) = (Kind::of(&action), Target::of(&action)) else {
            log::info!("actions: {} asked for an unknown kind", self.device);
            return answer(ActResult::Unknown);
        };
        let Some(handler) = self.actions.handler(kind).cloned() else {
            log::info!("actions: {} asked for {kind:?}, unhandled", self.device);
            return answer(ActResult::Unknown);
        };
        if handler.home && !self.actions.tls {
            log::info!("actions: {} {kind:?} refused: no TLS", self.device);
            return answer(ActResult::NotAllowed);
        }
        if self.device_state.working.fetch_add(1, SeqCst) >= MAX_RUNNING {
            self.device_state.working.fetch_sub(1, SeqCst);
            log::info!("actions: {} {kind:?} refused: too many", self.device);
            return answer(ActResult::NotAllowed);
        }
        let until = Instant::now() + kind.within();
        // The place in line is taken here, in arrival order.
        let (done, tail) = watch::channel(());
        let before = {
            let mut tails = self.device_state.tails.lock().expect("tails lock");
            tails.retain(|_, tail| tail.has_changed().is_ok());
            tails.insert(target, tail)
        };
        let (closed, closed_rx) = watch::channel(false);
        let bulk = Bulk {
            tx: self.bulk.clone(),
            closed: closed_rx,
        };
        let working = Working(self.device_state.clone());
        let device = self.device.to_owned();
        let work = tokio::spawn(async move {
            if let Some(mut before) = before {
                // Closed when the earlier action's work ends.
                let _ = before.changed().await;
            }
            let result = if Instant::now() >= until {
                ActResult::TimedOut
            } else {
                (handler.run)(action, bulk).await
            };
            drop((done, working));
            result
        });
        let stop = kind.is_read().then(|| StopOnDrop(work.abort_handle()));
        let task = self.tasks.spawn(async move {
            let _stop = stop;
            let mut work = work;
            let result = match timeout_at(until, &mut work).await {
                Ok(Ok(result)) => result,
                Ok(Err(e)) => {
                    // A bug here, not the home's doing: the device is told it timed out.
                    log::error!("actions: {device} a {kind:?} handler panicked: {e}");
                    ActResult::TimedOut
                }
                Err(_) => ActResult::TimedOut,
            };
            Acted { seq, result }
        });
        self.flights.push(Flight {
            task: task.id(),
            seq,
            closed,
        });
        None
    }

    /// The next thing a handler produced: a queued message first, else an answer. Waits for
    /// one; call only when not idle.
    pub async fn next(&mut self) -> Event {
        tokio::select! {
            biased;
            Some(frame) = self.bulks.recv() => Event::Bulk(frame),
            acted = Self::answer(&mut self.tasks, &mut self.flights, self.device) => {
                Event::Answer(acted)
            }
        }
    }

    async fn answer(tasks: &mut JoinSet<Acted>, flights: &mut Vec<Flight>, device: &str) -> Acted {
        loop {
            let Some(joined) = tasks.join_next_with_id().await else {
                std::future::pending::<()>().await;
                unreachable!("nothing is running")
            };
            let (task, outcome) = match joined {
                Ok((task, acted)) => (task, Ok(acted)),
                Err(e) => (e.id(), Err(e)),
            };
            let Some(at) = flights.iter().position(|f| f.task == task) else {
                continue;
            };
            let flight = flights.remove(at);
            flight.closed.send_replace(true);
            let acted = outcome.unwrap_or_else(|e| {
                log::error!("actions: {device} an answer task failed: {e}");
                Acted {
                    seq: flight.seq,
                    result: ActResult::TimedOut,
                }
            });
            log::info!("actions: {device} answered {:?}", acted.result);
            return acted;
        }
    }

    /// What handlers have queued, without waiting.
    pub fn queued(&mut self) -> Vec<Vec<u8>> {
        std::iter::from_fn(|| self.bulks.try_recv().ok()).collect()
    }
}
