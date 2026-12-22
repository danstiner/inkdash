//! The kitchen timers: the add-on's own store of up to four timers, kept in a file, and their
//! four action handlers.
//!
//! The timers are the add-on's own data, not a memo: a restart reads the file back and sends
//! the same state. A running timer holds its end as a UTC instant and a paused one the seconds
//! it has left. Each timer keeps its place of four until it is dismissed, so no row moves. A
//! running timer that has ended stays 12 hours, for the device to show and dismiss, and then
//! goes at the moment it is due, which wakes [`Timers::show`], so a restart finds the panel as it was.
//!
//! [`Timers::show`] puts the timers into the state the devices get. A handler answers `Done`
//! only once that state has been published with its change in it, and the connection sends a
//! published state before an answer.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use protocol::cooking::{DURATION_MAX_S, DURATION_MIN_S, List, STEPS_MAX};
use protocol::{
    ActResult, Action, Kitchen, TIMERS_MAX, Timer, TimerState, ToDevice, UtcMillis, UtcSeconds,
};
use protocol::{Read, decode};
use serde_json::{Value, json};
use tokio::sync::{Mutex as AsyncMutex, watch};

use crate::actions::{Actions, Kind};
use crate::server::{Encoded, try_encode};

/// The timers' file, in the add-on's data directory.
pub const FILE: &str = "kitchen-timers.json";

/// How long a timer that has ended is kept.
pub const KEPT_S: i64 = 12 * 60 * 60;

/// The timers, shared by the handlers and the task that publishes them.
#[derive(Clone)]
pub struct Timers(Arc<Inner>);

struct Inner {
    store: Mutex<Store>,
    /// Where the timers are written on each change; none keeps them in memory only.
    file: Option<PathBuf>,
    now: Box<dyn Fn() -> UtcSeconds + Send + Sync>,
    /// The change count last written, so writes in flight cannot land out of order.
    written: AsyncMutex<u64>,
    /// The store's change count, so [`Timers::show`] builds again.
    stored: watch::Sender<u64>,
    /// The change count of the last state published with the timers in it.
    shown: watch::Sender<u64>,
}

impl Timers {
    /// The timers in `file`, if there is one. A file that is missing means no timers; one that
    /// cannot be read is logged as an error and also means none, and the next change writes over it.
    pub fn open(
        file: Option<PathBuf>,
        now: impl Fn() -> UtcSeconds + Send + Sync + 'static,
    ) -> Self {
        let store = match file.as_deref().map(std::fs::read_to_string) {
            Some(Ok(text)) => Store::parse(&text, now()).unwrap_or_else(|why| {
                log::error!("kitchen: the timers file is not usable ({why}); starting with none");
                Store::default()
            }),
            Some(Err(e)) if e.kind() != std::io::ErrorKind::NotFound => {
                log::error!("kitchen: the timers file cannot be read ({e}); starting with none");
                Store::default()
            }
            _ => Store::default(),
        };
        Timers(Arc::new(Inner {
            store: Mutex::new(store),
            file,
            now: Box::new(now),
            written: AsyncMutex::new(0),
            stored: watch::channel(0).0,
            shown: watch::channel(0).0,
        }))
    }

    /// `actions` with the four timer handlers added. Timers are the add-on's own, so they run
    /// on a link without TLS.
    pub fn handle(&self, actions: Actions) -> Actions {
        let on = |actions: Actions, kind| {
            let timers = self.clone();
            actions.on(kind, false, move |action, _| {
                let timers = timers.clone();
                Box::pin(async move { timers.act(action).await })
            })
        };
        [Kind::StartTimer, Kind::Pause, Kind::Resume, Kind::Dismiss]
            .into_iter()
            .fold(actions, on)
    }

