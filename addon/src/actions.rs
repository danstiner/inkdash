//! What a device asks the add-on to do, and the answers.
//!
//! One table maps an action's kind to its handler. A device's actions run side by side, each
//! with its own deadline from arrival, but one at a time for a target: a second action on a
//! busy target waits its turn, inside its own deadline. A handler that acts on the home is
//! answered `NotAllowed` on a link without TLS, and never runs.
//!
//! Every handler is bounded. At its deadline (10 s for a write, 30 s for a read) its future is
//! dropped and the action is answered: a read `TimedOut`; a write `Unconfirmed`, since its
//! request may already have reached the home, or `TimedOut` if it never started. `Unconfirmed` says the home *may* have taken the
//! request, not that it did. So a call to
//! the home must take the deadline, as the service call's `within` does. Handlers run in the
//! connection's own tasks and end with it: nothing outlives the connection. The order per target
//! and the cap are per connection; the server does not end a device's older connection when it
//! connects again, so after a reconnect an old and a new action may overlap, which the keyed,
//! idempotent write handlers make harmless.
//!
//! The device never sends an `Act` again, but a user's second tap is a new one. A write handler
//! must therefore be idempotent by what it names: a `StartTimer` whose chip key already has a
//! timer answers as done.
//!
//! A handler sends its bulk messages through its [`Bulk`]. The connection writes them, and any
//! state already published, before the `Acted`. `Done` means the change is visible, so a handler
//! that changes the house must itself wait until its change shows in the published state before
//! it returns `Done`.

use std::collections::VecDeque;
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
    /// cookbook and works, and a recipe read and a photo read fail.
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
            .on(Kind::Photo, false, |_, _| {
                Box::pin(async { ActResult::Home })
            })
    }

    fn handler(&self, kind: Kind) -> Option<&Arc<Handler>> {
        self.table.iter().find(|(k, _)| *k == kind).map(|(_, h)| h)
    }
}

struct Handler {
    /// Whether it changes the home, which a link without TLS does not allow.
    home: bool,
    run: Box<dyn Fn(Action, Bulk) -> Handled + Send + Sync>,
}

/// What a handler returns: the action's answer.
pub type Handled = Pin<Box<dyn Future<Output = ActResult> + Send>>;

/// One action in flight.
struct Flight {
    task: Id,
    seq: u16,
    kind: Kind,
    target: Target,
    end: Arc<End>,
    /// Whether the handler began, so a request may have reached the home.
    started: Arc<AtomicBool>,
    /// Closed when the action's task has ended.
    tail: watch::Receiver<()>,
}

/// One connection's actions in flight. Dropping it aborts them.
pub struct Running<'a> {
    actions: &'a Actions,
    device: &'a str,
    tasks: JoinSet<Acted>,
    flights: Vec<Flight>,
    bulk: mpsc::Sender<Queued>,
    bulks: mpsc::Receiver<Queued>,
    /// Queued messages of actions still running.
    held: Vec<Queued>,
    /// Messages of ended actions, to go out before the answer.
    ready: VecDeque<Vec<u8>>,
}

