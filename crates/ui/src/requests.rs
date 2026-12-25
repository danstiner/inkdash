//! What the device has asked the add-on, and is waiting to hear about.
//!
//! A tap or an opening page asks, and the link takes the [`Request`] once. The wait ends when
//! the add-on's [`Response`] arrives, or when its time runs out. The answer only ends the
//! wait: the state the device holds is the truth, so a control returns to what the state says.
//!
//! The waits run on the steady clock the link uses (`Instant`), so a step of the wall clock
//! changes none of them. Nothing allocates.

use std::time::{Duration, Instant};

use protocol::{Request, RequestKind, RequestResult, Response};

/// How many requests may wait at once: a recipe, its photo and two taps. More wait only
/// while the link is down, when none would be answered.
pub const PENDING_MAX: usize = 4;
/// How long a tap waits for its answer. The add-on answers within 10 s of it arriving.
const TAP_TIMEOUT: Duration = Duration::from_secs(30);
/// How long a read waits. The add-on answers within 30 s.
const READ_TIMEOUT: Duration = Duration::from_secs(40);

/// A request that is no longer waiting, for the page to settle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ended {
    pub kind: RequestKind,
    /// None when no answer came in time.
    pub result: Option<RequestResult>,
}

#[derive(Clone, Copy)]
struct Pending {
    request: Request,
    expires_at: Instant,
    /// The link has taken the request: it is never taken again.
    sent: bool,
}

/// The requests that wait for their answers.
#[derive(Default)]
pub struct Requests {
    slots: [Option<Pending>; PENDING_MAX],
    next_seq: u16,
}

impl Requests {
    /// Asks at `now`. False when [`PENDING_MAX`] others wait and this one is not sent. The
    /// same request already waiting is not sent twice: its answer serves both.
    pub fn ask(&mut self, kind: RequestKind, now: Instant) -> bool {
        if self.slots.iter().flatten().any(|p| p.request.kind == kind) {
            return true;
        }
        let Some(slot) = self.slots.iter_mut().find(|s| s.is_none()) else {
            return false;
        };
        let seq = self.next_seq;
        self.next_seq = seq.wrapping_add(1);
        let timeout = match kind {
            RequestKind::Cookbook { .. }
            | RequestKind::Recipe { .. }
            | RequestKind::Photo { .. } => READ_TIMEOUT,
            _ => TAP_TIMEOUT,
        };
        *slot = Some(Pending {
            request: Request { seq, kind },
            expires_at: now + timeout,
            sent: false,
        });
        true
    }

    /// A request the link has not taken, now taken. One that ended first is never sent.
    pub fn take_unsent(&mut self) -> Option<Request> {
        let p = self.slots.iter_mut().flatten().find(|p| !p.sent)?;
        p.sent = true;
        Some(p.request)
    }

    /// Ends the wait the answer is for. A late or repeated answer is for none.
    pub fn answered(&mut self, response: Response) -> Option<Ended> {
        self.end(Some(response.result), |p| p.request.seq == response.seq)
    }

    /// Ends a wait whose time is up at `now`; call again until it gives `None`.
    pub fn tick(&mut self, now: Instant) -> Option<Ended> {
        self.end(None, |p| p.expires_at <= now)
    }

    /// When the first wait's time is up: the loop's wait includes it.
    pub fn expires_at(&self) -> Option<Instant> {
        self.slots.iter().flatten().map(|p| p.expires_at).min()
    }

    fn end(
        &mut self,
        result: Option<RequestResult>,
        which: impl Fn(&Pending) -> bool,
    ) -> Option<Ended> {
        let slot = self
            .slots
            .iter_mut()
            .find(|s| s.as_ref().is_some_and(&which))?;
        let kind = slot.take()?.request.kind;
        Some(Ended { kind, result })
    }
}