    /// Publishes `base` to `out` with the timers in its state, for as long as `base` lasts.
    /// Nothing is published while `base` has no state. It builds again when `base` or the
    /// timers change, and when a timer is due to go.
    pub async fn show(&self, mut base: watch::Receiver<Encoded>, out: watch::Sender<Encoded>) {
        let mut stored = self.0.stored.subscribe();
        let mut published: Encoded = None;
        loop {
            // Marked first: a change after this builds again.
            let state = base.borrow_and_update().clone();
            stored.borrow_and_update();
            let (timers, count, now, goes) = self.snapshot().await;
            let built = state
                .as_deref()
                .map(|bytes| with_timers(bytes, &timers, now));
            let put = built.as_ref().is_some_and(|(_, put)| *put);
            // The state carries the real time, so a build that differs only in it is not new.
            let bytes = built.map(|(bytes, _)| bytes);
            if !same_but_time(bytes.as_deref(), published.as_deref()) {
                published = bytes.clone();
                out.send_replace(bytes);
            }
            if put {
                self.0.shown.send_replace(count);
            }
            // A clock stepped back makes this wake early, which only builds again.
            let wait = goes.map(|at| {
                let s = (at.0 - now.0).clamp(1, 2 * i64::from(DURATION_MAX_S));
                Duration::from_secs(s.unsigned_abs())
            });
            tokio::select! {
                changed = base.changed() => if changed.is_err() { return },
                _ = stored.changed() => {}
                () = async {
                    match wait {
                        Some(wait) => tokio::time::sleep(wait).await,
                        None => std::future::pending().await,
                    }
                } => {}
            }
        }
    }

    /// The timers now, after dropping those due to go, with the change count they are at, the
    /// time, and when the next running timer is due to go.
    async fn snapshot(&self) -> (Vec<Timer>, u64, UtcSeconds, Option<UtcSeconds>) {
        let now = (self.0.now)();
        let (timers, count, written, goes) = {
            let mut store = self.lock();
            let before = store.count;
            store.prune(now);
            let written = (store.count != before).then(|| store.to_json());
            (store.timers.clone(), store.count, written, store.goes())
        };
        if let Some(json) = written {
            self.write(json, count).await;
        }
        (timers, count, now, goes)
    }

    async fn act(&self, action: Action) -> ActResult {
        let (result, count, written) = {
            let now = (self.0.now)();
            let mut store = self.lock();
            let before = store.count;
            store.prune(now);
            let result = match action {
                Action::StartTimer { key, step, seconds } => store.start(key, step, seconds, now),
                Action::Pause { id } => store.pause(id, now),
                Action::Resume { id } => store.resume(id, now),
                Action::Dismiss { id } => store.dismiss(id),
                _ => ActResult::Unknown,
            };
            let written = (store.count != before).then(|| store.to_json());
            self.0.stored.send_replace(store.count);
            (result, store.count, written)
        };
        if let Some(json) = written {
            self.write(json, count).await;
        }
        if result != ActResult::Done {
            return result;
        }
        let mut shown = self.0.shown.subscribe();
        match shown.wait_for(|shown| *shown >= count).await {
            Ok(_) => ActResult::Done,
            Err(_) => ActResult::Unconfirmed,
        }
    }

