//! The write order against a fake partition that can lose power after any step.

use localepack::write::{Error, Flash, Offer, Verify, Writer};
use localepack::*;
use sha2::{Digest, Sha256 as Host};

const SECTORS: usize = 8;

/// A partition of `SECTORS` sectors. Each erase and each write is a step; after `budget`
/// steps power is lost: the next step is not applied (or, for a write, only its first `tear`
/// bytes are) and fails.
struct Fake {
    bytes: Vec<u8>,
    budget: usize,
    tear: usize,
    steps: usize,
}

#[derive(Debug, PartialEq, Eq)]
struct PowerLost;

impl Fake {
    fn new(old: &[u8]) -> Self {
        let mut bytes = vec![0xFF; SECTORS * PAGE];
        bytes[..old.len()].copy_from_slice(old);
        Fake {
            bytes,
            budget: usize::MAX,
            tear: 0,
            steps: 0,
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

    fn erase(&mut self, sector: usize) -> Result<(), PowerLost> {
        self.step()?;
        self.bytes[sector * PAGE..][..PAGE].fill(0xFF);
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
        Ok(())
    }
}

/// The "signature" is the pack's digest, which is all the test needs to tell right from wrong.
struct Digest32;

impl Verify for Digest32 {
    fn verify(&mut self, digest: &[u8; 32], sector: &[u8; PAGE]) -> bool {
        sector[..32] == digest[..]
    }
}

/// A pack of two sectors and more, with its signature sector.
fn blob(tag: &str, filler: u8) -> Vec<u8> {
    let font = vec![filler; 6000];
    let mut out = pack(
        tag,
        "v1",
        &[Font {
            role: "sans",
            weight: 400,
            bytes: &font,
        }],
        &[Some("Offline")],
    )
    .unwrap();
    let digest = Host::digest(&out);
    let mut sector = vec![0; PAGE];
    sector[..32].copy_from_slice(&digest);
    out.extend_from_slice(&sector);
    out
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
        w.push(c)?;
    }
    w.finish::<Host>(&mut [0; PAGE], &mut Digest32)
}

#[test]
fn a_whole_install() {
    let (old, new) = (blob("en", 1), blob("de", 2));
    for chunk in [1, 7, 95, 96, 97, 1000, PAGE, 1 << 20] {
        let mut flash = Fake::new(&old);
        install(&mut flash, &new, chunk).unwrap();
        let pack = parse::<Host>(&flash.bytes).unwrap();
        assert_eq!(pack.header().tag.as_str(), "de");
        assert_eq!(pack.font("sans", 400).unwrap(), &[2; 6000][..]);
        assert_eq!(pack.header().id(), offer(&new).id);
    }
}

#[test]
fn power_lost_after_every_step_is_never_a_valid_half() {
    let (old, new) = (blob("en", 1), blob("de", 2));
    for chunk in [1000, PAGE, 96, 5] {
        let steps = {
            let mut flash = Fake::new(&old);
            install(&mut flash, &new, chunk).unwrap();
            flash.steps
        };
        // The erases, then the body writes, then the header write last.
        assert!(steps > new.len() / PAGE + 1);
        for budget in 0..steps {
            // The cut step is lost whole or torn after some of its bytes.
            for tear in [0, 1, 40, 95, 96, 2000] {
                let mut flash = Fake::new(&old);
                flash.budget = budget;
                flash.tear = tear;
                assert_eq!(
                    install(&mut flash, &new, chunk),
                    Err(Error::Flash(PowerLost))
                );
                let read = parse::<Host>(&flash.bytes);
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
        let mut flash = Fake::new(&old);
        flash.budget = steps;
        install(&mut flash, &new, chunk).unwrap();
        assert_eq!(
            parse::<Host>(&flash.bytes).unwrap().header().tag.as_str(),
            "de"
        );
    }
}

#[test]
fn the_header_is_the_last_step() {
    let (old, new) = (blob("en", 1), blob("de", 2));
    let mut flash = Fake::new(&old);
    install(&mut flash, &new, 1000).unwrap();
    let steps = flash.steps;
    // With only the last step lost, the whole body is there and the partition is still no pack.
    let mut flash = Fake::new(&old);
    flash.budget = steps - 1;
    assert!(install(&mut flash, &new, 1000).is_err());
    assert_eq!(flash.bytes[HEADER..new.len()], new[HEADER..]);
    assert_eq!(peek(&flash.bytes), Err(localepack::Error::Magic));
}

#[test]
fn refusals_leave_the_partition_invalid() {
    let (old, new) = (blob("en", 1), blob("de", 2));

    // Wrong id.
    let mut flash = Fake::new(&old);
    let wrong = Offer {
        id: [9; 16],
        ..offer(&new)
    };
    let mut w = Writer::begin(&mut flash, wrong).unwrap();
    assert_eq!(w.push(&new[..HEADER]), Err(Error::Id));
    assert_eq!(w.push(&new[HEADER..200]), Err(Error::Failed));
    assert!(parse::<Host>(&flash.bytes).is_err());

    // Wrong size: the offer says more or less than the pack and its signature sector.
    for size in [new.len() + PAGE, new.len() - PAGE] {
        let mut flash = Fake::new(&old);
        let mut w = Writer::begin(
            &mut flash,
            Offer {
                size,
                ..offer(&new)
            },
        )
        .unwrap();
        assert_eq!(w.push(&new[..HEADER]), Err(Error::Length));
    }

    // Not a pack, and a format this app does not write.
    let mut flash = Fake::new(&old);
    let mut w = Writer::begin(&mut flash, offer(&new)).unwrap();
    assert_eq!(
        w.push(&[0; HEADER]),
        Err(Error::Header(localepack::Error::Magic))
    );
    let mut other = new.clone();
    other[40] = 2;
    let mut flash = Fake::new(&old);
    let mut w = Writer::begin(&mut flash, offer(&new)).unwrap();
    assert_eq!(
        w.push(&other[..HEADER]),
        Err(Error::Header(localepack::Error::Format(2)))
    );

    // Too much, too little.
    let mut flash = Fake::new(&old);
    let mut w = Writer::begin(&mut flash, offer(&new)).unwrap();
    assert_eq!(
        w.push(&[new.clone(), vec![0]].concat()),
        Err(Error::Overflow)
    );
    let mut flash = Fake::new(&old);
    let mut w = Writer::begin(&mut flash, offer(&new)).unwrap();
    w.push(&new[..new.len() - 1]).unwrap();
    assert_eq!(
        w.finish::<Host>(&mut [0; PAGE], &mut Digest32),
        Err(Error::Incomplete)
    );
    assert!(parse::<Host>(&flash.bytes).is_err());

    // An offer that does not fit.
    let mut flash = Fake::new(&old);
    for size in [0, PAGE, PAGE + 1, (SECTORS + 1) * PAGE] {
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
}

#[test]
fn a_damaged_body_or_signature_is_refused_before_the_header() {
    let (old, new) = (blob("en", 1), blob("de", 2));

    let mut bad = new.clone();
    bad[5000] ^= 1;
    let mut flash = Fake::new(&old);
    assert_eq!(install(&mut flash, &bad, 1000), Err(Error::Hash));
    assert_eq!(peek(&flash.bytes), Err(localepack::Error::Magic));

    // A signature over other bytes; the hash field is right.
    let mut bad = new.clone();
    let at = bad.len() - PAGE;
    bad[at] ^= 1;
    let mut flash = Fake::new(&old);
    assert_eq!(install(&mut flash, &bad, 1000), Err(Error::Signature));
    assert_eq!(peek(&flash.bytes), Err(localepack::Error::Magic));
}
