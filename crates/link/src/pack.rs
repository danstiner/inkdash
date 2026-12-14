//! A locale pack taken over the link: the targets for `Kind::Locale`.
//!
//! A pack is written straight into the `locale` partition, in an update boot that does not map
//! it. Two targets, one for each boot:
//!
//! - [`Handoff`], in a normal boot, only decides: it refuses what the partition could not take or
//!   already holds, and otherwise asks for the restart ([`Begin::Restart`]) without erasing
//!   anything or sending an outcome.
//! - [`PackTarget`], in the update boot, writes through `localepack`'s write order: the first
//!   sector erased first, the body, a read-back against the pack's hash, the header last.
//!
//! [`Routed`] gives a normal boot both kinds of image. The rules over the boots (the flag, the
//! guard, when to give up) are in [`update_boot`](crate::update_boot) and [`guard`](crate::guard).
//!
//! Erasing goes ahead of the writes as the app slot's does, so no sector is erased twice and
//! nothing past the pack's end is touched. Nothing here allocates after the target is made.

use std::time::Instant;

use localepack::PAGE;
use localepack::write::{self, Flash, Offer as Written, Writer};
use protocol::{Id, Kind, Offer, Reason};

use crate::slot::Erased;
use crate::{Begin, Fault, Phases, Target};

/// The target for a normal boot: a pack is taken by restarting into an update boot.
pub struct Handoff {
    /// The partition's size, and the most a pack may be.
    capacity: u32,
    /// The pack the partition holds, if it holds one.
    here: Option<Id>,
    /// Too many update boots in a row heard no offer (see `update_boot::barred`): no more
    /// handoffs until a cold start.
    barred: bool,
    told: bool,
}

impl Handoff {
    pub fn new(capacity: u32, here: Option<Id>, barred: bool) -> Self {
        Handoff {
            capacity,
            here,
            barred,
            told: false,
        }
    }
}

impl Target for Handoff {
    /// Never `Ok`: a pack is taken after the restart. A device pending confirmation never gets
    /// here, since [`may_start`](crate::may_start) holds every offer back.
    fn begin(&mut self, offer: &Offer) -> Result<(), Begin> {
        if offer.kind != Kind::Locale {
            return Err(Begin::Refused(Reason::Unsupported));
        }
        if offer.size > self.capacity {
            return Err(Begin::Refused(Reason::TooLarge));
        }
        if self.here == Some(offer.id) {
            return Err(Begin::Refused(Reason::AlreadyHere));
        }
        // A pack is a whole number of sectors: the update boot would fail it after the restart.
        if offer.size == 0 || !(offer.size as usize).is_multiple_of(PAGE) {
            return Err(Begin::Fault(Fault::Unreadable));
        }
        if self.barred {
            if !std::mem::replace(&mut self.told, true) {
                log::warn!(
                    "not restarting for a locale pack: {} update boots in a row heard no offer",
                    crate::update_boot::BARREN_MAX
                );
            }
            return Err(Begin::Refused(Reason::Unsupported));
        }
        Err(Begin::Restart)
    }

    fn write(&mut self, _: u32, _: &[u8]) -> Result<(), Fault> {
        Err(Fault::Flash)
    }

    fn finish(&mut self) -> Result<(), Fault> {
        Err(Fault::Flash)
    }

    fn abort(&mut self) {}
}

/// A normal boot's target: the app image goes to the slot, the pack to [`Handoff`].
pub struct Routed<A, L> {
    pub app: A,
    pub pack: L,
    /// The kind of the image in progress.
    active: Option<Kind>,
}

impl<A: Target, L: Target> Routed<A, L> {
    pub fn new(app: A, pack: L) -> Self {
        Routed {
            app,
            pack,
            active: None,
        }
    }
}

impl<A: Target, L: Target> Target for Routed<A, L> {
    fn begin(&mut self, offer: &Offer) -> Result<(), Begin> {
        self.abort();
        let began = match offer.kind {
            Kind::App => self.app.begin(offer),
            Kind::Locale => self.pack.begin(offer),
        };
        if began.is_ok() {
            self.active = Some(offer.kind);
        }
        began
    }

    fn write(&mut self, offset: u32, data: &[u8]) -> Result<(), Fault> {
        match self.active {
            Some(Kind::App) => self.app.write(offset, data),
            Some(Kind::Locale) => self.pack.write(offset, data),
            None => Err(Fault::Flash),
        }
    }

