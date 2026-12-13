//! An app image written into the spare app slot: the [`Target`] for `Kind::App`.
//!
//! The slot itself is a [`Spare`], which the firmware backs with `EspOta`; this part holds the
//! rules that need no hardware: the size must fit, a failed erase is a `Fault`, and `abort`
//! reaches the slot only while a write is open, so it never follows `finish`, which releases
//! the slot whether it succeeds or not. It also times the phases.

use std::time::{Duration, Instant};

use protocol::{Kind, Offer, Reason};

use crate::{Begin, Fault, Target};

/// The target for an app image: writes it into the spare slot and times each phase.
pub struct SlotTarget<S> {
    spare: S,
    stage: Stage,
    next: u32,
    phases: Option<Phases>,
}

impl<S: Spare> SlotTarget<S> {
    pub fn new(spare: S) -> Self {
        SlotTarget {
            spare,
            stage: Stage::Closed,
            next: 0,
            phases: None,
        }
    }

    /// The phases of the last pull that was finished, successfully or not.
    pub fn phases(&self) -> Option<Phases> {
        self.phases
    }
}

impl<S: Spare> Target for SlotTarget<S> {
    fn begin(&mut self, offer: &Offer) -> Result<(), Begin> {
        self.phases = None;
        if offer.kind != Kind::App {
            return Err(Begin::Refused(Reason::Unsupported));
        }
        if offer.size > self.spare.capacity().map_err(Begin::Fault)? {
            return Err(Begin::Refused(Reason::TooLarge));
        }
        let start = Instant::now();
        self.next = 0;
        self.spare.open(offer.size).map_err(Begin::Fault)?;
        self.stage = Stage::Receiving {
            began: Instant::now(),
            erase: start.elapsed(),
        };
        Ok(())
    }

    fn write(&mut self, offset: u32, data: &[u8]) -> Result<(), Fault> {
        if !matches!(self.stage, Stage::Receiving { .. }) || offset != self.next {
            return Err(Fault::Flash);
        }
        self.spare.write(data)?;
        self.next += u32::try_from(data.len()).map_err(|_| Fault::Flash)?;
        Ok(())
    }

    fn finish(&mut self) -> Result<(), Fault> {
        let Stage::Receiving { began, erase } = self.stage else {
            return Err(Fault::Flash);
        };
        // Released from here, whatever `complete` says.
        self.stage = Stage::Closed;
        let verifying = Instant::now();
        let done = self.spare.complete();
        self.phases = Some(Phases {
            erase,
            download: verifying.duration_since(began),
            verify: verifying.elapsed(),
            written: done.is_ok(),
        });
        // `complete` fails only on the image's own checks: the slot is written and not good.
        done.map_err(|fault| match fault {
            Fault::Flash => Fault::Verify,
            other => other,
        })
    }

    fn abort(&mut self) {
        if !matches!(self.stage, Stage::Closed) {
            self.stage = Stage::Closed;
            self.spare.abort();
        }
    }
}

/// The spare slot, one write at a time.
pub trait Spare {
    /// The most an image may be.
    fn capacity(&mut self) -> Result<u32, Fault>;

    /// Erases room for `size` bytes and opens the write. Nothing is open after an `Err`.
    fn open(&mut self, size: u32) -> Result<(), Fault>;

    /// Appends `data` to the open write.
    fn write(&mut self, data: &[u8]) -> Result<(), Fault>;

    /// Checks the image, makes it the next boot's and closes the write, which is closed after
    /// an `Err` too.
    fn complete(&mut self) -> Result<(), Fault>;

    /// Drops the open write.
    fn abort(&mut self);
}

/// How long each phase of a pull took.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Phases {
    pub erase: Duration,
    pub download: Duration,
    pub verify: Duration,
    /// The image passed its checks and is the next boot's.
    pub written: bool,
}

/// Where a pull is, with the time each phase began.
#[derive(Clone, Copy)]
enum Stage {
    Closed,
    Receiving { began: Instant, erase: Duration },
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::Id;

