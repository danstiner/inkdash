//! The cache against a fake region that can lose power after any step.

use cache::{Cache, Flash, HEADER, Kind, Meta, Refused, SECTOR, Step, USED, Write};

#[derive(Debug, PartialEq, Eq)]
struct PowerLost;

/// Each erase and write is a step; after `budget` steps power is lost: the next step is not
/// applied (a write applies its first `tear` bytes) and fails.
struct Fake {
    bytes: Vec<u8>,
    budget: usize,
    tear: usize,
    steps: usize,
}

impl Fake {
    fn new() -> Self {
        Fake {
            bytes: vec![0xFF; 12 * 1024 * 1024],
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

    fn erase(&mut self, offset: usize) -> Result<(), PowerLost> {
        self.step()?;
        assert_eq!(offset % SECTOR, 0);
        self.bytes[offset..offset + SECTOR].fill(0xFF);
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
        assert!(dst.iter().all(|&b| b == 0xFF), "write onto unerased bytes");
        dst.copy_from_slice(&bytes[..n]);
        lost
    }

    fn read(&mut self, offset: usize, buf: &mut [u8]) -> Result<(), PowerLost> {
        buf.copy_from_slice(&self.bytes[offset..offset + buf.len()]);
        Ok(())
    }
}

fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0u32, |mut c, &b| {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
        c
    })
}

fn body(len: usize, seed: u8) -> Vec<u8> {
    (0..len).map(|i| (i as u8).wrapping_mul(7) ^ seed).collect()
}

/// Writes one message through every step; returns how many steps it took.
fn put(
    c: &mut Cache,
    f: &mut Fake,
    kind: Kind,
    key: u64,
    rev: u32,
    b: &[u8],
    shown: Option<(Kind, u64)>,
) -> Result<usize, PowerLost> {
    let mut w: Write = c.begin(kind, key, rev, b, shown).unwrap();
    let mut n = 1;
    while c.step(f, &mut w, b).map_err(|_| PowerLost)? == Step::More {
        n += 1;
    }
    Ok(n)
}

fn get(c: &mut Cache, f: &mut Fake, kind: Kind, key: u64) -> Option<Vec<u8>> {
    let mut out = vec![0; kind.capacity()];
    let n = c.read(f, kind, key, &mut out).unwrap()?;
    out.truncate(n);
    Some(out)
}

#[test]
fn a_slot_reads_back_what_was_written_at_every_size_and_kind_and_reopens_the_same() {
    let mut f = Fake::new();
    let mut c = Cache::open(&mut f).unwrap();
    assert_eq!(USED, 3_407_872);
    let cases = [
        (Kind::Cookbook, 1, 0),
        (Kind::Cookbook, 2, Kind::Cookbook.capacity()),
        (Kind::Recipe, 3, SECTOR - HEADER),
        (Kind::Recipe, 4, SECTOR - HEADER + 1),
        (Kind::Recipe, 5, 5000),
        (Kind::Photo, 6, Kind::Photo.capacity()),
        (Kind::Photo, u64::MAX, 20_000),
    ];
    for (i, &(kind, key, len)) in cases.iter().enumerate() {
        put(
            &mut c,
            &mut f,
            kind,
            key,
            10 + i as u32,
            &body(len, key as u8),
            None,
        )
        .unwrap();
    }
    let mut reopened = Cache::open(&mut f).unwrap();
    for (i, &(kind, key, len)) in cases.iter().enumerate() {
        let want = body(len, key as u8);
        let meta = Meta {
            rev: 10 + i as u32,
            len,
        };
        assert_eq!(c.find(kind, key), Some(meta));
        assert_eq!(reopened.find(kind, key), Some(meta));
        assert_eq!(get(&mut c, &mut f, kind, key), Some(want.clone()));
        assert_eq!(get(&mut reopened, &mut f, kind, key), Some(want));
    }
    assert_eq!(c.find(Kind::Recipe, 99), None);
    assert_eq!(c.find(Kind::Photo, 3), None);
}

#[test]
fn rewriting_a_key_replaces_it_in_the_same_slot() {
    let mut f = Fake::new();
    let mut c = Cache::open(&mut f).unwrap();
    put(&mut c, &mut f, Kind::Recipe, 1, 1, &body(100, 1), None).unwrap();
    put(&mut c, &mut f, Kind::Recipe, 2, 1, &body(100, 2), None).unwrap();
    put(&mut c, &mut f, Kind::Recipe, 1, 2, &body(300, 3), None).unwrap();
    for c in [&mut c, &mut Cache::open(&mut f).unwrap()] {
        assert_eq!(c.find(Kind::Recipe, 1), Some(Meta { rev: 2, len: 300 }));
        assert_eq!(get(c, &mut f, Kind::Recipe, 1), Some(body(300, 3)));
        assert_eq!(get(c, &mut f, Kind::Recipe, 2), Some(body(100, 2)));
    }
}