    fn finish(&mut self) -> Result<(), Fault> {
        match self.active.take() {
            Some(Kind::App) => self.app.finish(),
            Some(Kind::Locale) => self.pack.finish(),
            None => Err(Fault::Flash),
        }
    }

    fn abort(&mut self) {
        match self.active.take() {
            Some(Kind::App) => self.app.abort(),
            Some(Kind::Locale) => self.pack.abort(),
            None => {}
        }
    }
}

/// The flash with the erases counted and timed, for the phases.
struct Timed<F> {
    flash: F,
    erased: Erased,
}

impl<F: Flash> Flash for Timed<F> {
    type Error = F::Error;

    fn len(&self) -> usize {
        self.flash.len()
    }

    fn erase(&mut self, offset: usize, len: usize) -> Result<(), F::Error> {
        let began = Instant::now();
        self.flash.erase(offset, len)?;
        // The partition is a `u32` long at most, as every offer's size is.
        self.erased.note(len as u32, began.elapsed());
        log::trace!("erased {len} bytes at {offset}");
        Ok(())
    }

    fn write(&mut self, offset: usize, bytes: &[u8]) -> Result<(), F::Error> {
        self.flash.write(offset, bytes)
    }

    fn read(&mut self, offset: usize, buf: &mut [u8]) -> Result<(), F::Error> {
        self.flash.read(offset, buf)
    }
}

/// A pack being written.
struct Receiving {
    writer: Writer,
    began: Instant,
    size: u32,
    next: u32,
}

/// The target for an update boot: writes the offered pack into the partition and checks it.
pub struct PackTarget<F: Flash> {
    flash: Timed<F>,
    /// The read-back's buffer, made once.
    scratch: Box<[u8; PAGE]>,
    receiving: Option<Receiving>,
    phases: Option<Phases>,
}

impl<F: Flash> PackTarget<F> {
    pub fn new(flash: F) -> Self {
        PackTarget {
            flash: Timed {
                flash,
                erased: Erased::default(),
            },
            scratch: Box::new([0; PAGE]),
            receiving: None,
            phases: None,
        }
    }

    /// The partition, as the writes left it.
    pub fn flash(&self) -> &F {
        &self.flash.flash
    }

    /// The phases of the last pack that was finished, successfully or not.
    pub fn phases(&self) -> Option<Phases> {
        self.phases
    }
}

/// What a writer's error says of the pack, as the add-on hears it. Only a failure of the flash is
/// not the pack's.
fn fault<E>(e: &write::Error<E>) -> Fault {
    use write::Error;
    match e {
        Error::Flash(_) | Error::Readback | Error::Failed | Error::Incomplete => Fault::Flash,
        Error::Header(_) | Error::Length | Error::Size | Error::Overflow => Fault::Unreadable,
        Error::Id => Fault::WrongId,
        Error::Hash => Fault::Verify,
    }
}

impl<F: Flash> Target for PackTarget<F> {
    fn begin(&mut self, offer: &Offer) -> Result<(), Begin> {
        // A write left open is not this offer's.
        self.abort();
        self.phases = None;
        if offer.kind != Kind::Locale {
            return Err(Begin::Refused(Reason::Unsupported));
        }
        if offer.size as usize > self.flash.len() {
            return Err(Begin::Refused(Reason::TooLarge));
        }
        self.flash.erased = Erased::default();
        let began = Instant::now();
        let offered = Written {
            id: *offer.id.as_bytes(),
            size: offer.size as usize,
        };
        let writer =
            Writer::begin(&mut self.flash, offered).map_err(|e| Begin::Fault(fault(&e)))?;
        self.receiving = Some(Receiving {
            writer,
            began,
            size: offer.size,
            next: 0,
        });
        Ok(())
    }

    fn write(&mut self, offset: u32, data: &[u8]) -> Result<(), Fault> {
        let Some(r) = &mut self.receiving else {
            return Err(Fault::Flash);
        };
        let len = u32::try_from(data.len()).map_err(|_| Fault::Flash)?;
        let end = offset.checked_add(len).ok_or(Fault::Flash)?;
        if offset != r.next || end > r.size {
            return Err(Fault::Flash);
        }
        r.writer
            .push(&mut self.flash, data)
            .map_err(|e| fault(&e))?;
        r.next = end;
        Ok(())
    }

