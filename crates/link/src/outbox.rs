//! What the UI asks of the add-on, on its way to the wire: eight encoded `Act`s under one
//! lock, made at start.
//!
//! The UI puts an `Act` in; the session takes entries out and writes them on every pass and
//! between an update's chunks. An entry leaves the outbox when the session takes it, so an `Act`
//! is written once or not at all. The UI takes back one whose pending ended under the same lock,
//! so a late one is never written. An entry also carries the time its action expires, and one
//! past it is dropped instead of written: the link may be down for hours.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use protocol::{Act, FRAME_TARGET, FromDevice, encode_into};

/// How many `Act`s wait at once: the UI's pendings.
pub const SLOTS: usize = 8;

/// Why `put` kept an `Act` out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// All eight places are taken.
    Full,
    /// An `Act` with this `seq` already waits.
    Waiting,
    /// The wire may not carry it.
    Invalid,
}

/// The UI's and the link's shared handle on the outbox. Cloning shares it.
#[derive(Clone, Debug)]
pub struct Outbox(Arc<Mutex<Entries>>);

#[derive(Debug, Default)]
struct Entries {
    /// Counts puts, so the oldest waiting entry goes first.
    puts: u64,
    slots: [Option<Entry>; SLOTS],
}

#[derive(Debug)]
struct Entry {
    seq: u16,
    put: u64,
    expires: Instant,
    len: usize,
    bytes: [u8; FRAME_TARGET],
}

impl Outbox {
    pub fn new() -> Outbox {
        let outbox = Outbox(Arc::default());
        // Some platforms make a mutex on its first lock: do it now, not on a tap.
        drop(outbox.lock());
        outbox
    }

    /// Encodes `act` into a free place. Nothing is allocated. `expires` is when its pending
    /// ends: `serve` never writes it after. The caller owns the uniqueness of `seq` from the `put`
    /// until the `Acted` for it arrives or the pending ends; only a `seq` that still waits here
    /// is refused.
    pub fn put(&self, act: Act, expires: Instant) -> Result<(), Refused> {
        let mut entries = self.lock();
        if entries.waiting(act.seq) {
            return Err(Refused::Waiting);
        }
        let puts = entries.puts;
        let slot = entries
            .slots
            .iter_mut()
            .find(|slot| slot.is_none())
            .ok_or(Refused::Full)?;
        let mut bytes = [0; FRAME_TARGET];
        let len = encode_into(&FromDevice::Act(act), &mut bytes).map_err(|_| Refused::Invalid)?;
        *slot = Some(Entry {
            seq: act.seq,
            put: puts,
            expires,
            len,
            bytes,
        });
        entries.puts += 1;
        Ok(())
    }

    /// Takes back the `Act` numbered `seq` if it has not been written. `false` means it was
    /// taken for writing already, or never waited: the session may have written it.
    pub fn cancel(&self, seq: u16) -> bool {
        let mut entries = self.lock();
        match entries
            .slots
            .iter_mut()
            .find(|s| s.as_ref().is_some_and(|e| e.seq == seq))
        {
            Some(slot) => {
                *slot = None;
                true
            }
            None => false,
        }
    }

