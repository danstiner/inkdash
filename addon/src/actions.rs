//! What a device asks the add-on to do, and the answers.
//!
//! One table maps an action's kind to its handler. A device's actions run side by side, each
//! with its own time from arrival, but one at a time for a target: a second action on a busy
//! target waits its turn, inside its own time. A handler that acts on the home is answered
//! `NotAllowed` on a link without TLS, and never runs.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use protocol::cooking::RecipeId;
use protocol::{Act, ActResult, Acted, Action};
use tokio::sync::Mutex;
use tokio::task::{Id, JoinSet};
use tokio::time::{Instant, timeout_at};

/// How many actions one device may have running; the device itself sends at most eight.
pub const MAX_RUNNING: usize = 8;
/// A write's time from arrival. The device waits twice as long, for the answer to cross.
pub const WRITE_WITHIN: Duration = Duration::from_secs(10);
/// A read's time from arrival.
pub const READ_WITHIN: Duration = Duration::from_secs(30);

/// What a handler returns: the action's answer.
pub type Handled = Pin<Box<dyn Future<Output = ActResult> + Send>>;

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

    fn within(self) -> Duration {
        match self {
            Kind::Cookbook | Kind::Recipe | Kind::Photo => READ_WITHIN,
            _ => WRITE_WITHIN,
        }
    }
}

/// What an action works on; two actions with the same target never run together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Cookbook,
    Recipe(RecipeId),
    Photo(RecipeId),
    /// A recipe step's chip.
    Chip(u32),
    Timer(u16),
}

impl Target {
    fn of(action: &Action) -> Option<Target> {
        Some(match *action {
            Action::Cookbook { .. } => Target::Cookbook,
            Action::Recipe { id, .. } => Target::Recipe(id),
            Action::Photo { id, .. } => Target::Photo(id),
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
    run: Box<dyn Fn(Action) -> Handled + Send + Sync>,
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

    /// Handles `kind` with `run`. `home` says it changes the home. A later `on` for the same
    /// kind is never reached.
    pub fn on(
        mut self,
        kind: Kind,
        home: bool,
        run: impl Fn(Action) -> Handled + Send + Sync + 'static,
    ) -> Self {
        let run = Box::new(run);
        self.table.push((kind, Arc::new(Handler { home, run })));
        self
    }

    /// Handlers with fixed answers, for tests and the bench: a cookbook read works, a recipe
    /// read fails, and a photo never answers.
    pub fn canned(tls: bool) -> Self {
        Actions::new(tls)
            .on(Kind::Cookbook, false, |_| {
                Box::pin(async { ActResult::Done })
            })
            .on(Kind::Recipe, false, |_| Box::pin(async { ActResult::Home }))
            .on(Kind::Photo, false, |_| Box::pin(std::future::pending()))
    }

    fn handler(&self, kind: Kind) -> Option<&Arc<Handler>> {
        self.table.iter().find(|(k, _)| *k == kind).map(|(_, h)| h)
    }
}

/// One running action.
struct Flight {
    task: Id,
    seq: u16,
    target: Target,
    /// Held while the action runs.
    turn: Arc<Mutex<()>>,
}

/// One device's running actions. Dropping it ends them.
pub struct Running<'a> {
    actions: &'a Actions,
    device: &'a str,
    tasks: JoinSet<Acted>,
    flights: Vec<Flight>,
}

impl<'a> Running<'a> {
    pub fn new(actions: &'a Actions, device: &'a str) -> Self {
        Running {
            actions,
            device,
            tasks: JoinSet::new(),
            flights: Vec::new(),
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
        if self.flights.len() >= MAX_RUNNING {
            log::info!("actions: {} {kind:?} refused: too many", self.device);
            return answer(ActResult::NotAllowed);
        }
        let turn = match self.flights.iter().find(|f| f.target == target) {
            Some(busy) => busy.turn.clone(),
            None => Arc::default(),
        };
        let held = turn.clone();
        let until = Instant::now() + kind.within();
        let run = async move {
            let result = timeout_at(until, async {
                let _turn = held.lock().await;
                (handler.run)(action).await
            })
            .await
            .unwrap_or(ActResult::TimedOut);
            Acted { seq, result }
        };
        let task = self.tasks.spawn(run).id();
        self.flights.push(Flight {
            task,
            seq,
            target,
            turn,
        });
        None
    }

    /// The next answer of a running action; waits for one. Call only when not idle.
    pub async fn answered(&mut self) -> Acted {
        loop {
            let Some(joined) = self.tasks.join_next_with_id().await else {
                std::future::pending::<()>().await;
                unreachable!("nothing is running")
            };
            let (task, outcome) = match joined {
                Ok((task, acted)) => (task, Ok(acted)),
                Err(e) => (e.id(), Err(e)),
            };
            let Some(at) = self.flights.iter().position(|f| f.task == task) else {
                continue;
            };
            let flight = self.flights.remove(at);
            let acted = outcome.unwrap_or_else(|e| {
                log::error!("actions: {} a handler failed: {e}", self.device);
                Acted {
                    seq: flight.seq,
                    result: ActResult::Home,
                }
            });
            log::info!("actions: {} answered {:?}", self.device, acted.result);
            return acted;
        }
    }
}
