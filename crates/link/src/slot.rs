//! An app image written into the spare app slot: the [`Target`] for `Kind::App`.
//!
//! The slot itself is a [`Spare`], which the firmware backs with the spare partition; this part
//! holds the rules that need no hardware. The slot is erased just ahead of the write, a whole
//! [`BLOCK`] at a time while the image has that much left and by [`SECTOR`] after, so no erase
//! holds the link for long, every sector of the image is erased once and nothing past its end
//! is touched. `abort` reaches the slot only while a write is open: `finish` releases it
//! whether it succeeds or not.

use std::time::{Duration, Instant};

use appimage::{Error as Image, peek};
use protocol::{Id, Kind, Offer, Reason};

use crate::{Begin, Fault, Target};

/// The flash's erase sector.
pub const SECTOR: u32 = localepack::PAGE as u32;
/// The flash's erase block, which erases faster per byte than the sectors in it.
pub const BLOCK: u32 = localepack::write::BLOCK as u32;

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

    /// Erases ahead until the slot is clean up to `end`.
    fn erase_to(&mut self, end: u32) -> Result<(), Fault> {
        let Stage::Receiving { size, erased, .. } = &mut self.stage else {
            return Err(Fault::Flash);
        };
        while erased.to < end {
            let len = erase_len(erased.to, *size);
            let began = Instant::now();
            self.spare.erase(erased.to, len)?;
            erased.note(len, began.elapsed());
            log::trace!("erased {len} bytes at {}", erased.to - len);
        }
        Ok(())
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
        self.next = 0;
        self.offered = Some(offer.id);
        self.spare.open().map_err(Begin::Fault)?;
        self.stage = Stage::Receiving {
            began: Instant::now(),
            size: offer.size,
            erased: Erased::default(),
        };
        Ok(())
    }

    fn write(&mut self, offset: u32, data: &[u8]) -> Result<(), Fault> {
        let Stage::Receiving { size, .. } = self.stage else {
            return Err(Fault::Flash);
        };
        let len = u32::try_from(data.len()).map_err(|_| Fault::Flash)?;
        let end = offset.checked_add(len).ok_or(Fault::Flash)?;
        if offset != self.next || end > size {
            return Err(Fault::Flash);
        }
        if offset == 0 {
            check_first(data, self.offered)?;
        }
        self.erase_to(end)?;
        self.spare.write(offset, data)?;
        self.next = end;
        Ok(())
    }

    fn finish(&mut self) -> Result<(), Fault> {
        let Stage::Receiving { began, erased, .. } = self.stage else {
            return Err(Fault::Flash);
        };
        // Released from here, whatever `complete` says.
        self.stage = Stage::Closed;
        let verifying = Instant::now();
        let done = self.spare.complete();
        self.phases = Some(Phases {
            erase: erased.time,
            download: verifying.duration_since(began).saturating_sub(erased.time),
            verify: verifying.elapsed(),
            blocks: erased.blocks,
            sectors: erased.sectors,
            longest_erase: erased.longest,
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

/// The spare slot: erased ahead of the writes and written in order.
pub trait Spare {
    /// The most an image may be.
    fn capacity(&mut self) -> Result<u32, Fault>;

    /// Opens a write. Nothing is erased, and nothing is open after an `Err`.
    fn open(&mut self) -> Result<(), Fault>;

    /// Erases `len` bytes from `offset`, which are a sector or block aligned.
    fn erase(&mut self, offset: u32, len: u32) -> Result<(), Fault>;

    /// Writes `data` at `offset`, which is erased.
    fn write(&mut self, offset: u32, data: &[u8]) -> Result<(), Fault>;

    /// Checks the image, makes it the next boot's and closes the write, which is closed after
    /// an `Err` too. [`Fault::Verify`] is for the image failing its own checks; a flash write
    /// or setting the boot slot that fails is [`Fault::Flash`].
    fn complete(&mut self) -> Result<(), Fault>;

    /// Drops the open write.
    fn abort(&mut self);
}

/// How long each phase of a pull took, and what the erasing was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Phases {
    /// The time in erase calls, which `download` leaves out.
    pub erase: Duration,
    pub download: Duration,
    pub verify: Duration,
    pub blocks: u32,
    pub sectors: u32,
    /// The longest single erase call.
    pub longest_erase: Duration,
    /// The image passed its checks and is the next boot's.
    pub written: bool,
}

/// Where a pull is.
#[derive(Clone, Copy)]
enum Stage {
    Closed,
    Receiving {
        began: Instant,
        /// The image's size.
        size: u32,
        erased: Erased,
    },
}

/// What has been erased so far, and what the erasing cost.
#[derive(Clone, Copy, Default)]
pub(crate) struct Erased {
    /// Everything below this is erased.
    pub(crate) to: u32,
    pub(crate) blocks: u32,
    pub(crate) sectors: u32,
    pub(crate) time: Duration,
    pub(crate) longest: Duration,
}

impl Erased {
    pub(crate) fn note(&mut self, len: u32, took: Duration) {
        self.to += len;
        if len == BLOCK {
            self.blocks += 1;
        } else {
            self.sectors += 1;
        }
        self.time += took;
        self.longest = self.longest.max(took);
    }
}

/// How much to erase next, with everything below `erased_to` done: a whole block while the
/// image, rounded up to a sector, has one left, else one sector. `erased_to` is below that end.
/// The locale pack's writer plans its erases the same way.
pub fn erase_len(erased_to: u32, size: u32) -> u32 {
    // Each is below `size`, which is a `u32`, so neither conversion can fail.
    localepack::write::erase_len(erased_to as usize, size as usize) as u32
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
        /// Each erase as (offset, len), and what is erased at each sector, to catch repeats.
        erases: Vec<(u32, u32)>,
        erase_fails: bool,
    }

    impl Spare for Fake {
        fn capacity(&mut self) -> Result<u32, Fault> {
            Ok(self.capacity)
        }
        fn open(&mut self) -> Result<(), Fault> {
            self.calls.push("open");
            if self.open_fails {
                Err(Fault::Flash)
            } else {
                Ok(())
            }
        }
        fn erase(&mut self, offset: u32, len: u32) -> Result<(), Fault> {
            if self.erase_fails {
                return Err(Fault::Flash);
            }
            self.erases.push((offset, len));
            Ok(())
        }
        fn write(&mut self, offset: u32, data: &[u8]) -> Result<(), Fault> {
            let end = offset + data.len() as u32;
            // Every byte written is below what was erased.
            let erased = self.erases.iter().map(|(o, l)| o + l).max().unwrap_or(0);
            assert!(end <= erased, "wrote {end} with {erased} erased");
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
        assert_eq!(t.write(290, &[0; 11]), Err(Fault::Flash));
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

    /// Pulls an image of `size` in chunks of 4 KiB, as the link does, and returns the target.
    fn pulled(size: u32) -> SlotTarget<Fake> {
        let mut t = target(|f| f.capacity = 8 * 1024 * 1024);
        t.begin(&offer(Kind::App, size)).unwrap();
        let mut image = image("inkdash", [1; 16], size as usize);
        image.resize(size as usize, 0);
        for (n, chunk) in image.chunks(4096).enumerate() {
            t.write(n as u32 * 4096, chunk).unwrap();
        }
        t
    }

    const K: u32 = 1024;

    #[test]
    fn the_erase_sequence_for_each_size() {
        let blocks = |n: u32| (0..n).map(|b| (b * BLOCK, BLOCK)).collect::<Vec<_>>();
        let mut cases: Vec<(u32, Vec<(u32, u32)>)> = vec![
            (4 * K, vec![(0, SECTOR)]),
            (64 * K, blocks(1)),
            (68 * K, [blocks(1), vec![(BLOCK, SECTOR)]].concat()),
            (64 * K + 301, [blocks(1), vec![(BLOCK, SECTOR)]].concat()),
        ];
        // The bench size: 4,092,352 bytes is 998 sectors and a part, 62 blocks and 38 sectors.
        let bench: u32 = 4_092_352;
        let tail = (bench.next_multiple_of(SECTOR) - 62 * BLOCK) / SECTOR;
        cases.push((
            bench,
            [
                blocks(62),
                (0..tail)
                    .map(|n| (62 * BLOCK + n * SECTOR, SECTOR))
                    .collect(),
            ]
            .concat(),
        ));
        for (size, want) in cases {
            let t = pulled(size.max(300));
            assert_eq!(t.spare.erases, want, "size {size}");
        }
    }

    #[test]
    fn a_tiny_image_erases_one_sector() {
        // Too small for a first chunk that passes `peek`, so only the plan is checked.
        assert_eq!(erase_len(0, 1), SECTOR);
    }

    #[test]
    fn every_sector_is_erased_once_and_the_total_is_the_size_rounded_up() {
        for size in [300, 4096, 4097, 65_536, 65_537, 69_632, 200_000, 4_092_352] {
            let t = pulled(size);
            let mut sectors = vec![0_u8; size.div_ceil(SECTOR) as usize];
            for &(offset, len) in &t.spare.erases {
                assert_eq!(offset % SECTOR, 0);
                assert!(len == SECTOR || (len == BLOCK && offset % BLOCK == 0));
                for n in offset / SECTOR..(offset + len) / SECTOR {
                    sectors[n as usize] += 1;
                }
            }
            assert!(sectors.iter().all(|&n| n == 1), "size {size}");
            let total: u32 = t.spare.erases.iter().map(|e| e.1).sum();
            assert_eq!(total, size.next_multiple_of(SECTOR));
        }
    }

    #[test]
    fn erasing_stays_one_step_ahead_of_the_writes() {
        let mut t = target(|f| f.capacity = 1 << 20);
        t.begin(&offer(Kind::App, 200_000)).unwrap();
        let image = image("inkdash", [1; 16], 200_000);
        t.write(0, &image[..4096]).unwrap();
        // One block, not the image.
        assert_eq!(t.spare.erases, [(0, BLOCK)]);
        for n in 1..16 {
            t.write(n * 4096, &image[n as usize * 4096..(n as usize + 1) * 4096])
                .unwrap();
        }
        assert_eq!(t.spare.erases.len(), 1);
        t.write(16 * 4096, &image[16 * 4096..17 * 4096]).unwrap();
        assert_eq!(t.spare.erases.len(), 2);
    }

    #[test]
    fn an_abort_midway_erases_nothing_more() {
        let mut t = target(|f| f.capacity = 1 << 20);
        t.begin(&offer(Kind::App, 200_000)).unwrap();
        let image = image("inkdash", [1; 16], 200_000);
        t.write(0, &image[..4096]).unwrap();
        t.abort();
        assert_eq!(t.spare.erases, [(0, BLOCK)]);
        assert_eq!(t.write(4096, &image[4096..8192]), Err(Fault::Flash));
        assert_eq!(t.spare.erases.len(), 1);
    }

    #[test]
    fn a_failed_erase_is_a_flash_fault_and_writes_nothing() {
        let mut t = target(|f| f.erase_fails = true);
        t.begin(&offer(Kind::App, LEN)).unwrap();
        assert_eq!(t.write(0, &good()), Err(Fault::Flash));
        assert_eq!(t.spare.written, 0);
    }

    #[test]
    fn the_phases_count_the_erases() {
        let mut t = pulled(68 * K);
        t.finish().unwrap();
        let p = t.phases().unwrap();
        assert_eq!((p.blocks, p.sectors), (1, 1));
    }
}
