//! The device's pending requests: those it has made of the add-on that have not ended.
//!
//! One table for both threads. The UI makes a request and later asks whether it is still
//! pending; the session takes the next to write, and ends the one a response is for. A pending
//! request is unsent until the session takes it, then in flight. One is in flight at a time, so
//! the add-on gets them in the order they were made, and one taken is never given again.
//!
//! A response only ends its request: the state the device holds is the truth, so a control
//! returns to what the state says.
//!
//! Times are on the steady clock (`Instant`), so a step of the wall clock changes none of them.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use protocol::{Request, RequestKind, Response};

/// How many requests may be pending at once: the one in flight and three behind it.
const PENDING_MAX: usize = 4;
/// How long a request may wait to be sent: the link is down, or the ones before it are slow. A
/// tap sent later than this would act after its user gave up on it.
const UNSENT_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a request may be in flight. The add-on is to answer every request in less, a
/// failure too, so this passes only when the answer is lost.
const IN_FLIGHT_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Clone, Copy)]
struct Pending {
    request: Request,
    in_flight: bool,
    /// When it times out: unsent, then anew in flight.
    expires_at: Instant,
}

struct Table {
    /// In the order made, with no gaps: only the first can be in flight.
    pending: [Option<Pending>; PENDING_MAX],
    /// Wraps: a number only has to differ among the pending.
    next_seq: u8,
}

impl Table {
    fn iter(&self) -> impl Iterator<Item = &Pending> {
        self.pending.iter().flatten()
    }

    /// Ends the requests `which` names, and says whether there were any.
    fn end(&mut self, which: impl Fn(&Pending) -> bool) -> bool {
        let before = std::mem::replace(&mut self.pending, [None; PENDING_MAX]);
        let mut kept = 0;
        for pending in before.into_iter().flatten().filter(|p| !which(p)) {
            self.pending[kept] = Some(pending);
            kept += 1;
        }
        kept < before.iter().flatten().count()
    }

    fn time_out(&mut self, now: Instant) {
        self.end(|p| p.expires_at <= now);
    }
}

/// The pending requests. A `static`: both threads call it.
pub struct Requests(Mutex<Table>);

impl Requests {
    pub const fn new() -> Requests {
        Requests(Mutex::new(Table {
            pending: [None; PENDING_MAX],
            next_seq: 0,
        }))
    }

    /// Held for a few array steps, never across a write.
    fn lock(&self) -> MutexGuard<'_, Table> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Makes a request at `now`. False when as many are pending as may be, and this one is not
    /// made. The same request already pending is not made twice: it ends for both.
    pub fn request(&self, kind: RequestKind, now: Instant) -> bool {
        let mut table = self.lock();
        table.time_out(now);
        if table.iter().any(|p| p.request.kind == kind) {
            return true;
        }
        let seq = table.next_seq;
        let Some(free) = table.pending.iter_mut().find(|p| p.is_none()) else {
            return false;
        };
        *free = Some(Pending {
            request: Request { seq, kind },
            in_flight: false,
            expires_at: now + UNSENT_TIMEOUT,
        });
        table.next_seq = seq.wrapping_add(1);
        true
    }

    /// Whether the request is pending at `now`: it has no response and has not timed out.
    pub fn is_pending(&self, kind: RequestKind, now: Instant) -> bool {
        let mut table = self.lock();
        table.time_out(now);
        table.iter().any(|p| p.request.kind == kind)
    }

    /// When the first request pending at `now` times out: the UI loop sleeps no longer than
    /// this. It is never in the past, whether or not a session is taking requests.
    pub fn expires_at(&self, now: Instant) -> Option<Instant> {
        let mut table = self.lock();
        table.time_out(now);
        table.iter().map(|p| p.expires_at).min()
    }