    /// How many `Act`s wait.
    pub fn len(&self) -> usize {
        self.lock().slots.iter().flatten().count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Hands every waiting `Act`, oldest first, to `send` as an encoded frame, and removes each
    /// before `send` is called, so none is ever offered twice. One that expired by `now` is
    /// removed and not handed over. The lock is not held while `send`
    /// runs. Stops at the first `send` that answers `false` (the link is lost) and answers
    /// `false`; the entries not yet taken stay.
    pub fn serve(&self, now: Instant, mut send: impl FnMut(&[u8]) -> bool) -> bool {
        let mut frame = [0; FRAME_TARGET];
        while let Some(len) = self.take(now, &mut frame) {
            if !send(&frame[..len]) {
                return false;
            }
        }
        true
    }

    fn take(&self, now: Instant, frame: &mut [u8; FRAME_TARGET]) -> Option<usize> {
        let mut entries = self.lock();
        for slot in &mut entries.slots {
            if slot.as_ref().is_some_and(|e| e.expires <= now) {
                *slot = None;
            }
        }
        let slot = entries
            .slots
            .iter_mut()
            .filter(|slot| slot.is_some())
            .min_by_key(|slot| slot.as_ref().map(|e| e.put))?;
        let entry = slot.take()?;
        *frame = entry.bytes;
        Some(entry.len)
    }

    fn lock(&self) -> MutexGuard<'_, Entries> {
        // A panic elsewhere leaves the entries whole: each change is one assignment.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Default for Outbox {
    fn default() -> Self {
        Outbox::new()
    }
}

impl Entries {
    fn waiting(&self, seq: u16) -> bool {
        self.slots.iter().flatten().any(|e| e.seq == seq)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::{Action, Read, decode};

    fn act(seq: u16) -> Act {
        Act {
            seq,
            action: Action::Cookbook { held: None },
        }
    }

    fn later() -> Instant {
        Instant::now() + std::time::Duration::from_secs(60)
    }

    fn served(outbox: &Outbox) -> Vec<u16> {
        let mut seqs = Vec::new();
        assert!(outbox.serve(Instant::now(), |frame| {
            let Ok(Read::Message(FromDevice::Act(act))) = decode::<FromDevice>(frame) else {
                panic!("not an act: {frame:?}");
            };
            seqs.push(act.seq);
            true
        }));
        seqs
    }

    #[test]
    fn acts_are_served_oldest_first_and_once() {
        let outbox = Outbox::new();
        for seq in [5, 3, 9] {
            outbox.put(act(seq), later()).unwrap();
        }
        assert_eq!(served(&outbox), [5, 3, 9]);
        assert!(outbox.is_empty());
        assert_eq!(served(&outbox), [] as [u16; 0]);
    }

    #[test]
    fn a_ninth_a_repeat_and_an_unsendable_act_are_refused_exactly() {
        let outbox = Outbox::new();
        for seq in 0..8 {
            outbox.put(act(seq), later()).unwrap();
        }
        assert_eq!(outbox.put(act(8), later()), Err(Refused::Full));
        assert_eq!(outbox.put(act(3), later()), Err(Refused::Waiting));
        outbox.cancel(0);
        let timer = |seconds| Act {
            seq: 20,
            action: Action::StartTimer {
                key: 1,
                step: 0,
                seconds,
            },
        };
        assert_eq!(outbox.put(timer(5), later()), Err(Refused::Invalid));
        assert_eq!(outbox.len(), 7);
        outbox.put(timer(300), later()).unwrap();
    }

    #[test]
    fn a_cancelled_act_is_never_served_and_a_taken_one_cannot_be_cancelled() {
        let outbox = Outbox::new();
        outbox.put(act(1), later()).unwrap();
        outbox.put(act(2), later()).unwrap();
        assert!(outbox.cancel(1));
        assert!(!outbox.cancel(1));
        assert_eq!(served(&outbox), [2]);
        assert!(!outbox.cancel(2));
    }

    #[test]
    fn a_lost_link_keeps_what_was_not_taken_and_drops_what_was() {
        let outbox = Outbox::new();
        for seq in 1..=3 {
            outbox.put(act(seq), later()).unwrap();
        }
        let mut offered = 0;
        assert!(!outbox.serve(Instant::now(), |_| {
            offered += 1;
            false
        }));
        assert_eq!(offered, 1);
        assert_eq!(served(&outbox), [2, 3]);
    }

    #[test]
    fn a_freed_place_is_used_again() {
        let outbox = Outbox::new();
        for round in 0..3 {
            for seq in 0..8 {
                outbox.put(act(round * 8 + seq), later()).unwrap();
            }
            assert_eq!(served(&outbox).len(), 8);
        }
    }

    #[test]
    fn an_expired_act_is_dropped_not_written_and_a_live_one_goes() {
        let outbox = Outbox::new();
        let now = Instant::now();
        let second = std::time::Duration::from_secs(1);
        outbox.put(act(1), now + second).unwrap();
        outbox.put(act(2), now + 3 * second).unwrap();
        let mut seqs = Vec::new();
        assert!(outbox.serve(now + 2 * second, |frame| {
            let Ok(Read::Message(FromDevice::Act(a))) = decode::<FromDevice>(frame) else {
                panic!("not an act");
            };
            seqs.push(a.seq);
            true
        }));
        assert_eq!(seqs, [2]);
        assert!(outbox.is_empty());
        // At its time exactly it has expired too.
        outbox.put(act(3), now).unwrap();
        assert!(outbox.serve(now, |_| panic!("an expired act was written")));
    }
}
