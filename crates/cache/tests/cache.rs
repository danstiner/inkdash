//! The cache against a fake region that can lose power after any step.

use cache::{CAPACITY, Cache, Flash, HEADER, Kind, SECTOR, SLOT};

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
            bytes: vec![0xFF; 65 * SLOT],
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

fn body(len: usize, seed: u8) -> Vec<u8> {
    (0..len).map(|i| (i as u8).wrapping_mul(7) ^ seed).collect()
}

/// Writes one message through every step.
fn put(
    c: &mut Cache,
    f: &mut Fake,
    kind: Kind,
    key: u64,
    etag: u32,
    b: &[u8],
) -> Result<(), PowerLost> {
    assert!(c.begin(kind, key, etag, b.len()));
    while c.writing() {
        c.step(f, b).map_err(|_| PowerLost)?;
    }
    Ok(())
}

fn get(c: &mut Cache, f: &mut Fake, kind: Kind, key: u64) -> Option<Vec<u8>> {
    let mut out = vec![0; CAPACITY];
    let n = c.read(f, kind, key, &mut out).unwrap()?;
    out.truncate(n);
    Some(out)
}

#[test]
fn a_slot_reads_back_what_was_written_at_every_size_and_kind_and_reopens_the_same() {
    let mut f = Fake::new();
    let mut c = Cache::open(&mut f).unwrap();
    let cases = [
        (Kind::Cookbook, 2, 40_000),
        (Kind::Recipe, 1, 0),
        (Kind::Recipe, 3, SECTOR - HEADER),
        (Kind::Recipe, 4, SECTOR - HEADER + 1),
        (Kind::Recipe, 5, 5000),
        (Kind::Photo, 6, CAPACITY),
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
        assert_eq!(c.etag(kind, key), Some(10 + i as u32));
        assert_eq!(reopened.etag(kind, key), Some(10 + i as u32));
        assert_eq!(get(&mut c, &mut f, kind, key), Some(want.clone()));
        assert_eq!(get(&mut reopened, &mut f, kind, key), Some(want));
    }
    assert_eq!(c.etag(Kind::Recipe, 99), None);
    assert_eq!(c.etag(Kind::Photo, 3), None);
}

#[test]
fn rewriting_a_key_replaces_it_in_the_same_slot() {
    let mut f = Fake::new();
    let mut c = Cache::open(&mut f).unwrap();
    put(&mut c, &mut f, Kind::Recipe, 1, 1, &body(100, 1)).unwrap();
    put(&mut c, &mut f, Kind::Recipe, 2, 1, &body(100, 2)).unwrap();
    put(&mut c, &mut f, Kind::Recipe, 1, 2, &body(300, 3)).unwrap();
    for c in [&mut c, &mut Cache::open(&mut f).unwrap()] {
        assert_eq!(c.etag(Kind::Recipe, 1), Some(2));
        assert_eq!(get(c, &mut f, Kind::Recipe, 1), Some(body(300, 3)));
        assert_eq!(get(c, &mut f, Kind::Recipe, 2), Some(body(100, 2)));
    }
    // One copy on flash: with the newer one gone, the older does not come back.
    f.bytes[SLOT..][..SECTOR].fill(0xFF);
    assert_eq!(Cache::open(&mut f).unwrap().etag(Kind::Recipe, 1), None);
}

#[test]
fn a_write_begun_over_an_open_one_replaces_it() {
    let mut f = Fake::new();
    let mut c = Cache::open(&mut f).unwrap();
    put(&mut c, &mut f, Kind::Recipe, 1, 10, &body(9000, 0)).unwrap();
    // Two sectors into rewriting recipe 1 a newer frame of it arrives; one sector into writing
    // recipe 2, a frame of recipe 3.
    for (open, steps, newer) in [(1, 2, 1), (2, 1, 3)] {
        let abandoned = body(9000, 99);
        assert!(c.begin(Kind::Recipe, open, 50, abandoned.len()));
        for _ in 0..steps {
            c.step(&mut f, &abandoned).unwrap();
        }
        let whole = body(5000, newer as u8);
        put(&mut c, &mut f, Kind::Recipe, newer, 60, &whole).unwrap();
    }
    for cache in [&mut c, &mut Cache::open(&mut f).unwrap()] {
        for (key, held) in [(1, true), (2, false), (3, true)] {
            let etag = cache.etag(Kind::Recipe, key);
            assert_eq!(etag, held.then_some(60), "recipe {key}");
            let want = held.then(|| body(5000, key as u8));
            assert_eq!(get(cache, &mut f, Kind::Recipe, key), want, "recipe {key}");
        }
    }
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
        assert_eq!(c.etag(Kind::Recipe, gone), None);
        assert!((gone + 1..32).all(|key| c.etag(Kind::Recipe, key).is_some()));
    }
    assert!(c.etag(Kind::Recipe, 100).is_some());
}

#[test]
fn a_power_cut_at_every_step_and_torn_write_leaves_each_slot_empty_or_whole() {
    let old = [body(5000, 1), body(5000, 2)];
    let new = body(9000, 3);
    // 9000 bytes and a header are 3 sectors: an erase and a write each, then the header.
    const OPS: usize = 7;
    for tear in [0, 7, 31] {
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
            // The cache that saw the failure is the one the device goes on using.
            assert!(!c.writing());
            assert_eq!(c.etag(Kind::Recipe, 77), (!cut).then_some(2));
            let mut c = Cache::open(&mut f).unwrap();
            let at = format!("budget {budget} tear {tear}");
            // Asked before the read, which would drop a header that came before its body.
            assert_eq!(c.etag(Kind::Recipe, 77), (!cut).then_some(2), "{at}");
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
fn a_corrupt_header_reads_as_empty_and_a_corrupt_body_is_dropped_when_read() {
    let mut f = Fake::new();
    let mut c = Cache::open(&mut f).unwrap();
    for key in 1..=3 {
        put(&mut c, &mut f, Kind::Recipe, key, 1, &body(200, key as u8)).unwrap();
    }
    f.bytes[SLOT + 5] ^= 1; // key 1: a header byte
    f.bytes[2 * SLOT + HEADER + 10] ^= 1; // key 2: a body byte
    let mut c = Cache::open(&mut f).unwrap();
    assert_eq!(c.etag(Kind::Recipe, 1), None);
    assert_eq!(get(&mut c, &mut f, Kind::Recipe, 3), Some(body(200, 3)));
    assert!(c.etag(Kind::Recipe, 2).is_some());
    assert_eq!(get(&mut c, &mut f, Kind::Recipe, 2), None);
    assert_eq!(c.etag(Kind::Recipe, 2), None);
    assert_eq!(Cache::open(&mut f).unwrap().etag(Kind::Recipe, 2), None);
}