    /// The next request to write at `now`, which is then in flight; none while another is.
    pub(crate) fn take(&self, now: Instant) -> Option<Request> {
        let mut table = self.lock();
        table.time_out(now);
        let first = table.pending[0].as_mut().filter(|p| !p.in_flight)?;
        first.in_flight = true;
        first.expires_at = now + IN_FLIGHT_TIMEOUT;
        Some(first.request)
    }

    /// A response came: ends the request in flight if it is for it. A late one is for none.
    pub(crate) fn response(&self, response: Response) -> bool {
        self.lock()
            .end(|p| p.in_flight && p.request.seq == response.seq)
    }

    /// The connection ended: so has the request in flight, whose response cannot come.
    pub(crate) fn closed(&self) -> bool {
        self.lock().end(|p| p.in_flight)
    }
}

impl Default for Requests {
    fn default() -> Self {
        Requests::new()
    }
}

#[cfg(test)]
mod tests {
    use protocol::RequestResult;

    use super::*;

    fn pause(id: u16) -> RequestKind {
        RequestKind::Pause { id }
    }

    fn done(request: Request) -> Response {
        Response {
            seq: request.seq,
            result: RequestResult::Done,
        }
    }

    #[test]
    fn one_is_in_flight_at_a_time_and_they_go_in_the_order_made() {
        let (requests, now) = (Requests::new(), Instant::now());
        for id in 1..=4 {
            assert!(requests.request(pause(id), now));
        }
        // A second tap makes no second request, and a fifth request has no room.
        assert!(requests.request(pause(2), now));
        assert!(!requests.request(pause(5), now));

        let first = requests.take(now).unwrap();
        assert_eq!(first.kind, pause(1));
        assert_eq!(requests.take(now), None);
        assert!(requests.response(done(first)));
        assert!(!requests.is_pending(pause(1), now));
        // The one made now goes after those made before it, whichever slot it got.
        assert!(requests.request(pause(5), now));
        for id in 2..=5 {
            let next = requests.take(now).unwrap();
            assert_eq!(next.kind, pause(id));
            assert_ne!(next.seq, first.seq);
            assert!(requests.response(done(next)));
        }
        assert_eq!(requests.expires_at(now), None);
    }

    #[test]
    fn an_unsent_request_times_out_from_when_made_and_one_in_flight_from_when_sent() {
        let (requests, now) = (Requests::new(), Instant::now());
        let after = |s| now + Duration::from_secs(s);
        requests.request(pause(1), now);
        requests.request(pause(2), after(1));
        assert_eq!(requests.expires_at(now), Some(after(10)));
        let sent = requests.take(after(9)).unwrap();
        // The second is not sent while the first is in flight, and times out unsent.
        assert_eq!(requests.expires_at(after(10)), Some(after(11)));
        assert!(requests.is_pending(pause(2), after(10)));
        // The first has its whole time in flight, from when it was sent.
        assert_eq!(requests.expires_at(after(11)), Some(after(39)));
        assert!(!requests.is_pending(pause(2), after(11)));
        assert!(requests.is_pending(pause(1), after(38)));
        assert_eq!(requests.take(after(39)), None);
        assert!(!requests.is_pending(pause(1), after(39)));
        // Its response after that is for none, not for the one then in flight.
        requests.request(pause(3), after(39));
        requests.take(after(39)).unwrap();
        assert!(!requests.response(done(sent)));
        assert!(requests.is_pending(pause(3), after(39)));
    }

    #[test]
    fn a_closed_connection_ends_the_request_in_flight_and_the_next_is_sent() {
        let (requests, now) = (Requests::new(), Instant::now());
        assert!(!requests.closed());
        requests.request(pause(1), now);
        requests.request(pause(2), now);
        requests.take(now).unwrap();
        assert!(requests.closed());
        assert!(!requests.is_pending(pause(1), now));
        // The one written is never given again: the next connection gets the one after it.
        assert_eq!(requests.take(now).unwrap().kind, pause(2));
    }
}
