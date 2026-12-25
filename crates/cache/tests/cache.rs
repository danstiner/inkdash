//! The cache against a fake region that can lose power after any step.

use cache::{Cache, Error, Flash, HEADER, Kind, SECTOR, Step, USED};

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
            bytes: vec![0xFF; USED],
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

    fn size(&self) -> usize {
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

/// Writes one message through every step.
fn put(
    c: &mut Cache,
    f: &mut Fake,
    kind: Kind,
    key: u64,
    hash: u32,
    b: &[u8],
) -> Result<(), PowerLost> {
    assert!(c.begin(kind, key, hash, b));
    while c.step(f, b).map_err(|_| PowerLost)? == Step::More {}
    Ok(())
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
        )
        .unwrap();
    }
    let mut reopened = Cache::open(&mut f).unwrap();
    for (i, &(kind, key, len)) in cases.iter().enumerate() {
        let want = body(len, key as u8);
        assert_eq!(c.hash(kind, key), Some(10 + i as u32));
        assert_eq!(reopened.hash(kind, key), Some(10 + i as u32));
        assert_eq!(get(&mut c, &mut f, kind, key), Some(want.clone()));
        assert_eq!(get(&mut reopened, &mut f, kind, key), Some(want));
    }
    assert_eq!(c.hash(Kind::Recipe, 99), None);
    assert_eq!(c.hash(Kind::Photo, 3), None);
}

#[test]
fn rewriting_a_key_replaces_it_in_the_same_slot() {
    let mut f = Fake::new();
    let mut c = Cache::open(&mut f).unwrap();
    put(&mut c, &mut f, Kind::Recipe, 1, 1, &body(100, 1)).unwrap();
    put(&mut c, &mut f, Kind::Recipe, 2, 1, &body(100, 2)).unwrap();
    put(&mut c, &mut f, Kind::Recipe, 1, 2, &body(300, 3)).unwrap();
    for c in [&mut c, &mut Cache::open(&mut f).unwrap()] {
        assert_eq!(c.hash(Kind::Recipe, 1), Some(2));
        assert_eq!(get(c, &mut f, Kind::Recipe, 1), Some(body(300, 3)));
        assert_eq!(get(c, &mut f, Kind::Recipe, 2), Some(body(100, 2)));
    }
    // One copy on flash: with the newer one gone, the older does not come back.
    f.bytes[128 * 1024..][..SECTOR].fill(0xFF);
    assert_eq!(Cache::open(&mut f).unwrap().hash(Kind::Recipe, 1), None);
}

#[test]
fn the_oldest_written_gives_way_after_a_restart_too() {
    let mut f = Fake::new();
    let mut c = Cache::open(&mut f).unwrap();
    for key in 0..32 {
        put(&mut c, &mut f, Kind::Recipe, key, 1, &body(50, key as u8)).unwrap();
    }
    let mut c = Cache::open(&mut f).unwrap();
    for (new, gone) in [(100, 0), (101, 1)] {
        put(&mut c, &mut f, Kind::Recipe, new, 1, &body(60, 9)).unwrap();
        assert_eq!(c.hash(Kind::Recipe, gone), None);
        assert!((gone + 1..32).all(|key| c.hash(Kind::Recipe, key).is_some()));
    }
    assert!(c.hash(Kind::Recipe, 100).is_some());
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
                )
                .unwrap();
            }
            put(&mut c, &mut f, Kind::Cookbook, 7, 1, &body(300, 7)).unwrap();
            f.steps = 0;
            f.budget = budget;
            f.tear = tear;
            let cut = put(&mut c, &mut f, Kind::Recipe, 77, 2, &new).is_err();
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
        put(&mut c, &mut f, Kind::Recipe, key, 1, &body(200, key as u8)).unwrap();
    }
    let slot = |n: usize| 128 * 1024 + n * 32 * 1024;
    f.bytes[slot(0) + 5] ^= 1; // key 1: a header byte
    f.bytes[slot(1) + HEADER + 10] ^= 1; // key 2: a body byte
    // key 3: another format under a valid checksum
    f.bytes[slot(2)] = 2;
    let crc = crc32(&f.bytes[slot(2)..slot(2) + HEADER - 4]);
    f.bytes[slot(2) + HEADER - 4..slot(2) + HEADER].copy_from_slice(&crc.to_le_bytes());
    let mut c = Cache::open(&mut f).unwrap();
    assert_eq!(c.hash(Kind::Recipe, 1), None);
    assert_eq!(c.hash(Kind::Recipe, 3), None);
    assert_eq!(get(&mut c, &mut f, Kind::Recipe, 4), Some(body(200, 4)));
    // The body's checksum is checked on read, which drops the slot.
    assert!(c.hash(Kind::Recipe, 2).is_some());
    assert_eq!(get(&mut c, &mut f, Kind::Recipe, 2), None);
    assert_eq!(c.hash(Kind::Recipe, 2), None);
    assert_eq!(Cache::open(&mut f).unwrap().hash(Kind::Recipe, 2), None);
    // Empty slots are taken before anything is given up.
    put(&mut c, &mut f, Kind::Recipe, 9, 1, &body(10, 9)).unwrap();
    assert_eq!(get(&mut c, &mut f, Kind::Recipe, 4), Some(body(200, 4)));
}

#[test]
fn a_long_body_a_short_buffer_a_small_region_and_another_body_are_refused() {
    let mut f = Fake::new();
    let mut c = Cache::open(&mut f).unwrap();
    assert!(!c.begin(Kind::Recipe, 1, 1, &body(Kind::Recipe.capacity() + 1, 0)));
    put(&mut c, &mut f, Kind::Recipe, 1, 1, &body(100, 0)).unwrap();
    assert_eq!(
        c.read(&mut f, Kind::Recipe, 1, &mut [0; 99]),
        Err(Error::Buffer)
    );
    // A step with another body ends the write: of the same length, at the header.
    for other in [body(99, 0), body(100, 5)] {
        assert!(c.begin(Kind::Recipe, 2, 1, &body(100, 0)));
        while c.writing() {
            if let Err(e) = c.step(&mut f, &other) {
                assert_eq!(e, Error::Body);
            }
        }
        assert_eq!(c.hash(Kind::Recipe, 2), None);
    }
    f.bytes.truncate(USED - 1);
    assert!(matches!(Cache::open(&mut f), Err(Error::Region)));
}

#[test]
fn a_write_begun_over_an_open_one_ends_it_where_it_is() {
    let mut f = Fake::new();
    let mut c = Cache::open(&mut f).unwrap();
    put(&mut c, &mut f, Kind::Recipe, 1, 1, &body(100, 1)).unwrap();
    put(&mut c, &mut f, Kind::Recipe, 2, 1, &body(100, 2)).unwrap();
    // Not stepped: key 1 is as it was. Stepped once: key 2 is gone.
    assert!(c.begin(Kind::Recipe, 1, 2, &body(100, 3)));
    assert!(c.begin(Kind::Recipe, 2, 2, &body(100, 4)));
    assert_eq!(c.step(&mut f, &body(100, 4)), Ok(Step::More));
    put(&mut c, &mut f, Kind::Recipe, 3, 1, &body(100, 5)).unwrap();
    for c in [&mut c, &mut Cache::open(&mut f).unwrap()] {
        assert_eq!(get(c, &mut f, Kind::Recipe, 1), Some(body(100, 1)));
        assert_eq!(c.hash(Kind::Recipe, 2), None);
        assert_eq!(get(c, &mut f, Kind::Recipe, 3), Some(body(100, 5)));
    }
}
