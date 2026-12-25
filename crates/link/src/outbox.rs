//! What the UI asks of the add-on, on its way to the wire: a queue of at most four `Request`s.
//!
//! The UI puts an `Request` in with the time it expires. The session takes each out and writes it,
//! so an `Request` is written once or not at all, and an expired one is dropped: the link may be
//! down for hours.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use protocol::Request;

/// How many `Request`s wait at once: as many as the UI lets wait (`ui::requests::PENDING_MAX`).
const SLOTS: usize = 4;

/// The UI's and the link's shared handle on the queue. Cloning shares it.
#[derive(Clone)]
pub struct Outbox(Arc<Mutex<VecDeque<(Request, Instant)>>>);

impl Outbox {
    pub fn new() -> Outbox {
        let outbox = Outbox(Arc::new(Mutex::new(VecDeque::with_capacity(SLOTS))));
        // Some platforms make a mutex on its first lock: do it now, not on a tap.
        drop(outbox.lock());
        outbox
    }

    /// Queues `request`. `expires` is the last moment it is worth writing: the end of the UI's wait
    /// for the answer, less the time the add-on needs to give one. `false` when four wait
    /// already. Nothing is allocated.
    #[must_use]
    pub fn put(&self, request: Request, expires: Instant) -> bool {
        let mut waiting = self.lock();
        // With the link down nothing takes them out: make room here too.
        let now = Instant::now();
        waiting.retain(|(_, expires)| *expires > now);
        if waiting.len() == SLOTS {
            return false;
        }
        waiting.push_back((request, expires));
        true
    }

    /// Takes out the oldest `Request` that has not expired, and every expired one before it.
    pub fn take(&self) -> Option<Request> {
        let now = Instant::now();
        let mut waiting = self.lock();
        loop {
            let (request, expires) = waiting.pop_front()?;
            if expires > now {
                return Some(request);
            }
        }
    }

    fn lock(&self) -> MutexGuard<'_, VecDeque<(Request, Instant)>> {
        // A panic elsewhere leaves the queue whole.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Default for Outbox {
    fn default() -> Self {
        Outbox::new()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use protocol::RequestKind;

    fn request(seq: u16) -> Request {
        Request {
            seq,
            kind: RequestKind::Cookbook { held: None },
        }
    }

    fn taken(outbox: &Outbox) -> Vec<u16> {
        std::iter::from_fn(|| outbox.take())
            .map(|request| request.seq)
            .collect()
    }

    #[test]
    fn an_expired_request_is_not_taken_and_makes_room() {
        let outbox = Outbox::new();
        let now = Instant::now();
        // As many as it holds expired while the link was down: one more still goes in, alone.
        for seq in 0..SLOTS as u16 {
            assert!(outbox.put(request(seq), now));
        }
        assert!(outbox.put(request(8), now + Duration::from_secs(60)));
        assert_eq!(taken(&outbox), [8]);
        // One that expires after it is put, then a live one.
        assert!(outbox.put(request(9), Instant::now() + Duration::from_millis(1)));
        assert!(outbox.put(request(10), now + Duration::from_secs(60)));
        std::thread::sleep(Duration::from_millis(2));
        assert_eq!(taken(&outbox), [10]);
    }
}
