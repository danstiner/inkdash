//! Taps that ask the add-on to act, and what each is waiting for.
//!
//! A tap records a pending action and queues its [`Act`] for the link. The pending ends when
//! the add-on's [`Acted`] arrives, or when its time runs out. The answer only ends the
//! pending: the state the device holds is the truth, so the control returns to what the
//! state says. An optimistic [`Mark`] (an ingredient ticked) shows from the tap and is kept
//! or undone by how the pending ended.
//!
//! Everything is made at start and nothing allocates per tap or answer.

use protocol::{Act, ActResult, Acted, Action, UtcSeconds};

/// How many actions may be pending at once.
pub const PENDING_MAX: usize = 8;
/// How long a write may wait for its answer, in seconds.
pub const WRITE_WAIT_S: i64 = 20;
/// How long a read may wait for its answer, in seconds.
pub const READ_WAIT_S: i64 = 40;

/// What an optimistic mark stands for, chosen by the page that shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark(pub u32);

/// Why a tap was not taken. The control stays as it was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// The same action is already waiting for its answer.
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
    ends_at: UtcSeconds,
    /// The link has taken the `Act`: it is never taken again.
    sent: bool,
}

/// The pending actions, and their outbox: the ones the link has not yet taken.
pub struct Actions {
    slots: [Option<Pending>; PENDING_MAX],
    next_seq: u16,
}

impl Default for Actions {
    fn default() -> Self {
        Self::new()
    }
}

impl Actions {
    pub const fn new() -> Self {
        Actions {
            slots: [None; PENDING_MAX],
            next_seq: 0,
        }
    }

    /// Records a tap at `now`, queues its `Act` and returns the number the answer will carry.
    /// A refused tap is logged and changes nothing.
    pub fn tap(
        &mut self,
        action: Action,
        mark: Option<Mark>,
        now: UtcSeconds,
    ) -> Result<u16, Refused> {
        if self.is_pending(&action) {
            return Err(Refused::Pending);
        }
        let Some(place) = self.slots.iter().position(Option::is_none) else {
            log::warn!("tap refused: {PENDING_MAX} actions are pending");
            return Err(Refused::Full);
        };
        let seq = self.fresh_seq();
        self.slots[place] = Some(Pending {
            act: Act { seq, action },
            mark,
            ends_at: UtcSeconds(now.0.saturating_add(wait_s(&action))),
            sent: false,
        });
        Ok(seq)
    }

    /// The next `Act` the link has not taken, now taken: it is not offered again.
    pub fn take_unsent(&mut self) -> Option<Act> {
        let p = self.slots.iter_mut().flatten().find(|p| !p.sent)?;
        p.sent = true;
        Some(p.act)
    }

    /// Ends the pending the answer is for. A late answer, one for a number never sent or one
    /// already answered, changes nothing.
    pub fn acted(&mut self, acted: Acted) -> Option<Ended> {
        let place = self
            .slots
            .iter()
            .position(|s| s.is_some_and(|p| p.act.seq == acted.seq));
        let Some(place) = place else {
            log::debug!("answer {} is for no pending action", acted.seq);
            return None;
        };
        self.end(place, End::Answered(acted.result))
    }

    /// Ends one pending whose time is up at `now`; call again until it gives `None`.
    pub fn tick(&mut self, now: UtcSeconds) -> Option<Ended> {
        let place = self
            .slots
            .iter()
            .position(|s| s.is_some_and(|p| p.ends_at <= now))?;
        self.end(place, End::Silent)
    }

    /// When the first pending's time is up: the loop's wait includes it.
    pub fn expires_at(&self) -> Option<UtcSeconds> {
        self.slots.iter().flatten().map(|p| p.ends_at).min()
    }

    /// Whether `action` is waiting for its answer: its control shows where it is heading.
    pub fn is_pending(&self, action: &Action) -> bool {
        self.slots.iter().flatten().any(|p| p.act.action == *action)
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

fn wait_s(action: &Action) -> i64 {
    match action {
        Action::Cookbook { .. } | Action::Recipe { .. } | Action::Photo { .. } => READ_WAIT_S,
        _ => WRITE_WAIT_S,
    }
}
