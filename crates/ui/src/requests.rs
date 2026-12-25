//! The requests the device has made of the add-on that have no response yet.
//!
//! A tap or an opening page makes a [`Request`], and the link takes it once to send. It is
//! pending until the add-on's [`Response`] arrives or its timeout passes. The response only
//! ends the request: the state the device holds is the truth, so a control returns to what the
//! state says.
//!
//! Timeouts run on the steady clock the link uses (`Instant`), so a step of the wall clock
//! changes none of them. Nothing allocates.

use std::time::{Duration, Instant};

use protocol::{Request, RequestKind, RequestResult, Response};

/// How many requests may be pending at once: a recipe, its photo and two taps. More are
/// pending only while the link is down, when none would get a response.
pub const PENDING_MAX: usize = 4;
/// How long a tap's request is pending. The add-on responds within 10 s of it arriving.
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

#[derive(Clone, Copy)]
struct Pending {
    request: Request,
    expires_at: Instant,
    /// The link has taken the request: it is never taken again.
    sent: bool,
}

/// The pending requests.
#[derive(Default)]
pub struct Requests {
    slots: [Option<Pending>; PENDING_MAX],
    next_seq: u16,
}

impl Requests {
    /// Makes a request at `now`. False when [`PENDING_MAX`] others are pending and this one
    /// is not made. The same request already pending is not sent twice: its response serves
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

    /// The next request to send, for the link: each is given once. One that ended first is
    /// never sent.
    pub fn take_unsent(&mut self) -> Option<Request> {
        let p = self.slots.iter_mut().flatten().find(|p| !p.sent)?;
        p.sent = true;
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