#[test]
fn the_oldest_gives_way_and_never_the_one_on_screen() {
    let mut f = Fake::new();
    let mut c = Cache::open(&mut f).unwrap();
    for key in 0..32 {
        put(
            &mut c,
            &mut f,
            Kind::Recipe,
            key,
            1,
            &body(50, key as u8),
            None,
        )
        .unwrap();
    }
    // Full: key 0 is the oldest, and on screen, so key 1 goes.
    let shown = Some((Kind::Recipe, 0));
    put(&mut c, &mut f, Kind::Recipe, 100, 1, &body(60, 9), shown).unwrap();
    assert!(c.find(Kind::Recipe, 0).is_some());
    assert!(c.find(Kind::Recipe, 1).is_none());
    assert!(c.find(Kind::Recipe, 2).is_some());
    // Without a recipe on screen, the oldest now is key 0.
    put(&mut c, &mut f, Kind::Recipe, 101, 1, &body(60, 9), None).unwrap();
    assert!(c.find(Kind::Recipe, 0).is_none());
    // A rewrite of the one on screen lands elsewhere and replaces it when whole.
    let shown = Some((Kind::Recipe, 2));
    put(&mut c, &mut f, Kind::Recipe, 2, 5, &body(70, 4), shown).unwrap();
    let mut reopened = Cache::open(&mut f).unwrap();
    for c in [&mut c, &mut reopened] {
        assert_eq!(c.find(Kind::Recipe, 2), Some(Meta { rev: 5, len: 70 }));
        assert_eq!(get(c, &mut f, Kind::Recipe, 2), Some(body(70, 4)));
        assert!(c.find(Kind::Recipe, 3).is_none());
        assert!(c.find(Kind::Recipe, 4).is_some());
    }
    // Cookbooks: two slots, so the one on screen keeps the other free to be written.
    put(&mut c, &mut f, Kind::Cookbook, 1, 1, &body(10, 1), None).unwrap();
    put(&mut c, &mut f, Kind::Cookbook, 2, 1, &body(10, 2), None).unwrap();
    put(
        &mut c,
        &mut f,
        Kind::Cookbook,
        3,
        1,
        &body(10, 3),
        Some((Kind::Cookbook, 1)),
    )
    .unwrap();
    assert!(c.find(Kind::Cookbook, 1).is_some());
    assert!(c.find(Kind::Cookbook, 2).is_none());
    assert!(c.find(Kind::Cookbook, 3).is_some());
}

#[test]
fn a_power_cut_at_every_step_and_torn_write_leaves_each_slot_empty_or_whole() {
    let old = [body(5000, 1), body(5000, 2)];
    let new = body(9000, 3);
    // 9000 bytes and a header are 3 sectors: an erase and a write each, then the header.
    const OPS: usize = 7;
    for tear in [0, 7, 39] {
        for budget in 0..=OPS {
            let mut f = Fake::new();
            let mut c = Cache::open(&mut f).unwrap();
            for key in 0..32 {
                put(
                    &mut c,
                    &mut f,
                    Kind::Recipe,
                    key,
                    1,
                    &old[(key % 2) as usize],
                    None,
                )
                .unwrap();
            }
            put(&mut c, &mut f, Kind::Cookbook, 7, 1, &body(300, 7), None).unwrap();
            f.steps = 0;
            f.budget = budget;
            f.tear = tear;
            let cut = put(&mut c, &mut f, Kind::Recipe, 77, 2, &new, None).is_err();
            assert_eq!(cut, budget < OPS);
            f.budget = usize::MAX;
            let mut c = Cache::open(&mut f).unwrap();
            let at = format!("budget {budget} tear {tear}");
            assert_eq!(
                get(&mut c, &mut f, Kind::Recipe, 77),
                (!cut).then(|| new.clone()),
                "{at}"
            );
            assert_eq!(
                get(&mut c, &mut f, Kind::Cookbook, 7),
                Some(body(300, 7)),
                "{at}"
            );
            let mut empty = Vec::new();
            for key in 0..32 {
                match get(&mut c, &mut f, Kind::Recipe, key) {
                    Some(b) => assert_eq!(b, old[(key % 2) as usize], "key {key} {at}"),
                    None => empty.push(key),
                }
            }
            // The oldest, key 0, is the only one that gave way: whole until its first erase.
            assert_eq!(empty, if budget == 0 { vec![] } else { vec![0] }, "{at}");
        }
    }
}

