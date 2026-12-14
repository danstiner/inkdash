//! The write order against a fake partition that can lose power after any step.

use localepack::write::{BLOCK, Error, Flash, Offer, Writer, erase_len};
use localepack::*;

/// A partition of sectors. Each erase and each write is a step; after `budget` steps power is
/// lost: the next step is not applied (or, for a write, only its first `tear` bytes are) and
/// fails. It remembers every erase.
struct Fake {
    bytes: Vec<u8>,
    budget: usize,
    tear: usize,
    steps: usize,
    erases: Vec<(usize, usize)>,
    /// Reads of exactly the header, which only the read-back makes, come back wrong.
    garble_header_reads: bool,
}

#[derive(Debug, PartialEq, Eq)]
struct PowerLost;

impl Fake {
    /// `sectors` long, holding `old`.
    fn new(sectors: usize, old: &[u8]) -> Self {
        let mut bytes = vec![0xFF; sectors * PAGE];
        bytes[..old.len()].copy_from_slice(old);
        Fake {
            bytes,
            budget: usize::MAX,
            tear: 0,
            steps: 0,
            erases: Vec::new(),
            garble_header_reads: false,
        }
    }

    fn step(&mut self) -> Result<(), PowerLost> {
        if self.steps == self.budget {
            return Err(PowerLost);
        }
        self.steps += 1;
        Ok(())
    }
}

impl Flash for Fake {
    type Error = PowerLost;

    fn len(&self) -> usize {
        self.bytes.len()
    }

    fn erase(&mut self, offset: usize, len: usize) -> Result<(), PowerLost> {
        self.step()?;
        assert_eq!(offset % PAGE, 0);
        assert!(
            len == PAGE || (len == BLOCK && offset.is_multiple_of(BLOCK)),
            "{len} at {offset}"
        );
        self.bytes[offset..][..len].fill(0xFF);
        self.erases.push((offset, len));
        Ok(())
    }

    fn write(&mut self, offset: usize, bytes: &[u8]) -> Result<(), PowerLost> {
        let lost = self.step();
        let n = if lost.is_err() {
            self.tear.min(bytes.len())
        } else {
            bytes.len()
        };
        let dst = &mut self.bytes[offset..offset + n];
        assert!(
            dst.iter().all(|&b| b == 0xFF),
            "write onto unerased bytes at {offset}"
        );
        dst.copy_from_slice(&bytes[..n]);
        lost
    }

    fn read(&mut self, offset: usize, buf: &mut [u8]) -> Result<(), PowerLost> {
        buf.copy_from_slice(&self.bytes[offset..offset + buf.len()]);
        if self.garble_header_reads && buf.len() == HEADER {
            buf[0] ^= 1;
        }
        Ok(())
    }
}

