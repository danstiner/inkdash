//! A `Logs` source over a real `logstore::Store`, as the firmware makes one, shared with the
//! test that writes the lines.

use std::sync::{Arc, Mutex};

use link::{Logs, Taken};
use logstore::{MIN_BYTES, Store};

/// The store, with its bytes leaked: a test is short.
pub type Shared = Arc<Mutex<Store<'static>>>;

pub struct Kept(pub Shared);

/// The text of line `n`: about 60 bytes, so a batch holds some 50 lines.
pub fn text(n: u32) -> String {
    format!("line {n} {}", "x".repeat(50))
}

/// A new store of room for about `room` bytes, holding `lines` lines, the text of 0 up to
/// `lines`.
pub fn store(room: usize, lines: u32) -> Shared {
    let buf = Box::leak(vec![0; room.max(MIN_BYTES)].into_boxed_slice());
    let (mut store, _) = Store::open(buf, 77);
    for n in 0..lines {
        store.push(3, &text(n));
    }
    Arc::new(Mutex::new(store))
}

impl Logs for Kept {
    fn batch(&mut self, store: Option<u32>, from: u32, out: &mut [u8]) -> Option<Taken> {
        let mut kept = self.0.lock().unwrap();
        let batch = kept.batch(store, from, out.len());
        if batch.is_empty() {
            return None;
        }
        let len = batch.encode_into(out)?;
        Some(Taken {
            store: batch.store(),
            boot: batch.boot(),
            first: batch.first(),
            lost: batch.lost(),
            next: batch.next(),
            len,
        })
    }

    fn acknowledge(&mut self, store: u32, next: u32) {
        self.0.lock().unwrap().acknowledge(store, next);
    }
}
