//! The cache against a fake region that can lose power after any step.

use cache::{Cache, Flash, REGION, SECTOR, SLOT, SLOTS};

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
            bytes: vec![0xFF; REGION],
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
fn put(c: &mut Cache, f: &mut Fake, key: u64, etag: u32, b: &[u8]) -> Result<(), PowerLost> {
    assert!(c.begin(key, etag, b.len()));
    while c.writing() {
        c.step(f, b).map_err(|_| PowerLost)?;
    }
    Ok(())
}

fn get(c: &mut Cache, f: &mut Fake, key: u64) -> Option<Vec<u8>> {
    let mut out = vec![0; SLOT];
    let n = c.read(f, key, &mut out).unwrap()?;
    out.truncate(n);
    Some(out)
}

#[test]
fn a_message_reads_back_at_every_size_and_reopens_the_same() {
    let mut f = Fake::new();
    let mut c = Cache::open(&mut f).unwrap();
    let cases = [
        (1, 0),
        (2, SECTOR),
        (3, SECTOR + 1),
        (4, 5000),
        (u64::MAX, SLOT),
    ];
    for (i, &(key, len)) in cases.iter().enumerate() {
        put(&mut c, &mut f, key, 10 + i as u32, &body(len, key as u8)).unwrap();
    }
    assert!(!c.begin(9, 1, SLOT + 1));
    for c in [&mut c, &mut Cache::open(&mut f).unwrap()] {
        for (i, &(key, len)) in cases.iter().enumerate() {
            assert_eq!(c.etag(key), Some(10 + i as u32));
            assert_eq!(get(c, &mut f, key), Some(body(len, key as u8)));
        }
        assert_eq!(c.etag(9), None);
    }
}

#[test]
fn a_write_begun_over_an_open_one_replaces_it() {
    let mut f = Fake::new();
    let mut c = Cache::open(&mut f).unwrap();
    put(&mut c, &mut f, 1, 10, &body(9000, 0)).unwrap();
    // Two sectors into rewriting key 1 a newer frame of it arrives; one sector into writing
    // key 2, a frame of key 3.
    for (open, steps, newer) in [(1, 2, 1), (2, 1, 3)] {
        let abandoned = body(9000, 99);
        assert!(c.begin(open, 50, abandoned.len()));
        for _ in 0..steps {
            c.step(&mut f, &abandoned).unwrap();
        }
        let whole = body(5000, newer as u8);
        put(&mut c, &mut f, newer, 60, &whole).unwrap();
    }
    for cache in [&mut c, &mut Cache::open(&mut f).unwrap()] {
        for (key, held) in [(1, true), (2, false), (3, true)] {
            assert_eq!(cache.etag(key), held.then_some(60), "key {key}");
            let want = held.then(|| body(5000, key as u8));
            assert_eq!(get(cache, &mut f, key), want, "key {key}");
        }
    }
}

#[test]
fn the_least_recently_used_gives_way_after_a_restart_too() {
    let mut f = Fake::new();
    let mut c = Cache::open(&mut f).unwrap();
    let keys = 0..SLOTS as u64;
    for key in keys.clone() {
        put(&mut c, &mut f, key, 1, &body(50, key as u8)).unwrap();
    }
    let gone = |c: &Cache| -> Vec<u64> { keys.clone().filter(|&k| c.etag(k).is_none()).collect() };
    // Read since it was written, key 0 outlasts the keys written after it. The next write
    // puts that on flash.
    assert!(get(&mut c, &mut f, 0).is_some());
    put(&mut c, &mut f, 100, 1, &body(60, 9)).unwrap();
    assert_eq!(gone(&c), [1]);
    let mut c = Cache::open(&mut f).unwrap();
    put(&mut c, &mut f, 101, 1, &body(60, 9)).unwrap();
    assert_eq!(gone(&c), [1, 2]);
    assert!(c.etag(100).is_some());
}

#[test]
fn a_power_cut_at_every_step_and_torn_write_loses_only_what_was_being_written() {
    let old = [body(5000, 1), body(5000, 2)];
    let new = body(9000, 3);
    // 9000 bytes are 3 sectors, an erase and a write each; then the index, the same.
    const OPS: usize = 8;
    // A torn write keeps this many bytes: each less than the index's 780.
    for tear in [0, 7, 500] {
        for budget in 0..=OPS {
            let mut f = Fake::new();
            let mut c = Cache::open(&mut f).unwrap();
            for key in 0..SLOTS as u64 {
                put(&mut c, &mut f, key, 1, &old[(key % 2) as usize]).unwrap();
            }
            f.steps = 0;
            f.budget = budget;
            f.tear = tear;
            let cut = put(&mut c, &mut f, 77, 2, &new).is_err();
            assert_eq!(cut, budget < OPS);
            f.budget = usize::MAX;
            assert!(!c.writing());
            // The cache that saw the failure is the one the device goes on using.
            let reopened = Cache::open(&mut f).unwrap();
            for (restarted, mut c) in [c, reopened].into_iter().enumerate() {
                let at = format!("budget {budget} tear {tear} restarted {restarted}");
                let got = get(&mut c, &mut f, 77);
                assert_eq!(got, (!cut).then(|| new.clone()), "{at}");
                let lost: Vec<u64> = (0..SLOTS as u64)
                    .filter(|&key| {
                        get(&mut c, &mut f, key).as_ref() != Some(&old[(key % 2) as usize])
                    })
                    .collect();
                // Key 0, the least recently used, gave way. On flash it is whole until its
                // first erase.
                let whole = restarted == 1 && budget == 0;
                assert_eq!(lost, if whole { vec![] } else { vec![0] }, "{at}");
            }
        }
    }
}

#[test]
fn a_corrupt_index_gives_way_to_the_one_before_and_a_corrupt_body_is_dropped_when_read() {
    let mut f = Fake::new();
    let mut c = Cache::open(&mut f).unwrap();
    for key in 1..=3 {
        put(&mut c, &mut f, key, 1, &body(200, key as u8)).unwrap();
    }
    let held = |f: &mut Fake| -> Vec<u64> {
        let c = Cache::open(f).unwrap();
        (1..=3).filter(|&key| c.etag(key).is_some()).collect()
    };
    // After three writes the index is in the second sector, and the one before it, without
    // key 3, in the first.
    f.bytes[10] ^= 1;
    assert_eq!(held(&mut f), [1, 2, 3]);
    f.bytes[10] ^= 1;
    f.bytes[SECTOR + 10] ^= 1;
    assert_eq!(held(&mut f), [1, 2]);
    f.bytes[10] ^= 1;
    assert_eq!(held(&mut f), []);
    f.bytes[10] ^= 1;
    f.bytes[SECTOR + 10] ^= 1;

    // Key 2 is in the second slot.
    f.bytes[2 * SECTOR + SLOT + 10] ^= 1;
    let mut c = Cache::open(&mut f).unwrap();
    assert_eq!(get(&mut c, &mut f, 2), None);
    assert_eq!(c.etag(2), None);
    assert_eq!(get(&mut c, &mut f, 3), Some(body(200, 3)));
}
