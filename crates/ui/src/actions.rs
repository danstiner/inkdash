//! Taps that ask the add-on to act, and what each is waiting for.
//!
//! A tap records a pending action, whose [`Act`] the link takes once. The pending ends when
//! the add-on's [`Acted`] arrives, or when its time runs out. The answer only ends the
//! pending: the state the device holds is the truth, so the control returns to what the
//! state says.
//!
//! The waits run on the steady clock the link uses (`Instant`), so a step of the wall clock
//! changes none of them. Nothing allocates.

use std::time::{Duration, Instant};

use protocol::cooking::RecipeId;
use protocol::{Act, ActResult, Acted, Action};

/// How many actions may be pending at once.
pub const PENDING_MAX: usize = 8;
/// How long a write waits for its answer, from the tap. The add-on answers within 10 s of
/// the `Act` arriving.
pub const WRITE_WAIT: Duration = Duration::from_secs(20);
/// How long a read waits. The add-on answers within 30 s.
pub const READ_WAIT: Duration = Duration::from_secs(40);

/// Why a tap was not taken: nothing was recorded.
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
    pub end: End,
}

#[derive(Clone, Copy)]
struct Pending {
    act: Act,
    ends_at: Instant,
    /// The link has taken the `Act`: it is never taken again.
    sent: bool,
}

/// The pending actions.
#[derive(Default)]
pub struct Actions {
    slots: [Option<Pending>; PENDING_MAX],
    next_seq: u16,
}

impl Actions {
    /// Records a tap at `now`.
    pub fn tap(&mut self, action: Action, now: Instant) -> Result<(), Refused> {
        let target = Target::of(&action);
        if self
            .slots
            .iter()
            .flatten()
            .any(|p| Target::of(&p.act.action) == target)
        {
            return Err(Refused::Pending);
        }
        let free = self.slots.iter_mut().find(|s| s.is_none());
        let slot = free.ok_or(Refused::Full)?;
        let seq = self.next_seq;
        self.next_seq = seq.wrapping_add(1);
        *slot = Some(Pending {
            act: Act { seq, action },
            ends_at: now + wait(&action),
            sent: false,
        });
        Ok(())
    }

    /// An `Act` the link has not taken, now taken. A pending that ended first is never sent.
    pub fn take_unsent(&mut self) -> Option<Act> {
        let p = self.slots.iter_mut().flatten().find(|p| !p.sent)?;
        p.sent = true;
        Some(p.act)
    }

    /// Ends the pending the answer is for. A late or repeated answer is for none.
    pub fn acted(&mut self, acted: Acted) -> Option<Ended> {
        self.end(End::Answered(acted.result), |p| p.act.seq == acted.seq)
    }

    /// Ends a pending whose time is up at `now`; call again until it gives `None`.
    pub fn tick(&mut self, now: Instant) -> Option<Ended> {
        self.end(End::Silent, |p| p.ends_at <= now)
    }

    /// When the first pending's time is up: the loop's wait includes it.
    pub fn expires_at(&self) -> Option<Instant> {
        self.slots.iter().flatten().map(|p| p.ends_at).min()
    }

    fn end(&mut self, end: End, which: impl Fn(&Pending) -> bool) -> Option<Ended> {
        let slot = self
            .slots
            .iter_mut()
            .find(|s| s.as_ref().is_some_and(&which))?;
        let action = slot.take()?.act.action;
        Some(Ended { action, end })
    }
}

fn wait(action: &Action) -> Duration {
    match action {
        Action::Cookbook { .. } | Action::Recipe { .. } | Action::Photo { .. } => READ_WAIT,
        _ => WRITE_WAIT,
    }
}

/// What an action is about: two actions on one target never wait at once, as the add-on
/// runs one at a time for a target.
#[derive(PartialEq)]
enum Target {
    Cookbook,
    Recipe(RecipeId),
    Photo(RecipeId),
    Chip(u32),
    Timer(u16),
    Unknown,
}

impl Target {
    fn of(action: &Action) -> Target {
        match *action {
            Action::Cookbook { .. } => Target::Cookbook,
            Action::Recipe { id, .. } => Target::Recipe(id),
            Action::Photo { id, .. } => Target::Photo(id),
            Action::StartTimer { key, .. } => Target::Chip(key),
            Action::Pause { id } | Action::Resume { id } | Action::Dismiss { id } => {
                Target::Timer(id)
            }
            Action::Unknown => Target::Unknown,
        }
    }
}
