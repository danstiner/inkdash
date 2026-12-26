//! What the UI asks of the add-on, on its way to the wire: at most four `Request`s.
//!
//! The UI puts a `Request` in with the time it expires. The session takes each out and writes
//! it, so a `Request` is written once or not at all, and an expired one is dropped: the link
//! may be down for hours.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use protocol::Request;

/// How many `Request`s wait at once: as many as the UI lets wait (`ui::requests::PENDING_MAX`).
const SLOTS: usize = 4;

/// The slots the UI's thread fills and the link's empties. Made as a `static`: it holds its
/// slots itself, so nothing is allocated.
pub struct Outbox(Mutex<[Option<(Request, Instant)>; SLOTS]>);

impl Outbox {
    pub const fn new() -> Outbox {
        Outbox(Mutex::new([None; SLOTS]))
    }

    /// Queues `request`. `expires` is the last moment it is worth writing: the end of the UI's
    /// wait for the answer, less the time the add-on needs to give one. `false` when four wait
    /// already.
    #[must_use]
    pub fn put(&self, request: Request, expires: Instant) -> bool {
        let now = Instant::now();
        let mut slots = self.lock();
        // With the link down nothing takes them out: an expired one's slot is free.
        let free = slots
            .iter_mut()
            .find(|slot| !matches!(slot, Some((_, expires)) if *expires > now));
        free.map(|slot| *slot = Some((request, expires))).is_some()
    }

    /// Takes out a `Request` that has not expired, in no promised order.
    pub fn take(&self) -> Option<Request> {
        let now = Instant::now();
        let mut slots = self.lock();
        let mut waiting = slots.iter_mut().filter_map(Option::take);
        let (request, _) = waiting.find(|(_, expires)| *expires > now)?;
        Some(request)
    }

    fn lock(&self) -> MutexGuard<'_, [Option<(Request, Instant)>; SLOTS]> {
        // A panic elsewhere leaves the slots whole.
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

    fn request(seq: u8) -> Request {
        Request {
            seq,
            kind: RequestKind::Cookbook { etag: None },
        }
    }

    fn taken(outbox: &Outbox) -> Vec<u8> {
        std::iter::from_fn(|| outbox.take())
            .map(|request| request.seq)
            .collect()
    }

    #[test]
    fn an_expired_request_is_not_taken_and_makes_room() {
        let outbox = Outbox::new();
        let now = Instant::now();
        // As many as it holds expired while the link was down: one more still goes in, alone.
        for seq in 0..SLOTS as u8 {
            assert!(outbox.put(request(seq), now));
        }
        assert!(outbox.put(request(8), now + Duration::from_secs(60)));
        assert_eq!(taken(&outbox), [8]);
        // Four that wait fill it.
        for seq in 0..SLOTS as u8 {
            assert!(outbox.put(request(seq), now + Duration::from_secs(60)));
        }
        assert!(!outbox.put(request(9), now + Duration::from_secs(60)));
        assert_eq!(taken(&outbox), [0, 1, 2, 3]);
    }
}