    /// Writes the timers as of change `count`, off the runtime's thread, unless a later change
    /// has been written already. A file that cannot be written is logged as an error and the
    /// timers go on in memory.
    async fn write(&self, json: String, count: u64) {
        let Some(file) = self.0.file.clone() else {
            return;
        };
        let mut written = self.0.written.lock().await;
        if count <= *written {
            return;
        }
        let done = tokio::task::spawn_blocking(move || write_file(&file, &json)).await;
        match done {
            Ok(Ok(())) => *written = count,
            Ok(Err(e)) => {
                log::error!(
                    "kitchen: the timers file cannot be written ({e}); a restart loses them"
                );
            }
            Err(e) => log::error!("kitchen: writing the timers file failed ({e})"),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Store> {
        self.0.store.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Whether two encoded states are the same but for their time.
fn same_but_time(a: Option<&[u8]>, b: Option<&[u8]>) -> bool {
    let (Some(a), Some(b)) = (a, b) else {
        return a.is_none() && b.is_none();
    };
    if a == b {
        return true;
    }
    match (decode::<ToDevice>(a), decode::<ToDevice>(b)) {
        (Ok(Read::Message(ToDevice::State(mut a))), Ok(Read::Message(ToDevice::State(b)))) => {
            a.context.now = b.context.now;
            a == b
        }
        _ => false,
    }
}

/// The file at `file` replaced by `text`, durably: the new file is flushed before it takes the
/// old one's name, and the directory after.
fn write_file(file: &Path, text: &str) -> std::io::Result<()> {
    let temp = file.with_extension("json.tmp");
    let mut out = std::fs::File::create(&temp)?;
    out.write_all(text.as_bytes())?;
    out.sync_all()?;
    drop(out);
    std::fs::rename(&temp, file)?;
    let dir = file.parent().filter(|d| !d.as_os_str().is_empty());
    std::fs::File::open(dir.unwrap_or(Path::new(".")))?.sync_all()
}

/// `state` with `timers` in it, made at `now`, and whether it is a state with the timers in.
/// Bytes that are not a state go out as they are, with a warning.
///
/// A running timer may end a day from the state's time at most, and the state has the real
/// time. One that ends later, which a clock stepped back can bring about, is left out of this
/// state and logged, and shows again when the clock allows. The connection stamps the time of
/// sending over this one.
fn with_timers(state: &[u8], timers: &[Timer], now: UtcSeconds) -> (Arc<[u8]>, bool) {
    let Ok(Read::Message(ToDevice::State(mut s))) = decode::<ToDevice>(state) else {
        log::warn!("kitchen: not a state, sent without timers");
        return (state.into(), false);
    };
    let latest = now + i64::from(DURATION_MAX_S);
    let held: Vec<Timer> = timers
        .iter()
        .copied()
        .filter(|t| {
            let late = matches!(t.state, TimerState::Running { ends } if ends > latest);
            if late {
                log::error!("kitchen: timer {} ends over a day from now, left out", t.id);
            }
            !late
        })
        .collect();
    s.context.now = UtcMillis(now.0.saturating_mul(1000));
    s.kitchen = (!held.is_empty()).then_some(Kitchen {
        timers: List::from(&held[..]),
    });
    match try_encode(&ToDevice::State(s)) {
        Some(bytes) => (bytes.into(), true),
        None => {
            log::error!("kitchen: the state with the timers is not valid, sent without them");
            (state.into(), false)
        }
    }
}

/// The timers and what changes them. Each change counts, so what has been published can be
/// told from what has not.
#[derive(Default)]
struct Store {
    timers: Vec<Timer>,
    /// The id of the next timer; ids are not reused until they wrap.
    next_id: u16,
    count: u64,
}

impl Store {
    /// A timer for the chip `key`, unless it has one already, in which case this is done.
    fn start(&mut self, key: u32, step: u8, seconds: u32, now: UtcSeconds) -> ActResult {
        if self.timers.iter().any(|t| t.key == key) {
            return ActResult::Done;
        }
        let Some(place) = (0..TIMERS_MAX as u8).find(|p| self.timers.iter().all(|t| t.place != *p))
        else {
            log::info!("kitchen: a timer was not started: no free place");
            return ActResult::Changed;
        };
        // The device offered a chip the add-on cannot take: what it showed has changed.
        if !(DURATION_MIN_S..=DURATION_MAX_S).contains(&seconds) {
            log::info!("kitchen: a timer was not started: {seconds} s is out of range");
            return ActResult::Changed;
        }
        if usize::from(step) >= STEPS_MAX {
            log::info!("kitchen: a timer was not started: step {step} is past the recipe's steps");
            return ActResult::Changed;
        }
        let id = (self.next_id..=u16::MAX)
            .chain(0..self.next_id)
            .find(|id| self.timers.iter().all(|t| t.id != *id))
            .expect("at most four ids are in use");
        self.next_id = id.wrapping_add(1);
        self.timers.push(Timer {
            id,
            place,
            key,
            step,
            state: TimerState::Running {
                ends: now + i64::from(seconds),
            },
        });
        self.count += 1;
        ActResult::Done
    }

    /// Stops the timer, keeping what is left. One that has ended, or is gone, has changed.
    fn pause(&mut self, id: u16, now: UtcSeconds) -> ActResult {
        let Some(timer) = self.timers.iter_mut().find(|t| t.id == id) else {
            return ActResult::Changed;
        };
        match timer.state {
            TimerState::Paused { .. } => ActResult::Done,
            TimerState::Running { ends } if ends <= now => ActResult::Changed,
            TimerState::Running { ends } => {
                let left_s = u32::try_from(ends.0.saturating_sub(now.0))
                    .map_or(DURATION_MAX_S, |s| s.min(DURATION_MAX_S));
                timer.state = TimerState::Paused { left_s };
                self.count += 1;
                ActResult::Done
            }
        }
    }

    fn resume(&mut self, id: u16, now: UtcSeconds) -> ActResult {
        let Some(timer) = self.timers.iter_mut().find(|t| t.id == id) else {
            return ActResult::Changed;
        };
        if let TimerState::Paused { left_s } = timer.state {
            let ends = now + i64::from(left_s);
            timer.state = TimerState::Running { ends };
            self.count += 1;
        }
        ActResult::Done
    }

    /// A timer already gone is as dismissed as it was asked to be.
    fn dismiss(&mut self, id: u16) -> ActResult {
        let before = self.timers.len();
        self.timers.retain(|t| t.id != id);
        self.count += u64::from(self.timers.len() != before);
        ActResult::Done
    }

    /// Drops timers that ended more than [`KEPT_S`] ago.
    fn prune(&mut self, now: UtcSeconds) {
        let before = self.timers.len();
        self.timers.retain(|t| match t.state {
            TimerState::Running { ends } => ends + KEPT_S > now,
            TimerState::Paused { .. } => true,
        });
        self.count += u64::from(self.timers.len() != before);
    }

    /// When the first running timer is due to be dropped.
    fn goes(&self) -> Option<UtcSeconds> {
        self.timers
            .iter()
            .filter_map(|t| match t.state {
                TimerState::Running { ends } => Some(ends + KEPT_S),
                TimerState::Paused { .. } => None,
            })
            .min()
    }

    /// The same timers always give the same text, so a restart changes nothing.
    fn to_json(&self) -> String {
        let timers: Vec<Value> = self
            .timers
            .iter()
            .map(|t| {
                let (ends, left_s) = match t.state {
                    TimerState::Running { ends } => (Some(ends.0), None),
                    TimerState::Paused { left_s } => (None, Some(left_s)),
                };
                json!({"id": t.id, "place": t.place, "key": t.key, "step": t.step,
                       "ends": ends, "left_s": left_s})
            })
            .collect();
        json!({"next_id": self.next_id, "timers": timers}).to_string()
    }

    /// What [`Self::to_json`] wrote. Anything the state could not carry is refused.
    fn parse(text: &str, now: UtcSeconds) -> Result<Store, String> {
        let root: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
        let number = |v: &Value, field: &str| {
            v.get(field)
                .and_then(Value::as_u64)
                .ok_or_else(|| format!("{field} is missing or not a number"))
        };
        let small = |n: u64| u32::try_from(n).map_err(|_| "a number is too big".to_string());
        let mut store = Store {
            next_id: u16::try_from(number(&root, "next_id")?).map_err(|_| "next_id is too big")?,
            ..Store::default()
        };
        let list = root
            .get("timers")
            .and_then(Value::as_array)
            .ok_or("timers is missing")?;
        for t in list {
            let state = match (t.get("ends").and_then(Value::as_i64), t.get("left_s")) {
                (Some(ends), left) if left.is_none_or(Value::is_null) => TimerState::Running {
                    ends: UtcSeconds(ends),
                },
                (None, Some(_)) => TimerState::Paused {
                    left_s: small(number(t, "left_s")?)?,
                },
                _ => return Err("a timer is neither running nor paused".into()),
            };
            let timer = Timer {
                id: u16::try_from(number(t, "id")?).map_err(|_| "an id is too big")?,
                place: u8::try_from(number(t, "place")?).map_err(|_| "a place is too big")?,
                key: small(number(t, "key")?)?,
                step: u8::try_from(number(t, "step")?).map_err(|_| "a step is too big")?,
                state,
            };
            if matches!(state, TimerState::Running { ends } if ends > now + i64::from(DURATION_MAX_S))
            {
                return Err("a timer ends over a day from now".into());
            }
            store.timers.push(timer);
        }
        // The wire's own rules: places, ids, steps and the time left.
        let kitchen = Kitchen {
            timers: List::from(&store.timers[..]),
        };
        minicbor::to_vec(kitchen).map_err(|e| format!("the timers break the wire's rules: {e}"))?;
        Ok(store)
    }
}
