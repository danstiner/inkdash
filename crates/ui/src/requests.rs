//! The requests the device has made of the add-on that have no response yet.
//!
//! A tap or an opening page makes a [`Request`], and the link takes it once to send: this
//! table is the only place a request waits. One is in flight at a time: the next is sent when
//! the one before has its response or has timed out. It is
//! pending until the add-on's [`Response`] arrives or its timeout passes. The response only
//! ends the request: the state the device holds is the truth, so a control returns to what the
//! state says.
//!
//! Timeouts run on the steady clock the link uses (`Instant`), so a step of the wall clock
//! changes none of them. Nothing allocates.

use std::time::{Duration, Instant};

use protocol::{Request, RequestKind, RequestResult, Response};

/// How many requests may be pending at once: the one in flight and three taps behind it.
const PENDING_MAX: usize = 4;
/// How long a tap's request is pending, from the tap. The add-on responds within 10 s of it
/// arriving.
const TAP_TIMEOUT: Duration = Duration::from_secs(30);
/// How long a read is pending. The add-on responds within 30 s.
const READ_TIMEOUT: Duration = Duration::from_secs(40);

/// A request that is no longer pending, for the page to settle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ended {
    pub kind: RequestKind,
    /// None when it timed out.
    pub result: Option<RequestResult>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    /// Made, and not yet given to the link.
    Unsent,
    /// Given to the link: it is never given again.
    Sent,
}

#[derive(Clone, Copy)]
struct PendingRequest {
    request: Request,
    expires_at: Instant,
    state: State,
}

/// The pending requests.
#[derive(Default)]
pub struct Requests {
    slots: [Option<PendingRequest>; PENDING_MAX],
    /// Wraps: a number only has to differ among the pending.
    next_seq: u8,
}

impl Requests {
    /// Makes a request at `now`. False when as many are pending as the table holds and this
    /// one is not made. The same request already pending is not sent twice: its response serves
    /// both.
    pub fn request(&mut self, kind: RequestKind, now: Instant) -> bool {
        if self.slots.iter().flatten().any(|p| p.request.kind == kind) {
            return true;
        }
        let Some(slot) = self.slots.iter_mut().find(|s| s.is_none()) else {
            return false;
        };
        let seq = self.next_seq;
        self.next_seq = seq.wrapping_add(1);
        let timeout = match kind {
            RequestKind::Cookbook { .. } | RequestKind::Recipe { .. } => READ_TIMEOUT,
            _ => TAP_TIMEOUT,
        };
        *slot = Some(PendingRequest {
            request: Request { seq, kind },
            expires_at: now + timeout,
            state: State::Unsent,
        });
        true
    }

    /// The next request to send at `now`, for the link: the oldest, and none while one is in
    /// flight, so the add-on gets them in the order they were made. Each is given once. One
    /// that ended first is never sent, nor one whose time has passed: the link may have been
    /// down since.
    pub fn take_unsent(&mut self, now: Instant) -> Option<Request> {
        let next = self.next_seq;
        let live = || self.slots.iter().flatten().filter(|p| p.expires_at > now);
        if live().any(|p| p.state == State::Sent) {
            return None;
        }
        let pending = self.slots.iter_mut().flatten();
        let unsent = pending.filter(|p| p.state == State::Unsent && p.expires_at > now);
        // Numbers wrap: the oldest is the furthest behind the next.
        let p = unsent.max_by_key(|p| next.wrapping_sub(p.request.seq))?;
        p.state = State::Sent;
        Some(p.request)
    }

    /// A response came: ends the request it is for. A late or repeated one is for none.
    pub fn response(&mut self, response: Response) -> Option<Ended> {
        self.end(Some(response.result), |p| p.request.seq == response.seq)
    }

    /// Ends a request that has timed out at `now`; call again until it gives `None`.
    pub fn tick(&mut self, now: Instant) -> Option<Ended> {
        self.end(None, |p| p.expires_at <= now)
    }

    /// When the first request times out: the loop sleeps no longer than this.
    pub fn expires_at(&self) -> Option<Instant> {
        self.slots.iter().flatten().map(|p| p.expires_at).min()
    }

    fn end(
        &mut self,
        result: Option<RequestResult>,
        which: impl Fn(&PendingRequest) -> bool,
    ) -> Option<Ended> {
        let slot = self
            .slots
            .iter_mut()
            .find(|s| s.as_ref().is_some_and(&which))?;
        let kind = slot.take()?.request.kind;
        Some(Ended { kind, result })
    }
}
