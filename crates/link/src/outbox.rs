//! What the UI asks of the add-on, on its way to the wire: a queue of at most eight `Act`s.
//!
//! The UI puts an `Act` in with the time it expires. The session takes each out and writes it,
//! so an `Act` is written once or not at all, and an expired one is dropped: the link may be
//! down for hours.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use protocol::Act;

/// How many `Act`s wait at once: the UI's pendings.
const SLOTS: usize = 8;

/// The UI's and the link's shared handle on the queue. Cloning shares it.
#[derive(Clone)]
pub struct Outbox(Arc<Mutex<VecDeque<(Act, Instant)>>>);

impl Outbox {
    pub fn new() -> Outbox {
        let outbox = Outbox(Arc::new(Mutex::new(VecDeque::with_capacity(SLOTS))));
        // Some platforms make a mutex on its first lock: do it now, not on a tap.
        drop(outbox.lock());
        outbox
    }

    /// Queues `act`. `expires` is the last moment it is worth writing: the end of the UI's wait
    /// for the answer, less the time the add-on needs to give one. `false` when eight wait
    /// already. Nothing is allocated.
    #[must_use]
    pub fn put(&self, act: Act, expires: Instant) -> bool {
        let mut waiting = self.lock();
        // With the link down nothing takes them out: make room here too.
        let now = Instant::now();
        waiting.retain(|(_, expires)| *expires > now);
        if waiting.len() == SLOTS {
            return false;
        }
        waiting.push_back((act, expires));
        true
    }

    /// Takes out the oldest `Act` that has not expired, and every expired one before it.
    pub fn take(&self) -> Option<Act> {
        let now = Instant::now();
        let mut waiting = self.lock();
        loop {
            let (act, expires) = waiting.pop_front()?;
            if expires > now {
                return Some(act);
            }
        }
    }

    fn lock(&self) -> MutexGuard<'_, VecDeque<(Act, Instant)>> {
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
    use protocol::Action;

    fn act(seq: u16) -> Act {
        Act {
            seq,
            action: Action::Cookbook { held: None },
        }
    }

    fn taken(outbox: &Outbox) -> Vec<u16> {
        std::iter::from_fn(|| outbox.take())
            .map(|act| act.seq)
            .collect()
    }

    #[test]
    fn acts_are_taken_oldest_first_and_once_and_a_ninth_is_refused() {
        let outbox = Outbox::new();
        let later = Instant::now() + Duration::from_secs(60);
        for seq in [5, 3, 9, 1, 2, 4, 6, 7] {
            assert!(outbox.put(act(seq), later));
        }
        assert!(!outbox.put(act(8), later));
        assert_eq!(taken(&outbox), [5, 3, 9, 1, 2, 4, 6, 7]);
        assert_eq!(taken(&outbox), [] as [u16; 0]);
    }

    #[test]
    fn an_expired_act_is_not_taken_and_makes_room() {
        let outbox = Outbox::new();
        let now = Instant::now();
        // Eight that expired while the link was down: a ninth still goes in, alone.
        for seq in 0..8 {
            assert!(outbox.put(act(seq), now));
        }
        assert!(outbox.put(act(8), now + Duration::from_secs(60)));
        assert_eq!(taken(&outbox), [8]);
        // One that expires after it is put, then a live one.
        assert!(outbox.put(act(9), Instant::now() + Duration::from_millis(1)));
        assert!(outbox.put(act(10), now + Duration::from_secs(60)));
        std::thread::sleep(Duration::from_millis(2));
        assert_eq!(taken(&outbox), [10]);
    }
}
