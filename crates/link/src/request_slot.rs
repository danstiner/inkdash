//! The one request the device has made of the add-on, from the tap to its result.
//!
//! One slot for both threads. The UI makes a request and later takes it back, ended, with the
//! add-on's result. In between the session takes it once to write, and its response, or the end
//! of its connection, ends it. No other request is made until the UI has taken this one, so
//! there is no queue: a tap in that time does nothing.
//!
//! Times are on the steady clock (`Instant`), so a step of the wall clock changes none of them.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use protocol::{Request, RequestKind, RequestResult, Response};

/// How long a request may wait to be sent, which is while the link is down. A tap sent later
/// than this would act after its user gave up on it.
const UNSENT_TIMEOUT: Duration = Duration::from_secs(3);
/// How long a request may be in flight. The add-on is to answer every request in less, a
/// failure too, so this passes only when the answer is lost.
const IN_FLIGHT_TIMEOUT: Duration = Duration::from_secs(10);

/// A request that has ended, for the UI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ended {
    pub kind: RequestKind,
    /// The add-on's result, or `None` when none came: the request was not sent in time, got no
    /// response in time, or its connection ended.
    pub result: Option<RequestResult>,
}

#[derive(Clone, Copy)]
enum State {
    Empty,
    Pending {
        request: Request,
        /// Taken by the session: it is never given again.
        sent: bool,
        /// When it times out: unsent, then anew in flight.
        expires_at: Instant,
    },
    Ended(Ended),
}

struct Slot {
    state: State,
    /// Wraps: a number only has to differ from that of a request whose response may still come.
    next_seq: u8,
}

impl Slot {
    /// Ends the pending request without a result, if `which` says so of whether it was sent.
    fn end(&mut self, which: impl FnOnce(bool, Instant) -> bool) -> bool {
        let State::Pending {
            request,
            sent,
            expires_at,
        } = self.state
        else {
            return false;
        };
        let ends = which(sent, expires_at);
        if ends {
            self.state = State::Ended(Ended {
                kind: request.kind,
                result: None,
            });
        }
        ends
    }

    fn time_out(&mut self, now: Instant) {
        self.end(|_, expires_at| expires_at <= now);
    }
}

/// The request slot. A `static`: both threads call it.
pub struct RequestSlot(Mutex<Slot>);

impl RequestSlot {
    pub const fn new() -> RequestSlot {
        RequestSlot(Mutex::new(Slot {
            state: State::Empty,
            next_seq: 0,
        }))
    }

    /// Held for a few steps, never across a write.
    fn lock(&self) -> MutexGuard<'_, Slot> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Makes a request at `now`. False, and nothing is made, while the slot holds one: also one
    /// that has ended and the UI has not taken, or a result dropped here would leave its control
    /// pressed for ever.
    pub fn request(&self, kind: RequestKind, now: Instant) -> bool {
        let mut slot = self.lock();
        if !matches!(slot.state, State::Empty) {
            return false;
        }
        let seq = slot.next_seq;
        slot.next_seq = seq.wrapping_add(1);
        slot.state = State::Pending {
            request: Request { seq, kind },
            sent: false,
            expires_at: now + UNSENT_TIMEOUT,
        };
        true
    }

    /// Takes the request if it has ended by `now`, which empties the slot.
    pub fn take_ended(&self, now: Instant) -> Option<Ended> {
        let mut slot = self.lock();
        slot.time_out(now);
        let State::Ended(ended) = slot.state else {
            return None;
        };
        slot.state = State::Empty;
        Some(ended)
    }

    /// When the request times out, if it has not ended: the UI loop sleeps no longer than this,
    /// then calls [`take_ended`](Self::take_ended).
    pub fn expires_at(&self) -> Option<Instant> {
        match self.lock().state {
            State::Pending { expires_at, .. } => Some(expires_at),
            _ => None,
        }
    }

    /// The request to write at `now`, which is then in flight. Given once.
    pub(crate) fn take_unsent(&self, now: Instant) -> Option<Request> {
        let mut slot = self.lock();
        slot.time_out(now);
        let State::Pending {
            request,
            sent: sent @ false,
            expires_at,
        } = &mut slot.state
        else {
            return None;
        };
        *sent = true;
        *expires_at = now + IN_FLIGHT_TIMEOUT;
        Some(*request)
    }

