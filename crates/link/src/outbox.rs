//! What the UI asks of the add-on, on its way to the wire: a queue of at most eight `Act`s.
//!
//! The UI puts an `Act` in with the time it stops waiting for the answer. The session takes
//! each out and writes it, so an `Act` is written once or not at all, and one whose time has
//! passed is dropped: the link may be down for hours.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use protocol::{Act, FRAME_TARGET, FromDevice, encode_into};

/// How many `Act`s wait at once: the UI's pendings.
pub const SLOTS: usize = 8;

/// The UI's and the link's shared handle on the queue. Cloning shares it.
#[derive(Clone, Debug)]
pub struct Outbox(Arc<Mutex<VecDeque<(Act, Instant)>>>);

impl Outbox {
    pub fn new() -> Outbox {
        let outbox = Outbox(Arc::new(Mutex::new(VecDeque::with_capacity(SLOTS))));
        // Some platforms make a mutex on its first lock: do it now, not on a tap.
        drop(outbox.lock());
        outbox
    }

    /// Queues `act`, to be written before `expires`. `false` when eight wait already. Nothing
    /// is allocated.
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

    /// Hands every waiting `Act`, oldest first, to `send` as an encoded frame. Each is taken
    /// out before `send` is called, and one that expired by `now` is not handed over. Stops
    /// and answers `false` at the first `send` that does (the link is lost); the rest stay.
    pub fn serve(&self, now: Instant, mut send: impl FnMut(&[u8]) -> bool) -> bool {
        let mut frame = [0; FRAME_TARGET];
        loop {
            // The lock is not held while `send` runs.
            let next = self.lock().pop_front();
            let Some((act, expires)) = next else {
                return true;
            };
            if expires <= now {
                continue;
            }
            match encode_into(&FromDevice::Act(act), &mut frame) {
                Ok(len) if send(&frame[..len]) => {}
                Ok(_) => return false,
                Err(e) => log::warn!("dropped an action the wire cannot carry: {e}"),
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
    use protocol::{Action, Read, decode};

    fn act(seq: u16) -> Act {
        Act {
            seq,
            action: Action::Cookbook { held: None },
        }
    }

    fn served(outbox: &Outbox, now: Instant) -> Vec<u16> {
        let mut seqs = Vec::new();
        assert!(outbox.serve(now, |frame| {
            let Ok(Read::Message(FromDevice::Act(act))) = decode::<FromDevice>(frame) else {
                panic!("not an act: {frame:?}");
            };
            seqs.push(act.seq);
            true
        }));
        seqs
    }

    #[test]
    fn acts_are_served_oldest_first_and_once_and_a_ninth_is_refused() {
        let outbox = Outbox::new();
        let later = Instant::now() + Duration::from_secs(60);
        for seq in [5, 3, 9, 1, 2, 4, 6, 7] {
            assert!(outbox.put(act(seq), later));
        }
        assert!(!outbox.put(act(8), later));
        assert_eq!(served(&outbox, Instant::now()), [5, 3, 9, 1, 2, 4, 6, 7]);
        assert_eq!(served(&outbox, Instant::now()), [] as [u16; 0]);
    }

    #[test]
    fn an_expired_act_is_not_written_and_makes_room() {
        let outbox = Outbox::new();
        let now = Instant::now();
        // Eight that expired while the link was down: a ninth still goes in, alone.
        for seq in 0..8 {
            assert!(outbox.put(act(seq), now));
        }
        assert!(outbox.put(act(8), now + Duration::from_secs(60)));
        assert_eq!(served(&outbox, now), [8]);
        // One the session finds expired, at its time exactly.
        assert!(outbox.put(act(9), now + Duration::from_secs(60)));
        assert_eq!(
            served(&outbox, now + Duration::from_secs(60)),
            [] as [u16; 0]
        );
    }

    #[test]
    fn a_lost_link_keeps_what_was_not_taken_and_drops_what_was() {
        let outbox = Outbox::new();
        let later = Instant::now() + Duration::from_secs(60);
        for seq in 1..=3 {
            assert!(outbox.put(act(seq), later));
        }
        let mut offered = 0;
        assert!(!outbox.serve(Instant::now(), |_| {
            offered += 1;
            false
        }));
        assert_eq!(offered, 1);
        assert_eq!(served(&outbox, Instant::now()), [2, 3]);
    }
}