impl<'a> Running<'a> {
    pub fn new(actions: &'a Actions, device: &'a str) -> Self {
        let (bulk, bulks) = mpsc::channel(MAX_RUNNING);
        Running {
            actions,
            device,
            tasks: JoinSet::new(),
            flights: Vec::new(),
            bulk,
            bulks,
            held: Vec::new(),
            ready: VecDeque::new(),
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
        // An action that has ended but whose answer is not yet taken no longer counts.
        let running = self
            .flights
            .iter()
            .filter(|f| !f.end.over.load(SeqCst))
            .count();
        if running >= MAX_RUNNING {
            // No answer came, which is not a refusal for good.
            log::warn!("actions: {device} #{seq} {kind:?}: too many in flight");
            return Some(Acted {
                seq,
                result: ActResult::TimedOut,
            });
        }
        let until = Instant::now() + kind.within();
        // The place in line is taken here, in arrival order: an action waits for every earlier
        // one on its target, so a waiter that gives up leaves no gap.
        let (done, tail) = watch::channel(());
        let before: Vec<_> = self
            .flights
            .iter()
            .filter(|f| f.target == target)
            .map(|f| f.tail.clone())
            .collect();
        let started = Arc::new(AtomicBool::new(false));
        let began = started.clone();
        let end = Arc::new(End::default());
        let bulk = Bulk {
            tx: self.bulk.clone(),
            end: end.clone(),
        };
        let ends = Ends(end.clone());
        let task = self.tasks.spawn(async move {
            let _done = done;
            let ends = ends;
            let ran = timeout_at(until, async {
                for mut earlier in before {
                    // Closed when that action's task has ended.
                    let _ = earlier.changed().await;
                }
                began.store(true, SeqCst);
                (handler.run)(action, bulk).await
            })
            .await;
            let result = match ran {
                Ok(result) => result,
                // The request may have reached the home, so a write cannot say it failed.
                Err(_) if began.load(SeqCst) && !kind.is_read() => ActResult::Unconfirmed,
                Err(_) => ActResult::TimedOut,
            };
            ends.0.done.store(result == ActResult::Done, SeqCst);
            Acted { seq, result }
        });
        self.flights.push(Flight {
            task: task.id(),
            seq,
            kind,
            target,
            end,
            started,
            tail,
        });
        None
    }

    /// The next answer; waits for one, so call it only when not idle. What a handler queued is
    /// held until its action ends: kept if it ended `Done` and sent ahead of the answer, dropped
    /// otherwise, so the device never takes a cut-off read's partial data as current.
    pub async fn next(&mut self) -> Acted {
        let answered = {
            let answer = Self::answer(&mut self.tasks, &mut self.flights, self.device);
            tokio::pin!(answer);
            loop {
                tokio::select! {
                    answered = &mut answer => break answered,
                    Some((end, frame)) = self.bulks.recv() => {
                        if !end.sealed.load(SeqCst) {
                            self.held.push((end, frame));
                        }
                    }
                }
            }
        };
        let (acted, flight) = answered;
        while let Ok((end, frame)) = self.bulks.try_recv() {
            if !end.sealed.load(SeqCst) {
                self.held.push((end, frame));
            }
        }
        // An ended action's frames go ahead of its answer if it was `Done`, else are dropped;
        // a running action's stay held.
        for (end, frame) in std::mem::take(&mut self.held) {
            if !end.over.load(SeqCst) {
                self.held.push((end, frame));
            } else if end.done.load(SeqCst) {
                self.ready.push_back(frame);
            }
        }
        flight.end.sealed.store(true, SeqCst);
        acted
    }

    async fn answer(
        tasks: &mut JoinSet<Acted>,
        flights: &mut Vec<Flight>,
        device: &str,
    ) -> (Acted, Flight) {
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
            let acted = outcome.unwrap_or_else(|e| failed(device, &flight, &e));
            log::info!(
                "actions: {device} {:?} #{}: {:?}",
                flight.kind,
                flight.seq,
                acted.result
            );
            return (acted, flight);
        }
    }

    /// The messages to send before the answers just taken.
    pub fn queued(&mut self) -> Vec<Vec<u8>> {
        self.ready.drain(..).collect()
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

/// How one action's messages are told apart: whether it has ended, whether it ended `Done`,
/// and whether its answer has been taken.
#[derive(Default)]
struct End {
    over: AtomicBool,
    done: AtomicBool,
    sealed: AtomicBool,
}

impl End {
    /// Whether the action has ended or been answered, so it takes no more messages.
    fn closed(&self) -> bool {
        self.sealed.load(SeqCst) || self.over.load(SeqCst)
    }
}

/// Ends its action when dropped, so a panic ends it too.
struct Ends(Arc<End>);

impl Drop for Ends {
    fn drop(&mut self) {
        self.0.over.store(true, SeqCst);
    }
}

type Queued = (Arc<End>, Vec<u8>);

/// A handler's way to send a message to its device, ahead of its answer. It belongs to one
/// action and stops accepting when that action is over; what it queued is dropped unless the
/// action ends `Done`.
#[derive(Clone)]
pub struct Bulk {
    tx: mpsc::Sender<Queued>,
    end: Arc<End>,
}

impl Bulk {
    /// Queues `message` for the device; false when its action is over.
    pub async fn send(&self, message: &ToDevice<'_>) -> bool {
        self.send_frame(encode(message)).await
    }

    /// Queues a `frame` that is already encoded; false when its action is over.
    pub async fn send_frame(&self, frame: Vec<u8>) -> bool {
        if self.end.closed() {
            log::debug!("actions: a message was dropped, its action is over");
            return false;
        }
        let sent = self.tx.send((self.end.clone(), frame)).await;
        // The action may have ended while this waited; the connection drops the message then.
        sent.is_ok() && !self.end.over.load(SeqCst)
    }
}

/// The answer for a handler's task that did not finish. A panic is a bug here, not the home's
/// doing: a write that had started may have reached the home, so it is `Unconfirmed`, and
/// anything else is told it timed out.
fn failed(device: &str, flight: &Flight, e: &JoinError) -> Acted {
    let Flight { seq, kind, .. } = *flight;
    let started_write = flight.started.load(SeqCst) && !kind.is_read();
    let result = if e.is_panic() {
        log::error!("actions: {device} a {kind:?} handler panicked (#{seq}): {e}");
        if started_write {
            ActResult::Unconfirmed
        } else {
            ActResult::TimedOut
        }
    } else {
        log::debug!("actions: {device} a {kind:?} task was cancelled (#{seq})");
        ActResult::TimedOut
    };
    Acted { seq, result }
}