    /// The request in flight.
    pub(crate) fn in_flight(&self) -> Option<RequestKind> {
        match self.lock().state {
            State::Pending {
                request,
                sent: true,
                ..
            } => Some(request.kind),
            _ => None,
        }
    }

    /// A response came: ends the request in flight if it is for it. A late one is for none.
    pub(crate) fn response(&self, response: Response) -> bool {
        let mut slot = self.lock();
        let State::Pending {
            request,
            sent: true,
            ..
        } = slot.state
        else {
            return false;
        };
        let ours = request.seq == response.seq;
        if ours {
            slot.state = State::Ended(Ended {
                kind: request.kind,
                result: Some(response.result),
            });
        }
        ours
    }

    /// The connection ended: so has the request in flight, whose response cannot come.
    pub(crate) fn closed(&self) -> bool {
        self.lock().end(|sent, _| sent)
    }
}

impl Default for RequestSlot {
    fn default() -> Self {
        RequestSlot::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pause(id: u16) -> RequestKind {
        RequestKind::Pause { id }
    }

    fn response(request: Request, result: RequestResult) -> Response {
        Response {
            seq: request.seq,
            result,
        }
    }

    fn ended(kind: RequestKind, result: Option<RequestResult>) -> Option<Ended> {
        Some(Ended { kind, result })
    }

    #[test]
    fn one_request_at_a_time_is_written_once_and_ends_with_its_result() {
        let (slot, now) = (RequestSlot::new(), Instant::now());
        assert!(slot.request(pause(1), now));
        // A tap while one is unsent or in flight makes nothing.
        assert!(!slot.request(pause(2), now));
        let sent = slot.take_unsent(now).unwrap();
        assert_eq!(sent.kind, pause(1));
        assert_eq!(slot.take_unsent(now), None);
        assert!(!slot.request(pause(2), now));
        assert_eq!(slot.take_ended(now), None);

        assert!(slot.response(response(sent, RequestResult::NotAllowed)));
        // Nor while its result waits for the UI: the result is not dropped.
        assert!(!slot.request(pause(2), now));
        let result = Some(RequestResult::NotAllowed);
        assert_eq!(slot.take_ended(now), ended(pause(1), result));
        assert_eq!(slot.take_ended(now), None);
        assert!(slot.request(pause(2), now));
        assert_ne!(slot.take_unsent(now).unwrap().seq, sent.seq);
    }

    #[test]
    fn an_unsent_request_times_out_from_when_made_and_one_in_flight_from_when_sent() {
        let (slot, now) = (RequestSlot::new(), Instant::now());
        let after = |s| now + Duration::from_secs(s);
        slot.request(pause(1), now);
        assert_eq!(slot.expires_at(), Some(after(3)));
        // Sent late, it still has its whole time in flight.
        let sent = slot.take_unsent(after(2)).unwrap();
        assert_eq!(slot.expires_at(), Some(after(12)));
        assert_eq!(slot.take_ended(after(11)), None);
        assert_eq!(slot.take_ended(after(12)), ended(pause(1), None));

        // One not sent in time is never written.
        slot.request(pause(2), after(12));
        assert_eq!(slot.take_ended(after(14)), None);
        assert_eq!(slot.take_unsent(after(15)), None);
        assert_eq!(slot.take_ended(after(15)), ended(pause(2), None));

        // The first one's response, come late, does not end the one then in flight.
        slot.request(pause(3), after(15));
        slot.take_unsent(after(15)).unwrap();
        assert!(!slot.response(response(sent, RequestResult::Done)));
        assert_eq!(slot.take_ended(after(15)), None);
    }

    #[test]
    fn a_closed_connection_ends_the_request_in_flight_and_leaves_one_unsent() {
        let (slot, now) = (RequestSlot::new(), Instant::now());
        slot.request(pause(1), now);
        // Unsent, it waits for the next connection.
        assert!(!slot.closed());
        slot.take_unsent(now).unwrap();
        assert!(slot.closed());
        // Written once: the next connection gets nothing, and the UI is told.
        assert_eq!(slot.take_unsent(now), None);
        assert_eq!(slot.take_ended(now), ended(pause(1), None));
    }
}