/// A pack with a font of `font` bytes.
fn blob(tag: &str, filler: u8, font: usize) -> Vec<u8> {
    let font = vec![filler; font];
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

/// A pack of two sectors and more.
fn small(tag: &str, filler: u8) -> Vec<u8> {
    blob(tag, filler, 6000)
}

/// A pack of a few blocks and a tail of sectors.
fn big(tag: &str, filler: u8) -> Vec<u8> {
    blob(tag, filler, 2 * BLOCK + 3 * PAGE + 100)
}

fn offer(blob: &[u8]) -> Offer {
    Offer {
        id: peek(blob).unwrap().id(),
        size: blob.len(),
    }
}

fn install(flash: &mut Fake, blob: &[u8], chunk: usize) -> Result<(), Error<PowerLost>> {
    let mut w = Writer::begin(flash, offer(blob))?;
    for c in blob.chunks(chunk) {
        w.push(flash, c)?;
    }
    w.finish(flash, &mut [0; PAGE])
}

#[test]
fn a_whole_install() {
    let (old, new) = (small("en", 1), small("de", 2));
    for chunk in [1, 7, 95, 96, 97, 1000, PAGE, 1 << 20] {
        let mut flash = Fake::new(8, &old);
        install(&mut flash, &new, chunk).unwrap();
        let pack = parse(&flash.bytes).unwrap();
        assert_eq!(pack.header().tag.as_str(), "de");
        assert_eq!(pack.font("sans-400").unwrap(), &[2; 6000][..]);
        assert_eq!(pack.header().id(), offer(&new).id);
    }
}

/// Power lost at each step of an install of `new` over `old`, torn after each of `tears` bytes.
fn power_cuts(sectors: usize, old: &[u8], new: &[u8], chunks: &[usize], tears: &[usize]) {
    for &chunk in chunks {
        let steps = {
            let mut flash = Fake::new(sectors, old);
            install(&mut flash, new, chunk).unwrap();
            flash.steps
        };
        for budget in 0..steps {
            // The cut step is lost whole or torn after some of its bytes.
            for &tear in tears {
                let mut flash = Fake::new(sectors, old);
                flash.budget = budget;
                flash.tear = tear;
                assert_eq!(
                    install(&mut flash, new, chunk),
                    Err(Error::Flash(PowerLost))
                );
                let read = parse(&flash.bytes);
                if budget == 0 {
                    // Nothing happened: the old pack stands.
                    assert_eq!(read.unwrap().header().tag.as_str(), "en");
                } else if budget == steps - 1 && tear >= HEADER {
                    // The header landed whole and the cut came after it: the new pack.
                    assert_eq!(read.unwrap().header().tag.as_str(), "de");
                } else {
                    // The first erase is done: no magic, or a torn header that fails its hash.
                    assert!(read.is_err(), "chunk {chunk} budget {budget} tear {tear}");
                }
            }
        }
        // Past the last step the install is whole.
        let mut flash = Fake::new(sectors, old);
        flash.budget = steps;
        install(&mut flash, new, chunk).unwrap();
        assert_eq!(parse(&flash.bytes).unwrap().header().tag.as_str(), "de");
    }
}

#[test]
fn power_lost_after_every_step_is_never_a_valid_half() {
    let (old, new) = (small("en", 1), small("de", 2));
    power_cuts(
        8,
        &old,
        &new,
        &[1000, PAGE, 96, 5],
        &[0, 1, 40, 95, 96, 2000],
    );
}

#[test]
fn power_lost_while_blocks_are_erased_is_never_a_valid_half() {
    let (old, new) = (big("en", 1), big("de", 2));
    power_cuts(160, &old, &new, &[PAGE, 20_000], &[0, 95, 96, 2000]);
}

#[test]
fn the_header_is_the_last_step() {
    let (old, new) = (small("en", 1), small("de", 2));
    let mut flash = Fake::new(8, &old);
    install(&mut flash, &new, 1000).unwrap();
    let steps = flash.steps;
    // With only the last step lost, the whole body is there and the partition is still no pack.
    let mut flash = Fake::new(8, &old);
    flash.budget = steps - 1;
    assert!(install(&mut flash, &new, 1000).is_err());
    assert_eq!(flash.bytes[HEADER..new.len()], new[HEADER..]);
    assert_eq!(peek(&flash.bytes), Err(localepack::Error::Magic));
}

#[test]
fn the_first_sector_is_erased_first_and_the_old_pack_is_gone_with_it() {
    for (old, new) in [
        (small("en", 1), small("de", 2)),
        (big("en", 1), big("de", 2)),
    ] {
        let mut flash = Fake::new(160, &old);
        Writer::begin(&mut flash, offer(&new)).unwrap();
        let (offset, _) = flash.erases[0];
        assert_eq!((flash.erases.len(), offset), (1, 0));
        assert_eq!(peek(&flash.bytes), Err(localepack::Error::Magic));
    }
}

#[test]
fn every_sector_is_erased_once_and_nothing_past_the_pack_is_touched() {
    for (len, new) in [
        (0, small("de", 2)),
        (BLOCK - 300, blob("de", 2, BLOCK - 300)),
        (BLOCK, blob("de", 2, BLOCK)),
        (3 * BLOCK, blob("de", 2, 3 * BLOCK)),
        (0, big("de", 2)),
    ] {
        for chunk in [96, 1000, PAGE, BLOCK + 1] {
            let mut flash = Fake::new(160, &small("en", 1));
            install(&mut flash, &new, chunk).unwrap();
            let mut times = [0_u8; 160];
            for &(offset, n) in &flash.erases {
                for t in &mut times[offset / PAGE..(offset + n) / PAGE] {
                    *t += 1;
                }
            }
            let sectors = new.len() / PAGE;
            assert!(
                times[..sectors].iter().all(|&t| t == 1)
                    && times[sectors..].iter().all(|&t| t == 0),
                "font {len}, chunk {chunk}"
            );
            // Blocks while a whole block of the pack is left, sectors for the tail.
            let blocks = flash.erases.iter().filter(|e| e.1 == BLOCK).count();
            assert_eq!(blocks, new.len() / BLOCK, "font {len}, chunk {chunk}");
        }
    }
}

#[test]
fn erasing_stays_a_step_ahead_of_the_writes() {
    let new = big("de", 2);
    let mut flash = Fake::new(160, &small("en", 1));
    let mut w = Writer::begin(&mut flash, offer(&new)).unwrap();
    // Only the first block, not the pack.
    assert_eq!(flash.erases, [(0, BLOCK)]);
    for c in new[..BLOCK].chunks(PAGE) {
        w.push(&mut flash, c).unwrap();
    }
    assert_eq!(flash.erases.len(), 1);
    w.push(&mut flash, &new[BLOCK..BLOCK + PAGE]).unwrap();
    assert_eq!(flash.erases, [(0, BLOCK), (BLOCK, BLOCK)]);
}

#[test]
fn the_plan_for_each_size() {
    assert_eq!(erase_len(0, PAGE), PAGE);
    assert_eq!(erase_len(0, BLOCK), BLOCK);
    assert_eq!(erase_len(0, BLOCK + PAGE), BLOCK);
    assert_eq!(erase_len(BLOCK, BLOCK + PAGE), PAGE);
    // One sector short of a block: sectors all the way.
    assert_eq!(erase_len(0, BLOCK - PAGE), PAGE);
    // A size that is not a whole sector counts up to one.
    assert_eq!(erase_len(0, BLOCK - 1), BLOCK);
}

#[test]
fn refusals_leave_the_partition_invalid() {
    let (old, new) = (small("en", 1), small("de", 2));

    // Wrong id.
    let mut flash = Fake::new(8, &old);
    let wrong = Offer {
        id: [9; 16],
        ..offer(&new)
    };
    let mut w = Writer::begin(&mut flash, wrong).unwrap();
    assert_eq!(w.push(&mut flash, &new[..HEADER]), Err(Error::Id));
    assert_eq!(w.push(&mut flash, &new[HEADER..200]), Err(Error::Failed));
    assert!(parse(&flash.bytes).is_err());

    // Wrong size: the offer says more or less than the pack.
    for size in [new.len() + PAGE, new.len() - PAGE] {
        let mut flash = Fake::new(8, &old);
        let mut w = Writer::begin(
            &mut flash,
            Offer {
                size,
                ..offer(&new)
            },
        )
        .unwrap();
        assert_eq!(w.push(&mut flash, &new[..HEADER]), Err(Error::Length));
    }

    // Not a pack, and a format this app does not write.
    let mut flash = Fake::new(8, &old);
    let mut w = Writer::begin(&mut flash, offer(&new)).unwrap();
    assert_eq!(
        w.push(&mut flash, &[0; HEADER]),
        Err(Error::Header(localepack::Error::Magic))
    );
    let mut other = new.clone();
    other[40] = 2;
    let mut flash = Fake::new(8, &old);
    let mut w = Writer::begin(&mut flash, offer(&new)).unwrap();
    assert_eq!(
        w.push(&mut flash, &other[..HEADER]),
        Err(Error::Header(localepack::Error::Format(2)))
    );

    // Too much, too little.
    let mut flash = Fake::new(8, &old);
    let mut w = Writer::begin(&mut flash, offer(&new)).unwrap();
    assert_eq!(
        w.push(&mut flash, &[new.clone(), vec![0]].concat()),
        Err(Error::Overflow)
    );
    let mut flash = Fake::new(8, &old);
    let mut w = Writer::begin(&mut flash, offer(&new)).unwrap();
    w.push(&mut flash, &new[..new.len() - 1]).unwrap();
    assert_eq!(w.finish(&mut flash, &mut [0; PAGE]), Err(Error::Incomplete));
    assert!(parse(&flash.bytes).is_err());

    // An offer that does not fit, and nothing is erased for one.
    let mut flash = Fake::new(8, &old);
    for size in [0, 1, PAGE + 1, 9 * PAGE] {
        assert!(matches!(
            Writer::begin(
                &mut flash,
                Offer {
                    size,
                    ..offer(&new)
                }
            ),
            Err(Error::Size)
        ));
    }
    assert!(flash.erases.is_empty());
    assert_eq!(parse(&flash.bytes).unwrap().header().tag.as_str(), "en");
}

#[test]
fn a_damaged_body_is_refused_before_the_header() {
    let (old, new) = (small("en", 1), small("de", 2));
    let mut bad = new.clone();
    bad[5000] ^= 1;
    let mut flash = Fake::new(8, &old);
    assert_eq!(install(&mut flash, &bad, 1000), Err(Error::Hash));
    assert_eq!(peek(&flash.bytes), Err(localepack::Error::Magic));
}

#[test]
fn a_header_that_does_not_read_back_is_an_error() {
    let (old, new) = (small("en", 1), small("de", 2));
    let mut flash = Fake::new(8, &old);
    flash.garble_header_reads = true;
    assert_eq!(install(&mut flash, &new, 1000), Err(Error::Readback));
}
