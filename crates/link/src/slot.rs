//! An app image written into the spare app slot: the [`Target`] for `Kind::App`.
//!
//! The slot itself is a [`Spare`], which the firmware backs with `EspOta`; this part holds the
//! rules that need no hardware. `abort` reaches the slot only while a write is open — `finish`
//! releases it whether it succeeds or not.

use std::time::{Duration, Instant};

use appimage::{Error as Image, peek};
use protocol::{Id, Kind, Offer, Reason};

use crate::{Begin, Fault, Target};

/// The target for an app image: writes it into the spare slot and times each phase.
pub struct SlotTarget<S> {
    spare: S,
    /// The app running now, if known: the one an offer may not be.
    here: Option<Id>,
    /// The id the pull in progress was offered under.
    offered: Option<Id>,
    stage: Stage,
    next: u32,
    phases: Option<Phases>,
}

impl<S: Spare> SlotTarget<S> {
    pub fn new(spare: S, here: Option<Id>) -> Self {
        SlotTarget {
            spare,
            here,
            offered: None,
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
        // A write left open is not this offer's: drop it before anything else.
        self.abort();
        self.phases = None;
        if offer.kind != Kind::App {
            return Err(Begin::Refused(Reason::Unsupported));
        }
        if self.here == Some(offer.id) {
            return Err(Begin::Refused(Reason::AlreadyHere));
        }
        if offer.size > self.spare.capacity().map_err(Begin::Fault)? {
            return Err(Begin::Refused(Reason::TooLarge));
        }
        let start = Instant::now();
        self.next = 0;
        self.offered = Some(offer.id);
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
        if offset == 0 {
            check_first(data, self.offered)?;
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
        done
    }

    fn abort(&mut self) {
        if !matches!(self.stage, Stage::Closed) {
            self.stage = Stage::Closed;
            self.spare.abort();
        }
    }
}

/// Checks the image's first bytes against the offer: an inkDash app, and the one offered.
fn check_first(data: &[u8], offered: Option<Id>) -> Result<(), Fault> {
    let info = peek(data).map_err(|e| match e {
        Image::Project => Fault::WrongProject,
        _ => Fault::Unreadable,
    })?;
    if offered.is_some_and(|id| id.as_bytes() == &info.id) {
        Ok(())
    } else {
        Err(Fault::WrongId)
    }
}

/// The spare slot, one write at a time.
pub trait Spare {
    /// The most an image may be.
    fn capacity(&mut self) -> Result<u32, Fault>;

    /// Opens a write of `size` bytes. The slot is erased as it is written, not here. Nothing is open after an `Err`.
    fn open(&mut self, size: u32) -> Result<(), Fault>;

    /// Appends `data` to the open write.
    fn write(&mut self, data: &[u8]) -> Result<(), Fault>;

    /// Checks the image, makes it the next boot's and closes the write, which is closed after
    /// an `Err` too. [`Fault::Verify`] is for the image failing its own checks; a flash write
    /// or setting the boot slot that fails is [`Fault::Flash`].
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

    #[derive(Default)]
    struct Fake {
        capacity: u32,
        open_fails: bool,
        complete_fails: Option<Fault>,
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
            self.complete_fails.map_or(Ok(()), Err)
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

    /// The first bytes of an app image: header, descriptor with `project`, and `id` as the
    /// ELF hash, padded to `len`.
    fn image(project: &str, id: [u8; 16], len: usize) -> Vec<u8> {
        let mut b = vec![0; len.max(appimage::PEEK)];
        b[0] = 0xE9;
        b[1] = 1;
        b[12..14].copy_from_slice(&9u16.to_le_bytes());
        b[23] = 1;
        b[32..36].copy_from_slice(&0xABCD_5432u32.to_le_bytes());
        b[80..80 + project.len()].copy_from_slice(project.as_bytes());
        b[176..192].copy_from_slice(&id);
        b
    }

    fn target(f: impl FnOnce(&mut Fake)) -> SlotTarget<Fake> {
        let mut fake = Fake {
            capacity: 1000,
            ..Fake::default()
        };
        f(&mut fake);
        SlotTarget::new(fake, Some(Id::new([9; 16])))
    }

    const LEN: u32 = 300;

    fn good() -> Vec<u8> {
        image("inkdash", [1; 16], LEN as usize)
    }

    #[test]
    fn an_image_over_the_slot_is_refused_before_any_erase() {
        let mut t = target(|_| {});
        assert_eq!(
            t.begin(&offer(Kind::App, 1001)),
            Err(Begin::Refused(Reason::TooLarge))
        );
        assert!(t.spare.calls.is_empty());
        assert_eq!(t.begin(&offer(Kind::App, 1000)), Ok(()));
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
    fn the_running_app_is_refused_before_any_erase() {
        let mut t = target(|_| {});
        let mut here = offer(Kind::App, 10);
        here.id = Id::new([9; 16]);
        assert_eq!(t.begin(&here), Err(Begin::Refused(Reason::AlreadyHere)));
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
        t.begin(&offer(Kind::App, LEN)).unwrap();
        let image = good();
        assert_eq!(t.write(0, &image[..290]), Ok(()));
        assert_eq!(t.write(300, &[0; 2]), Err(Fault::Flash));
        assert_eq!(t.write(290, &image[290..]), Ok(()));
        assert_eq!(t.spare.written, 300);
    }

    #[test]
    fn a_first_chunk_of_another_project_is_wrong_and_writes_nothing() {
        let mut t = target(|_| {});
        t.begin(&offer(Kind::App, LEN)).unwrap();
        let other = image("elsewhere", [1; 16], LEN as usize);
        assert_eq!(t.write(0, &other), Err(Fault::WrongProject));
        assert_eq!(t.spare.written, 0);
        t.abort();
        assert_eq!(t.spare.calls, ["open", "abort"]);
    }

    #[test]
    fn a_first_chunk_with_another_id_is_wrong_and_writes_nothing() {
        let mut t = target(|_| {});
        t.begin(&offer(Kind::App, LEN)).unwrap();
        let other = image("inkdash", [2; 16], LEN as usize);
        assert_eq!(t.write(0, &other), Err(Fault::WrongId));
        assert_eq!(t.spare.written, 0);
    }

    #[test]
    fn a_first_chunk_that_is_not_an_image_is_unreadable() {
        let mut t = target(|_| {});
        t.begin(&offer(Kind::App, LEN)).unwrap();
        assert_eq!(t.write(0, &[0; 100]), Err(Fault::Unreadable));
        assert_eq!(t.write(0, &vec![0; 300]), Err(Fault::Unreadable));
        assert_eq!(t.spare.written, 0);
    }

    #[test]
    fn a_failed_finish_says_why_and_abort_does_not_follow() {
        for fault in [Fault::Verify, Fault::Flash] {
            let mut t = target(|f| f.complete_fails = Some(fault));
            t.begin(&offer(Kind::App, LEN)).unwrap();
            t.write(0, &good()).unwrap();
            assert_eq!(t.finish(), Err(fault));
            t.abort();
            assert_eq!(t.spare.calls, ["open", "complete"]);
            assert!(t.phases().is_some_and(|p| !p.written));
        }
    }

    #[test]
    fn abort_after_a_good_finish_does_nothing() {
        let mut t = target(|_| {});
        t.begin(&offer(Kind::App, LEN)).unwrap();
        t.write(0, &good()).unwrap();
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

    #[test]
    fn a_begin_over_an_open_write_drops_the_old_one_first() {
        let mut t = target(|_| {});
        t.begin(&offer(Kind::App, 4)).unwrap();
        t.begin(&offer(Kind::App, 4)).unwrap();
        assert_eq!(t.spare.calls, ["open", "abort", "open"]);
    }
}