    fn finish(&mut self) -> Result<(), Fault> {
        // Released from here, whatever the check says.
        let Some(r) = self.receiving.take() else {
            return Err(Fault::Flash);
        };
        let verifying = Instant::now();
        let done = r
            .writer
            .finish(&mut self.flash, &mut self.scratch)
            .map_err(|e| fault(&e));
        let erased = self.flash.erased;
        self.phases = Some(Phases {
            erase: erased.time,
            download: verifying
                .duration_since(r.began)
                .saturating_sub(erased.time),
            verify: verifying.elapsed(),
            blocks: erased.blocks,
            sectors: erased.sectors,
            longest_erase: erased.longest,
            written: done.is_ok(),
        });
        done
    }

    /// Drops the write. What is on the flash stays: the partition is invalid if the erase
    /// began, which is the point of the write order.
    fn abort(&mut self) {
        self.receiving = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use localepack::{Font, pack, peek};

    const BLOCK: usize = write::BLOCK;

    /// A partition that records what was erased and can fail.
    struct Fake {
        bytes: Vec<u8>,
        erases: Vec<(usize, usize)>,
        fail_erase: bool,
    }

    impl Fake {
        fn new(sectors: usize) -> Self {
            Fake {
                bytes: vec![0xFF; sectors * PAGE],
                erases: Vec::new(),
                fail_erase: false,
            }
        }
    }

    impl Flash for Fake {
        type Error = ();

        fn len(&self) -> usize {
            self.bytes.len()
        }

        fn erase(&mut self, offset: usize, len: usize) -> Result<(), ()> {
            if self.fail_erase {
                return Err(());
            }
            self.bytes[offset..][..len].fill(0xFF);
            self.erases.push((offset, len));
            Ok(())
        }

        fn write(&mut self, offset: usize, bytes: &[u8]) -> Result<(), ()> {
            let dst = &mut self.bytes[offset..][..bytes.len()];
            assert!(dst.iter().all(|&b| b == 0xFF), "write onto unerased bytes");
            dst.copy_from_slice(bytes);
            Ok(())
        }

        fn read(&mut self, offset: usize, buf: &mut [u8]) -> Result<(), ()> {
            buf.copy_from_slice(&self.bytes[offset..][..buf.len()]);
            Ok(())
        }
    }

    fn blob(tag: &str, font: usize) -> Vec<u8> {
        let font = vec![7; font];
        pack(
            tag,
            "v1",
            &[Font {
                name: "sans-400",
                bytes: &font,
            }],
            &[Some("Offline")],
        )
        .unwrap()
    }

    fn offer_of(blob: &[u8]) -> Offer {
        Offer {
            kind: Kind::Locale,
            id: Id::new(peek(blob).unwrap().id()),
            size: blob.len() as u32,
        }
    }

    fn target(sectors: usize) -> PackTarget<Fake> {
        PackTarget::new(Fake::new(sectors))
    }

    /// Pulls `blob` in chunks of 4 KiB, as the link does.
    fn pull_all(t: &mut PackTarget<Fake>, blob: &[u8]) -> Result<(), Fault> {
        t.begin(&offer_of(blob)).map_err(|_| Fault::Flash)?;
        for (n, chunk) in blob.chunks(4096).enumerate() {
            t.write(n as u32 * 4096, chunk)?;
        }
        t.finish()
    }

    #[test]
    fn a_pack_is_written_and_reads_back_whole() {
        let blob = blob("de", 150_000);
        let mut t = target(100);
        pull_all(&mut t, &blob).unwrap();
        let held = localepack::parse(&t.flash.flash.bytes).unwrap();
        assert_eq!(held.header().tag.as_str(), "de");
        let p = t.phases().unwrap();
        assert!(p.written);
        // 150 KB and a header: two blocks, then sectors for the tail.
        let sectors = blob.len() / PAGE - 2 * BLOCK / PAGE;
        assert_eq!((p.blocks, p.sectors), (2, sectors as u32));
    }

    #[test]
    fn a_pack_over_the_partition_is_refused_before_any_erase() {
        let mut t = target(8);
        let blob = blob("de", 40_000);
        assert_eq!(
            t.begin(&offer_of(&blob)),
            Err(Begin::Refused(Reason::TooLarge))
        );
        assert!(t.flash.flash.erases.is_empty());
    }

    #[test]
    fn an_app_is_unsupported_in_an_update_boot() {
        let mut t = target(8);
        let mut offer = offer_of(&blob("de", 100));
        offer.kind = Kind::App;
        assert_eq!(t.begin(&offer), Err(Begin::Refused(Reason::Unsupported)));
        assert!(t.flash.flash.erases.is_empty());
    }

    #[test]
    fn a_size_that_is_not_whole_sectors_is_unreadable() {
        let mut t = target(8);
        let mut offer = offer_of(&blob("de", 100));
        offer.size += 1;
        assert_eq!(t.begin(&offer), Err(Begin::Fault(Fault::Unreadable)));
        assert!(t.flash.flash.erases.is_empty());
    }

    #[test]
    fn a_failed_erase_is_a_flash_fault_with_nothing_open() {
        let mut t = target(8);
        t.flash.flash.fail_erase = true;
        assert_eq!(
            t.begin(&offer_of(&blob("de", 100))),
            Err(Begin::Fault(Fault::Flash))
        );
        assert_eq!(t.write(0, &[0; 4]), Err(Fault::Flash));
    }

    #[test]
    fn writes_must_come_in_order_and_within_the_offer() {
        let blob = blob("de", 6000);
        let mut t = target(8);
        t.begin(&offer_of(&blob)).unwrap();
        assert_eq!(t.write(10, &blob[10..20]), Err(Fault::Flash));
        assert_eq!(t.write(0, &blob[..100]), Ok(()));
        assert_eq!(t.write(0, &blob[..100]), Err(Fault::Flash));
        let past = vec![0; blob.len()];
        assert_eq!(t.write(100, &past), Err(Fault::Flash));
        assert_eq!(t.write(100, &blob[100..]), Ok(()));
        assert_eq!(t.finish(), Ok(()));
    }

    #[test]
    fn the_wrong_id_is_named_and_leaves_the_partition_invalid() {
        let blob = blob("de", 6000);
        let mut t = target(8);
        let mut offer = offer_of(&blob);
        offer.id = Id::new([9; 16]);
        t.begin(&offer).unwrap();
        assert_eq!(t.write(0, &blob[..4096]), Err(Fault::WrongId));
        t.abort();
        assert_eq!(peek(&t.flash.flash.bytes), Err(localepack::Error::Magic));
    }

    #[test]
    fn a_first_chunk_that_is_not_a_pack_is_unreadable() {
        let blob = blob("de", 6000);
        let mut t = target(8);
        t.begin(&offer_of(&blob)).unwrap();
        assert_eq!(t.write(0, &[0; 4096]), Err(Fault::Unreadable));
    }

    #[test]
    fn a_pack_that_does_not_hash_is_a_verify_fault_and_stays_invalid() {
        let mut blob = blob("de", 6000);
        let at = blob.len() - 10;
        blob[at] ^= 1;
        let mut t = target(8);
        assert_eq!(pull_all(&mut t, &blob), Err(Fault::Verify));
        assert_eq!(peek(&t.flash.flash.bytes), Err(localepack::Error::Magic));
        assert!(t.phases().is_some_and(|p| !p.written));
        // Released: abort reaches nothing, and a new offer begins afresh.
        t.abort();
        assert!(t.begin(&offer_of(&blob)).is_ok());
    }

    #[test]
    fn finish_before_all_the_bytes_is_a_fault() {
        let blob = blob("de", 6000);
        let mut t = target(8);
        t.begin(&offer_of(&blob)).unwrap();
        t.write(0, &blob[..4096]).unwrap();
        assert_eq!(t.finish(), Err(Fault::Flash));
        assert_eq!(peek(&t.flash.flash.bytes), Err(localepack::Error::Magic));
    }

    #[test]
    fn a_begin_over_an_open_write_starts_afresh() {
        let (first, second) = (blob("de", 6000), blob("fr", 7000));
        let mut t = target(8);
        t.begin(&offer_of(&first)).unwrap();
        t.write(0, &first[..4096]).unwrap();
        pull_all(&mut t, &second).unwrap();
        assert_eq!(
            localepack::parse(&t.flash.flash.bytes)
                .unwrap()
                .header()
                .tag
                .as_str(),
            "fr"
        );
    }

    #[test]
    fn a_normal_boot_refuses_what_it_could_not_take_or_holds() {
        let held = blob("en", 100);
        let new = blob("de", 100);
        let mut h = Handoff::new(
            8 * PAGE as u32,
            Some(Id::new(peek(&held).unwrap().id())),
            false,
        );
        assert_eq!(
            h.begin(&offer_of(&held)),
            Err(Begin::Refused(Reason::AlreadyHere))
        );
        let mut big = offer_of(&new);
        big.size = 9 * PAGE as u32;
        assert_eq!(h.begin(&big), Err(Begin::Refused(Reason::TooLarge)));
        let mut odd = offer_of(&new);
        odd.size += 1;
        assert_eq!(h.begin(&odd), Err(Begin::Fault(Fault::Unreadable)));
        let mut app = offer_of(&new);
        app.kind = Kind::App;
        assert_eq!(h.begin(&app), Err(Begin::Refused(Reason::Unsupported)));
        // Anything else is a restart, with nothing written.
        assert_eq!(h.begin(&offer_of(&new)), Err(Begin::Restart));
        assert_eq!(h.write(0, &[0]), Err(Fault::Flash));
        assert_eq!(h.finish(), Err(Fault::Flash));
    }

    #[test]
    fn a_barred_normal_boot_refuses_the_handoff_but_not_the_other_refusals_first() {
        let new = blob("de", 100);
        let mut h = Handoff::new(8 * PAGE as u32, None, true);
        assert_eq!(
            h.begin(&offer_of(&new)),
            Err(Begin::Refused(Reason::Unsupported))
        );
        let mut big = offer_of(&new);
        big.size = 9 * PAGE as u32;
        assert_eq!(h.begin(&big), Err(Begin::Refused(Reason::TooLarge)));
    }

    #[test]
    fn a_normal_boot_with_no_pack_holds_nothing_against_the_offer() {
        let new = blob("de", 100);
        let mut h = Handoff::new(8 * PAGE as u32, None, false);
        assert_eq!(h.begin(&offer_of(&new)), Err(Begin::Restart));
    }

    /// A target that records the calls it gets.
    #[derive(Default)]
    struct Log(Vec<&'static str>);

    impl Target for Log {
        fn begin(&mut self, _: &Offer) -> Result<(), Begin> {
            self.0.push("begin");
            Ok(())
        }
        fn write(&mut self, _: u32, _: &[u8]) -> Result<(), Fault> {
            self.0.push("write");
            Ok(())
        }
        fn finish(&mut self) -> Result<(), Fault> {
            self.0.push("finish");
            Ok(())
        }
        fn abort(&mut self) {
            self.0.push("abort");
        }
    }

    #[test]
    fn each_kind_goes_to_its_own_target() {
        let mut r = Routed::new(Log::default(), Log::default());
        let mut offer = offer_of(&blob("de", 100));
        offer.kind = Kind::App;
        r.begin(&offer).unwrap();
        r.write(0, &[]).unwrap();
        r.finish().unwrap();
        assert_eq!(r.app.0, ["begin", "write", "finish"]);
        assert!(r.pack.0.is_empty());
        // A finished write is released: abort reaches nobody.
        r.abort();
        assert_eq!(r.app.0.len(), 3);
        offer.kind = Kind::Locale;
        r.begin(&offer).unwrap();
        r.abort();
        assert_eq!(r.pack.0, ["begin", "abort"]);
    }

    #[test]
    fn a_begin_drops_what_was_open_and_a_refusal_leaves_nothing_open() {
        let mut r = Routed::new(Log::default(), Handoff::new(PAGE as u32, None, false));
        let mut offer = offer_of(&blob("de", 100));
        offer.kind = Kind::App;
        r.begin(&offer).unwrap();
        // The next offer is a pack, which restarts: the app write is dropped first.
        offer.kind = Kind::Locale;
        assert_eq!(r.begin(&offer), Err(Begin::Restart));
        assert_eq!(r.app.0, ["begin", "abort"]);
        assert_eq!(r.write(0, &[]), Err(Fault::Flash));
        assert_eq!(r.finish(), Err(Fault::Flash));
    }
}