    #[derive(Default)]
    struct Fake {
        capacity: u32,
        open_fails: bool,
        complete_fails: bool,
        calls: Vec<&'static str>,
        written: usize,
    }

    impl Spare for Fake {
        fn capacity(&mut self) -> Result<u32, Fault> {
            Ok(self.capacity)
        }
        fn open(&mut self, _: u32) -> Result<(), Fault> {
            self.calls.push("open");
            if self.open_fails {
                Err(Fault::Flash)
            } else {
                Ok(())
            }
        }
        fn write(&mut self, data: &[u8]) -> Result<(), Fault> {
            self.written += data.len();
            Ok(())
        }
        fn complete(&mut self) -> Result<(), Fault> {
            self.calls.push("complete");
            if self.complete_fails {
                Err(Fault::Flash)
            } else {
                Ok(())
            }
        }
        fn abort(&mut self) {
            self.calls.push("abort");
        }
    }

    fn offer(kind: Kind, size: u32) -> Offer {
        Offer {
            kind,
            id: Id::new([1; 16]),
            size,
        }
    }

    fn target(f: impl FnOnce(&mut Fake)) -> SlotTarget<Fake> {
        let mut fake = Fake {
            capacity: 100,
            ..Fake::default()
        };
        f(&mut fake);
        SlotTarget::new(fake)
    }

    #[test]
    fn an_image_over_the_slot_is_refused_before_any_erase() {
        let mut t = target(|_| {});
        assert_eq!(
            t.begin(&offer(Kind::App, 101)),
            Err(Begin::Refused(Reason::TooLarge))
        );
        assert!(t.spare.calls.is_empty());
        assert_eq!(t.begin(&offer(Kind::App, 100)), Ok(()));
    }

    #[test]
    fn a_pack_is_unsupported() {
        let mut t = target(|_| {});
        assert_eq!(
            t.begin(&offer(Kind::Locale, 10)),
            Err(Begin::Refused(Reason::Unsupported))
        );
        assert!(t.spare.calls.is_empty());
    }

    #[test]
    fn a_failed_erase_is_a_fault_and_leaves_nothing_to_abort() {
        let mut t = target(|f| f.open_fails = true);
        assert_eq!(
            t.begin(&offer(Kind::App, 10)),
            Err(Begin::Fault(Fault::Flash))
        );
        t.abort();
        assert_eq!(t.spare.calls, ["open"]);
    }

    #[test]
    fn writes_must_come_in_order() {
        let mut t = target(|_| {});
        t.begin(&offer(Kind::App, 10)).unwrap();
        assert_eq!(t.write(0, &[0; 4]), Ok(()));
        assert_eq!(t.write(8, &[0; 2]), Err(Fault::Flash));
        assert_eq!(t.write(4, &[0; 6]), Ok(()));
        assert_eq!(t.spare.written, 10);
    }

    #[test]
    fn a_failed_finish_is_a_verify_failure_and_abort_does_not_follow() {
        let mut t = target(|f| f.complete_fails = true);
        t.begin(&offer(Kind::App, 4)).unwrap();
        t.write(0, &[0; 4]).unwrap();
        assert_eq!(t.finish(), Err(Fault::Verify));
        t.abort();
        assert_eq!(t.spare.calls, ["open", "complete"]);
        assert!(t.phases().is_some());
    }

    #[test]
    fn abort_after_a_good_finish_does_nothing() {
        let mut t = target(|_| {});
        t.begin(&offer(Kind::App, 4)).unwrap();
        t.write(0, &[0; 4]).unwrap();
        assert_eq!(t.finish(), Ok(()));
        t.abort();
        assert_eq!(t.spare.calls, ["open", "complete"]);
    }

    #[test]
    fn abort_while_receiving_reaches_the_slot_once() {
        let mut t = target(|_| {});
        t.begin(&offer(Kind::App, 4)).unwrap();
        t.abort();
        t.abort();
        assert_eq!(t.spare.calls, ["open", "abort"]);
    }
}
