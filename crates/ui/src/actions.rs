//! Taps that ask the add-on to act, and what each is waiting for.
//!
//! A tap records a pending action and queues its [`Act`] for the link. The pending ends when
//! the add-on's [`Acted`] arrives, or when its time runs out. The answer only ends the
//! pending: the state the device holds is the truth, so the control returns to what the
//! state says. An optimistic [`Mark`] (an ingredient ticked) shows from the tap and is kept
//! or undone by how the pending ended.
//!
//! The waits run on the steady clock the link uses (`Instant`), so a step of the wall clock
//! changes none of them. Everything is made at start and nothing allocates per tap or answer.

use std::time::{Duration, Instant};

use protocol::cooking::RecipeId;
use protocol::{Act, ActResult, Acted, Action};

/// How many actions may be pending at once.
pub const PENDING_MAX: usize = 8;
/// How long a write may wait for its answer.
pub const WRITE_WAIT: Duration = Duration::from_secs(20);
/// How long a read may wait for its answer.
pub const READ_WAIT: Duration = Duration::from_secs(40);

/// What an optimistic mark stands for, chosen by the page that shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark(pub u32);

/// Why a tap was not taken. The control stays as it was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// An action on the same target is already waiting for its answer.
    Pending,
    /// All [`PENDING_MAX`] places are taken.
    Full,
}

/// How a pending ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Answered(ActResult),
    /// No answer in time.
    Silent,
}

/// A pending that has ended, for the page to settle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ended {
    pub action: Action,
    pub mark: Option<Mark>,
    pub end: End,
}

impl Ended {
    /// Whether the mark stays: only a `Done` answer keeps it, anything else undoes it.
    pub fn keeps_mark(&self) -> bool {
        self.end == End::Answered(ActResult::Done)
    }
}

#[derive(Clone, Copy)]
struct Pending {
    act: Act,
    mark: Option<Mark>,
    /// The order of the taps, so the oldest unsent goes out first.
    order: u64,
    ends_at: Instant,
    /// The link has taken the `Act`: it is never taken again.
    sent: bool,
}

/// The pending actions, and their outbox: the ones the link has not yet taken.
pub struct Actions {
    slots: [Option<Pending>; PENDING_MAX],
    next_seq: u16,
    next_order: u64,
}

impl Actions {
    /// `first_seq` is the first number sent. The caller seeds it afresh each boot, from a
    /// random number for example, so an answer from before a restart matches nothing.
    pub const fn new(first_seq: u16) -> Self {
        Actions {
            slots: [None; PENDING_MAX],
            next_seq: first_seq,
            next_order: 0,
        }
    }

    /// Records a tap at `now`, queues its `Act` and returns the number the answer will carry.
    /// A refused tap is logged and changes nothing.
    pub fn tap(
        &mut self,
        action: Action,
        mark: Option<Mark>,
        now: Instant,
    ) -> Result<u16, Refused> {
        if self.is_pending(&action) {
            log::debug!("tap refused: {action:?} is already pending");
            return Err(Refused::Pending);
        }
        let Some(place) = self.slots.iter().position(Option::is_none) else {
            log::warn!("tap refused: {PENDING_MAX} actions are pending");
            return Err(Refused::Full);
        };
        let seq = self.fresh_seq();
        self.next_order += 1;
        self.slots[place] = Some(Pending {
            act: Act { seq, action },
            mark,
            order: self.next_order,
            ends_at: now + wait(&action),
            sent: false,
        });
        Ok(seq)
    }

    /// The next `Act` the link has not taken, now taken: it is not offered again. With it, when
    /// its time is up, after which it is never written.
    pub fn take_unsent(&mut self) -> Option<(Act, Instant)> {
        let p = self
            .slots
            .iter_mut()
            .flatten()
            .filter(|p| !p.sent)
            .min_by_key(|p| p.order)?;
        p.sent = true;
        Some((p.act, p.ends_at))
    }

    /// Ends the sent pending the answer is for. A late answer, one for an `Act` not yet sent
    /// or one already answered, changes nothing.
    pub fn acted(&mut self, acted: Acted) -> Option<Ended> {
        let place = self
            .slots
            .iter()
            .position(|s| s.is_some_and(|p| p.sent && p.act.seq == acted.seq));
        let Some(place) = place else {
            log::debug!("answer {} is for no pending action", acted.seq);
            return None;
        };
        self.end(place, End::Answered(acted.result))
    }

    /// Ends the earliest pending whose time is up at `now`; call again until it gives `None`.
    pub fn tick(&mut self, now: Instant) -> Option<Ended> {
        let place = (0..PENDING_MAX)
            .filter(|&i| self.slots[i].is_some_and(|p| p.ends_at <= now))
            .min_by_key(|&i| self.slots[i].map(|p| p.ends_at))?;
        self.end(place, End::Silent)
    }

    /// When the first pending's time is up: the loop's wait includes it.
    pub fn expires_at(&self) -> Option<Instant> {
        self.slots.iter().flatten().map(|p| p.ends_at).min()
    }

    /// Whether an action on `action`'s target is waiting for its answer: the control shows
    /// where it is heading and takes no press.
    pub fn is_pending(&self, action: &Action) -> bool {
        let target = target(action);
        self.slots
            .iter()
            .flatten()
            .any(|p| self::target(&p.act.action) == target)
    }

    /// Whether `mark` is shown now: its action is pending.
    pub fn marked(&self, mark: Mark) -> bool {
        self.slots.iter().flatten().any(|p| p.mark == Some(mark))
    }

    /// Frees the place, so an ended pending leaves the outbox unsent or not.
    fn end(&mut self, place: usize, end: End) -> Option<Ended> {
        let p = self.slots[place].take()?;
        Some(Ended {
            action: p.act.action,
            mark: p.mark,
            end,
        })
    }

    /// The next number not held by a pending, so an answer never meets two.
    fn fresh_seq(&mut self) -> u16 {
        loop {
            let seq = self.next_seq;
            self.next_seq = seq.wrapping_add(1);
            if !self.slots.iter().flatten().any(|p| p.act.seq == seq) {
                return seq;
            }
        }
    }
}

fn wait(action: &Action) -> Duration {
    match action {
        Action::Cookbook { .. } | Action::Recipe { .. } | Action::Photo { .. } => READ_WAIT,
        _ => WRITE_WAIT,
    }
}

/// What an action is about: two actions on one target never wait at once.
#[derive(PartialEq)]
enum Target {
    Cookbook,
    Recipe(RecipeId),
    Photo(RecipeId),
    Chip(u32),
    Timer(u16),
    Kind(u64),
}

fn target(action: &Action) -> Target {
    match *action {
        Action::Cookbook { .. } => Target::Cookbook,
        Action::Recipe { id, .. } => Target::Recipe(id),
        Action::Photo { id, .. } => Target::Photo(id),
        Action::StartTimer { key, .. } => Target::Chip(key),
        Action::Pause { id } | Action::Resume { id } | Action::Dismiss { id } => Target::Timer(id),
        Action::Unknown { kind } => Target::Kind(kind),
    }
}
