//! What a device asks the add-on to do, and the answers.
//!
//! One table maps an action's kind to its handler. A device's actions run side by side, each
//! with its own deadline from arrival, but one at a time for a target: a second action on a
//! busy target waits its turn, inside its own deadline. A handler that acts on the home is
//! answered `NotAllowed` on a link without TLS, and never runs.
//!
//! Every handler is bounded. At its deadline (10 s for a write, 30 s for a read) its future is
//! dropped and the action is answered: a read `TimedOut`; a write `Unconfirmed`, since its
//! request may already have reached the home, or `TimedOut` if it never started. So a call to
//! the home must take the deadline, as the service call's `within` does. Handlers run in the
//! connection's own tasks and end with it: nothing outlives the connection.
//!
//! The device never sends an `Act` again, but a user's second tap is a new one. A write handler
//! must therefore be idempotent by what it names: a `StartTimer` whose chip key already has a
//! timer answers as done.
//!
//! A handler sends its bulk messages through its [`Bulk`]. The connection writes them, and any
//! state already published, before the `Acted`. `Done` means the change is visible, so a handler
//! that changes the house must itself wait until its change shows in the published state before
//! it returns `Done`.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::time::Duration;

use protocol::cooking::{Cookbook, List};
use protocol::{Act, ActResult, Acted, Action, Date, ToDevice, encode};
use tokio::sync::{mpsc, watch};
use tokio::task::{Id, JoinError, JoinSet};
use tokio::time::{Instant, timeout_at};

/// How many actions one device may have in flight; the device itself sends at most eight.
pub const MAX_RUNNING: usize = 8;
/// A write's time from arrival. The device waits twice as long, for the answer to cross.
pub const WRITE_WITHIN: Duration = Duration::from_secs(10);
/// A read's time from arrival.
pub const READ_WITHIN: Duration = Duration::from_secs(30);

/// What a handler returns: the action's answer.
pub type Handled = Pin<Box<dyn Future<Output = ActResult> + Send>>;

/// A handler's way to send a message to its device, ahead of its answer. It belongs to one
/// action and stops accepting when that action is answered.
#[derive(Clone)]
pub struct Bulk {
    tx: mpsc::Sender<Vec<u8>>,
    over: Arc<AtomicBool>,
}

impl Bulk {
    /// Queues `message` for the device; false when its action is over.
    pub async fn send(&self, message: &ToDevice<'_>) -> bool {
        if self.over.load(SeqCst) {
            log::debug!("actions: a message was dropped, its action is over");
            return false;
        }
        self.tx.send(encode(message)).await.is_ok()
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

/// One action in flight.
struct Flight {
    task: Id,
    seq: u16,
    kind: Kind,
}

/// One connection's actions in flight. Dropping it aborts them.
pub struct Running<'a> {
    actions: &'a Actions,
    device: &'a str,
    tasks: JoinSet<Acted>,
    flights: Vec<Flight>,
    /// For each busy target, closed when its latest action has ended.
    tails: HashMap<Target, watch::Receiver<()>>,
    bulk: mpsc::Sender<Vec<u8>>,
    bulks: mpsc::Receiver<Vec<u8>>,
    /// Whether the last event was a bulk message, so an answer is due next.
    answer_due: bool,
}

impl<'a> Running<'a> {
    pub fn new(actions: &'a Actions, device: &'a str) -> Self {
        let (bulk, bulks) = mpsc::channel(MAX_RUNNING);
        Running {
            actions,
            device,
            tasks: JoinSet::new(),
            flights: Vec::new(),
            tails: HashMap::new(),
            bulk,
            bulks,
            answer_due: false,
        }
    }

    pub fn is_idle(&self) -> bool {
        self.flights.is_empty()
    }

    /// Takes `act` on, answering at once when it cannot run: a kind with no handler, a home
    /// change without TLS, a ninth action. Otherwise the answer comes from [`Self::next`].
    pub fn start(&mut self, act: Act) -> Option<Acted> {
        let Act { seq, action } = act;
        let device = self.device;
        let refuse = |why: &str, result| {
            log::info!("actions: {device} #{seq} refused: {why}, {result:?}");
            Some(Acted { seq, result })
        };
        let (Some(kind), Some(target)) = (Kind::of(&action), Target::of(&action)) else {
            return refuse("unknown kind", ActResult::Unknown);
        };
        let Some(handler) = self.actions.handler(kind).cloned() else {
            return refuse("no handler", ActResult::Unknown);
        };
        if handler.home && !self.actions.tls {
            return refuse("no TLS", ActResult::NotAllowed);
        }
        if self.flights.len() >= MAX_RUNNING {
            return refuse("too many", ActResult::NotAllowed);
        }
        let until = Instant::now() + kind.within();
        // The place in line is taken here, in arrival order.
        let (done, tail) = watch::channel(());
        self.tails.retain(|_, tail| tail.has_changed().is_ok());
        let before = self.tails.insert(target, tail);
        let over = Arc::new(AtomicBool::new(false));
        let bulk = Bulk {
            tx: self.bulk.clone(),
            over: over.clone(),
        };
        let task = self.tasks.spawn(async move {
            let _done = done;
            let started = AtomicBool::new(false);
            let ran = timeout_at(until, async {
                if let Some(mut before) = before {
                    // Closed when the earlier action has ended.
                    let _ = before.changed().await;
                }
                started.store(true, SeqCst);
                (handler.run)(action, bulk).await
            })
            .await;
            over.store(true, SeqCst);
            let result = match ran {
                Ok(result) => result,
                // The request may have reached the home, so a write cannot say it failed.
                Err(_) if started.load(SeqCst) && !kind.is_read() => ActResult::Unconfirmed,
                Err(_) => ActResult::TimedOut,
            };
            Acted { seq, result }
        });
        self.flights.push(Flight {
            task: task.id(),
            seq,
            kind,
        });
        None
    }

    /// The next thing a handler produced; waits for one, so call it only when not idle. A
    /// queued message comes first, but never twice running while an answer is ready.
    pub async fn next(&mut self) -> Event {
        let answer = Self::answer(&mut self.tasks, &mut self.flights, self.device);
        let bulk = self.bulks.recv();
        tokio::pin!(answer, bulk);
        let event = if self.answer_due {
            tokio::select! {
                biased;
                acted = &mut answer => Event::Answer(acted),
                Some(frame) = &mut bulk => Event::Bulk(frame),
            }
        } else {
            tokio::select! {
                biased;
                Some(frame) = &mut bulk => Event::Bulk(frame),
                acted = &mut answer => Event::Answer(acted),
            }
        };
        self.answer_due = matches!(event, Event::Bulk(_));
        event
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
            let Flight { seq, kind, .. } = flights.remove(at);
            let acted = outcome.unwrap_or_else(|e| failed(device, kind, seq, &e));
            log::info!("actions: {device} {kind:?} #{seq}: {:?}", acted.result);
            return acted;
        }
    }

    /// What handlers have queued, without waiting.
    pub fn queued(&mut self) -> Vec<Vec<u8>> {
        std::iter::from_fn(|| self.bulks.try_recv().ok()).collect()
    }
}

/// The answer for a handler's task that did not finish. A panic is a bug here, not the home's
/// doing, so the device is told it timed out.
fn failed(device: &str, kind: Kind, seq: u16, e: &JoinError) -> Acted {
    if e.is_panic() {
        log::error!("actions: {device} a {kind:?} handler panicked (#{seq}): {e}");
    } else {
        log::debug!("actions: {device} a {kind:?} task was cancelled (#{seq})");
    }
    Acted {
        seq,
        result: ActResult::TimedOut,
    }
}