#[test]
fn a_corrupt_header_or_body_or_another_format_reads_as_empty() {
    let mut f = Fake::new();
    let mut c = Cache::open(&mut f).unwrap();
    for key in 1..=4 {
        put(
            &mut c,
            &mut f,
            Kind::Recipe,
            key,
            1,
            &body(200, key as u8),
            None,
        )
        .unwrap();
    }
    let slot = |n: usize| 128 * 1024 + n * 32 * 1024;
    f.bytes[slot(0) + 5] ^= 1; // key 1: a header byte
    f.bytes[slot(1) + HEADER + 10] ^= 1; // key 2: a body byte
    // key 3: another format under a valid checksum
    f.bytes[slot(2)] = 2;
    let crc = crc32(&f.bytes[slot(2)..slot(2) + HEADER - 4]);
    f.bytes[slot(2) + HEADER - 4..slot(2) + HEADER].copy_from_slice(&crc.to_le_bytes());
    let mut c = Cache::open(&mut f).unwrap();
    assert_eq!(c.find(Kind::Recipe, 1), None);
    assert_eq!(c.find(Kind::Recipe, 3), None);
    assert_eq!(get(&mut c, &mut f, Kind::Recipe, 4), Some(body(200, 4)));
    // The body's checksum is checked on read, which drops the slot.
    assert!(c.find(Kind::Recipe, 2).is_some());
    assert_eq!(get(&mut c, &mut f, Kind::Recipe, 2), None);
    assert_eq!(c.find(Kind::Recipe, 2), None);
    assert_eq!(Cache::open(&mut f).unwrap().find(Kind::Recipe, 2), None);
    // Empty slots are taken before anything is given up.
    put(&mut c, &mut f, Kind::Recipe, 9, 1, &body(10, 9), None).unwrap();
    assert_eq!(get(&mut c, &mut f, Kind::Recipe, 4), Some(body(200, 4)));
}

#[test]
fn a_body_too_long_for_its_slot_is_refused_and_a_short_buffer_is_an_error() {
    let mut f = Fake::new();
    let mut c = Cache::open(&mut f).unwrap();
    let long = body(Kind::Recipe.capacity() + 1, 0);
    assert!(c.begin(Kind::Recipe, 1, 1, &long, None).is_err());
    put(&mut c, &mut f, Kind::Recipe, 1, 1, &body(100, 0), None).unwrap();
    assert!(c.read(&mut f, Kind::Recipe, 1, &mut [0; 99]).is_err());
}

#[test]
fn a_region_smaller_than_the_slots_is_refused() {
    let mut f = Fake::new();
    f.bytes.truncate(USED - 1);
    assert!(Cache::open(&mut f).is_err());
}

#[test]
fn a_second_write_cannot_begin_until_the_first_ends_and_none_shares_a_slot() {
    let mut f = Fake::new();
    let mut c = Cache::open(&mut f).unwrap();
    let b = body(100, 1);
    let w = c.begin(Kind::Recipe, 1, 1, &b, None).unwrap();
    assert_eq!(
        c.begin(Kind::Recipe, 2, 1, &b, None).unwrap_err(),
        Refused::Busy
    );
    c.abandon(w);
    let mut w = c.begin(Kind::Recipe, 2, 1, &b, None).unwrap();
    while c.step(&mut f, &mut w, &b).unwrap() == Step::More {}
    let mut w = c.begin(Kind::Recipe, 3, 1, &b, None).unwrap();
    assert_eq!(
        c.begin(Kind::Recipe, 4, 1, &b, None).unwrap_err(),
        Refused::Busy
    );
    assert_eq!(
        c.step(&mut f, &mut w, &body(99, 1)),
        Err(cache::Error::Misuse)
    );
    assert!(c.begin(Kind::Recipe, 4, 1, &b, None).is_err());
    c.abandon(w);
    c.begin(Kind::Recipe, 4, 1, &b, None).unwrap();
}

#[test]
fn an_abandoned_write_hides_nothing_until_its_first_erase() {
    let mut f = Fake::new();
    let mut c = Cache::open(&mut f).unwrap();
    put(&mut c, &mut f, Kind::Recipe, 1, 1, &body(100, 1), None).unwrap();
    let w = c.begin(Kind::Recipe, 1, 2, &body(100, 2), None).unwrap();
    c.abandon(w);
    assert_eq!(get(&mut c, &mut f, Kind::Recipe, 1), Some(body(100, 1)));
}

#[test]
fn a_replaced_copy_is_erased_and_does_not_come_back_after_a_cut_or_an_eviction() {
    let shown = Some((Kind::Recipe, 1));
    // The new copy is whole after 3 flash steps; the 4th erases the old one.
    for budget in [3, 4] {
        let mut f = Fake::new();
        let mut c = Cache::open(&mut f).unwrap();
        put(&mut c, &mut f, Kind::Recipe, 1, 1, &body(100, 1), None).unwrap();
        f.steps = 0;
        f.budget = budget;
        let cut = put(&mut c, &mut f, Kind::Recipe, 1, 2, &body(100, 2), shown).is_err();
        assert_eq!(cut, budget == 3);
        f.budget = usize::MAX;
        let mut c = Cache::open(&mut f).unwrap();
        assert_eq!(c.find(Kind::Recipe, 1), Some(Meta { rev: 2, len: 100 }));
        // The newer copy goes (slot 1 of the recipes); the older must not return.
        f.bytes[128 * 1024 + 32 * 1024..][..SECTOR].fill(0xFF);
        let c2 = Cache::open(&mut f).unwrap();
        assert_eq!(c2.find(Kind::Recipe, 1), None, "budget {budget}");
        assert_eq!(get(&mut c, &mut f, Kind::Recipe, 1), None);
    }
}
