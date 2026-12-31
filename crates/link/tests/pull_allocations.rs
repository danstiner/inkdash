//! Pulling an image allocates nothing per chunk once the target is made.
//!
//! The count is per thread, so a neighbouring test or the harness is not counted.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::hint::black_box;
use std::time::{Duration, Instant};

use link::{Begin, Facts, Fault, Heard, Lost, Pace, Peer, Pulled, Target, pull};
use protocol::{Chunk, Id, Kind, Offer, ToDevice, Verdict, encode};

thread_local! {
    // Per thread, so that a neighbouring test, or the harness, is not counted. A `const`
    // `Cell` needs no registration and no destructor, so reading it allocates nothing.
    static CALLS: Cell<usize> = const { Cell::new(0) };
}

fn calls() -> usize {
    CALLS.try_with(Cell::get).unwrap_or(0)
}

fn count() {
    let _ = CALLS.try_with(|c| c.set(c.get() + 1));
}

struct Counting;

// SAFETY: every method forwards to `System` with the same arguments, so `System`'s
// guarantees hold unchanged; the only addition is a relaxed counter bump.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count();
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        count();
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

const CHUNK: usize = protocol::CHUNK as usize;
const CHUNKS: usize = 8;

/// Plays back one prepared frame per `Want`, without looking at what was asked.
struct Playback {
    frames: Vec<Vec<u8>>,
    next: usize,
    start: Instant,
}

impl Peer for Playback {
    fn now(&self) -> Instant {
        self.start
    }

    fn send(&mut self, _: &[u8]) -> Result<(), Lost> {
        Ok(())
    }

    fn recv(&mut self, _: Duration) -> Result<Heard<'_>, Lost> {
        let frame = &self.frames[self.next];
        self.next += 1;
        Ok(Heard::Frame(frame))
    }
}

/// Writes into a buffer made up front.
struct Fixed {
    data: Vec<u8>,
    at: usize,
}

impl Target for Fixed {
    fn begin(&mut self, _: &Offer) -> Result<(), Begin> {
        self.at = 0;
        Ok(())
    }

    fn write(&mut self, offset: u32, data: &[u8]) -> Result<(), Fault> {
        assert_eq!(offset as usize, self.at);
        self.data[self.at..self.at + data.len()].copy_from_slice(data);
        self.at += data.len();
        Ok(())
    }

    fn finish(&mut self) -> Result<(), Fault> {
        Ok(())
    }

    fn abort(&mut self) {}
}

#[test]
fn pulling_allocates_nothing_per_chunk() {
    // The counter is live: a plain allocation moves it.
    let probe = calls();
    drop(black_box(Box::new(1_u8)));
    assert!(calls() > probe);

    let image: Vec<u8> = (0..CHUNK * CHUNKS).map(|i| i as u8).collect();
    let frames = (0..CHUNKS)
        .map(|i| {
            encode(&ToDevice::Chunk(Chunk {
                kind: Kind::App,
                index: i as u32,
                data: &image[i * CHUNK..(i + 1) * CHUNK],
            }))
        })
        .collect();
    let mut peer = Playback {
        frames,
        next: 0,
        start: Instant::now(),
    };
    let mut target = Fixed {
        data: vec![0; image.len()],
        at: 0,
    };
    let offer = Offer {
        kind: Kind::App,
        id: Id::new([9; 16]),
        size: image.len() as u32,
    };
    let pace = Pace::default();

    let before = calls();
    let pulled = pull(
        black_box(&mut peer),
        black_box(&mut target),
        black_box(&offer),
        Facts {
            pending: false,
            plugged_in: true,
            page_open: false,
        },
        &pace,
        &mut |_| {},
    );
    let allocations = calls() - before;

    assert_eq!(pulled, Pulled::Ended(Verdict::Written));
    assert_eq!(target.data, image);
    assert_eq!(allocations, 0, "pulling must not touch the heap");
}
