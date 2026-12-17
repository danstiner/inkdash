//! Sending the parts of a capture allocates nothing once the feed is made: the session's own
//! copy of each frame for the socket is all a part costs.
//!
//! The count is per thread, so a neighbouring test or the harness is not counted.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::hint::black_box;

use link::{CaptureFeed, Captures};
use protocol::{Capture, Captured, FromDevice, PIECE_MAX, Part, Read, decode};

thread_local! {
    // A `const` `Cell` needs no registration and no destructor, so reading it allocates
    // nothing.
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
// guarantees hold unchanged; the only addition is a counter bump.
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

const PIECES: u32 = 500;

/// Gives a begin, `PIECES` full pieces, then an end.
struct Pieces {
    piece: Vec<u8>,
    given: u32,
}

impl Captures for Pieces {
    fn request(&mut self, _: u32) {
        self.given = 0;
    }

    fn next(&mut self) -> Option<Part<'_>> {
        self.given += 1;
        match self.given {
            1 => Some(Part::Begin {
                width: 2000,
                height: 2000,
                bytes: PIECES * PIECE_MAX as u32,
            }),
            n if n <= PIECES + 1 => Some(Part::Piece(&self.piece)),
            n if n == PIECES + 2 => Some(Part::End {
                pieces: PIECES,
                bytes: PIECES * PIECE_MAX as u32,
                hash: 1,
            }),
            _ => None,
        }
    }

    fn abandon(&mut self) {}
}

#[test]
fn sending_parts_allocates_nothing() {
    // The counter is live: a plain allocation moves it.
    let probe = calls();
    drop(black_box(Box::new(1_u8)));
    assert!(calls() > probe);

    let mut feed = CaptureFeed::new(Pieces {
        piece: vec![7; PIECE_MAX],
        given: 0,
    });
    let before = calls();
    feed.requested(Capture { id: 5 });
    let mut pieces = 0;
    let mut ended = false;
    while let Some(frame) = black_box(&mut feed).part() {
        let Ok(Read::Message(FromDevice::Captured(Captured { id, part }))) =
            decode::<FromDevice>(frame)
        else {
            panic!("not a capture part");
        };
        assert_eq!(id, 5);
        match part {
            Part::Piece(_) => pieces += 1,
            Part::End { .. } => ended = true,
            _ => {}
        }
    }
    let allocations = calls() - before;

    assert_eq!(pieces, PIECES);
    assert!(ended);
    assert_eq!(allocations, 0, "{pieces} pieces allocated");
}
