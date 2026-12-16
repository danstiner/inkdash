use std::cell::Cell;
use std::string::String;
use std::thread_local;
use std::vec;
use std::vec::Vec;

use crate::ring::{REC_HEAD, crc};
use crate::slot::{RING_START, SLOT_LEN};
use crate::{MAX_BYTES, MAX_TEXT, MIN_BYTES, Opened, Store};

/// A slice with room for about eleven 100-byte records.
const SIZE: usize = RING_START + 1200;

/// The store id the tests open with.
const ID: u32 = 0x5EED;

/// What a record looks like to a reader: its number, level and text.
type Got = (u32, u8, String);

fn text(n: u32) -> String {
    std::format!("line {n:04} {}", "x".repeat(80 - 10))
}

/// Every record from `from` on, read in batches the way a reader would.
fn read(store: &mut Store<'_>, mut from: u32) -> Vec<(u32, u32, Got)> {
    let mut all = Vec::new();
    loop {
        let batch = store.batch(Some(store.id()), from, 4000);
        if batch.is_empty() {
            return all;
        }
        for line in batch.lines() {
            let (a, b) = line.text();
            let text = String::from_utf8([a, b].concat()).unwrap();
            all.push((batch.boot(), batch.lost(), (line.seq(), line.level(), text)));
        }
        from = batch.next();
    }
}

fn numbers(store: &mut Store<'_>) -> Vec<u32> {
    read(store, 0).iter().map(|(_, _, (n, _, _))| *n).collect()
}

fn reopen(bytes: &mut [u8]) -> (Store<'_>, Opened) {
    Store::open(bytes, ID)
}

#[test]
fn garbage_zeroes_and_ones_start_a_new_store() {
    let mut garbage = vec![0; SIZE];
    let mut x = 0x2545_F491_4F6C_DD1Du64;
    for b in &mut garbage {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        *b = x as u8;
    }
    for mut bytes in [garbage, vec![0; SIZE], vec![0xFF; SIZE]] {
        let (mut store, opened) = Store::open(&mut bytes, ID);
        assert_eq!(opened, Opened::Fresh);
        assert_eq!(store.boot(), 1);
        assert!(store.is_empty());
        assert_eq!(store.next(), 0);
        assert_eq!(store.lost(), 0);
        assert!(read(&mut store, 0).is_empty());
        store.push(1, "first");
        assert_eq!(numbers(&mut store), [0]);
    }
}

#[test]
fn another_layout_version_or_size_starts_a_new_store() {
    let mut bytes = vec![0; SIZE];
    {
        let (mut store, _) = Store::open(&mut bytes, ID);
        store.push(1, "kept");
    }
    // The same slots with another version, and a check that is right for it.
    let mut other = bytes.clone();
    for slot in 0..2 {
        let s = &mut other[slot * SLOT_LEN..(slot + 1) * SLOT_LEN];
        s[4] ^= 0x7F;
        let check = crc(0xFFFF, &s[..SLOT_LEN - 2]);
        s[SLOT_LEN - 2..].copy_from_slice(&check.to_le_bytes());
    }
    assert_eq!(Store::open(&mut other, ID).1, Opened::Fresh);

    let mut longer = bytes.clone();
    longer.resize(SIZE + 100, 0);
    assert_eq!(Store::open(&mut longer, ID).1, Opened::Fresh);
    assert!(matches!(
        Store::open(&mut bytes, ID).1,
        Opened::Kept {
            records: 1,
            damaged: 0
        }
    ));
}

#[test]
#[should_panic(expected = "needs")]
fn a_slice_that_is_too_small_is_refused() {
    let mut bytes = vec![0; MIN_BYTES - 1];
    let _ = Store::open(&mut bytes, ID);
}

#[test]
fn records_come_back_in_order_with_their_levels() {
    let mut bytes = vec![0; SIZE];
    let (mut store, _) = Store::open(&mut bytes, ID);
    for n in 0..5 {
        assert_eq!(store.push(n as u8, &text(n)), n);
    }
    let got = read(&mut store, 0);
    assert_eq!(got.len(), 5);
    for (n, (boot, lost, (seq, level, t))) in got.into_iter().enumerate() {
        assert_eq!((boot, lost, seq, level), (1, 0, n as u32, n as u8));
        assert_eq!(t, text(n as u32));
    }
}

#[test]
fn the_boot_rises_across_a_reopen_and_records_are_kept() {
    let mut bytes = vec![0; SIZE];
    for boot in 1..=4 {
        let (mut store, opened) = reopen(&mut bytes);
        assert_eq!(store.boot(), boot);
        if boot == 1 {
            assert_eq!(opened, Opened::Fresh);
        } else {
            assert_eq!(
                opened,
                Opened::Kept {
                    records: boot - 1,
                    damaged: 0
                }
            );
        }
        assert_eq!(numbers(&mut store), (0..boot - 1).collect::<Vec<_>>());
        store.push(1, &text(boot));
    }
}

#[test]
fn a_batch_never_mixes_boots() {
    let mut bytes = vec![0; SIZE];
    {
        let (mut store, _) = Store::open(&mut bytes, ID);
        store.push(1, "a");
        store.push(1, "b");
    }
    let (mut store, _) = Store::open(&mut bytes, ID);
    store.push(1, "c");
    let first = store.batch(Some(store.id()), 0, 4000);
    assert_eq!(
        (first.boot(), first.len(), first.first(), first.next()),
        (1, 2, 0, 2)
    );
    let next = first.next();
    let second = store.batch(Some(store.id()), next, 4000);
    assert_eq!(
        (second.boot(), second.len(), second.first(), second.next()),
        (2, 1, 2, 3)
    );
}

#[test]
fn a_batch_fits_its_budget_and_encodes_to_it() {
    let mut bytes = vec![0; SIZE];
    let (mut store, _) = Store::open(&mut bytes, ID);
    let body = "0123456789".repeat(12);
    for n in 0..6 {
        store.push(n, &body);
    }
    // Each record encodes to 2 + 120 bytes.
    assert_eq!(store.batch(Some(store.id()), 0, 2 + MAX_TEXT).len(), 1);
    assert_eq!(store.batch(Some(store.id()), 0, 243).len(), 1);
    assert_eq!(store.batch(Some(store.id()), 0, 244).len(), 2);
    let batch = store.batch(Some(store.id()), 2, 366);
    assert_eq!(
        (batch.first(), batch.len(), batch.next(), batch.lost()),
        (2, 3, 5, 0)
    );
    assert_eq!(batch.encoded_len(), 366);
    let mut small = [0; 365];
    assert_eq!(batch.encode_into(&mut small), None);
    let mut out = [0; 400];
    assert_eq!(batch.encode_into(&mut out), Some(366));
    let mut expected = Vec::new();
    for level in 2..5 {
        expected.extend_from_slice(&[level, 120]);
        expected.extend_from_slice(body.as_bytes());
    }
    assert_eq!(&out[..366], expected);
    // An empty batch asks for what it was asked from.
    let empty = store.batch(Some(store.id()), 6, 300);
    assert!(empty.is_empty());
    assert_eq!((empty.first(), empty.next(), empty.lost()), (6, 6, 0));
    assert!(!empty.restarted());
}

#[test]
fn the_longest_record_fits_the_smallest_budget() {
    let mut bytes = vec![0; SIZE];
    let (mut store, _) = Store::open(&mut bytes, ID);
    store.push(1, &"x".repeat(MAX_TEXT));
    let batch = store.batch(Some(store.id()), 0, 2 + MAX_TEXT);
    assert_eq!((batch.len(), batch.encoded_len()), (1, 2 + MAX_TEXT));
}

#[test]
#[should_panic(expected = "budget")]
fn a_budget_below_the_longest_record_is_refused() {
    let mut bytes = vec![0; SIZE];
    let (mut store, _) = Store::open(&mut bytes, ID);
    store.batch(Some(store.id()), 0, 1 + MAX_TEXT);
}

#[test]
#[should_panic(expected = "at most")]
fn a_slice_over_the_limit_is_refused() {
    // The length check alone, so the test needs no 2 GiB buffer.
    crate::check_len(MAX_BYTES + 1);
}

#[test]
fn the_acknowledged_mark_survives_a_reopen() {
    let mut bytes = vec![0; SIZE];
    let (mut store, _) = Store::open(&mut bytes, ID);
    for n in 0..8 {
        store.push(1, &text(n));
    }
    store.acknowledge(store.id(), 3);
    assert_eq!(store.acknowledged(), 3);
    store.acknowledge(store.id(), 2);
    assert_eq!(store.acknowledged(), 3);
    let (mut store, _) = reopen(&mut bytes);
    assert_eq!(store.acknowledged(), 3);
    let batch = store.batch(Some(store.id()), 0, 4000);
    assert_eq!(
        (batch.first(), batch.lost(), batch.restarted()),
        (3, 0, false)
    );
    // A record dropped for room above the mark is still lost.
    for n in 8..30 {
        store.push(1, &text(n));
    }
    let first = store.batch(Some(store.id()), 0, 4000).first();
    let batch = store.batch(Some(store.id()), 0, 4000);
    assert!(first > 3);
    assert_eq!(batch.lost(), first - 3);
    // The mark reaches the next number, and no further.
    store.acknowledge(store.id(), 30);
    assert_eq!(store.acknowledged(), store.next());
    let empty = store.batch(Some(store.id()), 0, 4000);
    assert_eq!((empty.first(), empty.next(), empty.lost()), (30, 30, 0));
}

#[test]
fn the_store_id_is_kept_across_reopens_and_replaced_by_a_new_store() {
    let mut bytes = vec![0; SIZE];
    let (store, _) = Store::open(&mut bytes, 11);
    assert_eq!(store.id(), 11);
    let (mut store, opened) = Store::open(&mut bytes, 22);
    assert!(matches!(opened, Opened::Kept { .. }));
    assert_eq!(store.id(), 11);
    store.push(1, "a");
    assert_eq!(store.batch(Some(store.id()), 0, 4000).store(), 11);
    bytes.fill(0xFF);
    let (mut store, opened) = Store::open(&mut bytes, 33);
    assert_eq!((opened, store.id()), (Opened::Fresh, 33));
    assert_eq!(store.batch(Some(store.id()), 0, 4000).store(), 33);
}

#[test]
fn a_reader_with_the_id_of_an_older_store_starts_from_the_oldest_record() {
    let mut bytes = vec![0; SIZE];
    {
        let (mut store, _) = Store::open(&mut bytes, ID);
        for n in 0..8 {
            store.push(1, &text(n));
        }
    }
    bytes.fill(0);
    let (mut store, opened) = Store::open(&mut bytes, ID + 1);
    assert_eq!(opened, Opened::Fresh);
    for n in 0..8 {
        store.push(1, &text(n));
    }
    // The new store's numbers have already reached the reader's mark, and the id still says
    // it is another store.
    let batch = store.batch(Some(ID), 5, 4000);
    assert!(batch.restarted());
    assert_eq!(
        (
            batch.store(),
            batch.first(),
            batch.len(),
            batch.lost(),
            batch.next()
        ),
        (ID + 1, 0, 8, 0, 8)
    );
    // The id the batch carries is the one to ask with from then on.
    assert!(!store.batch(Some(ID + 1), 5, 4000).restarted());
    assert_eq!(store.batch(Some(ID + 1), 5, 4000).first(), 5);
    // With nothing held, the batch is empty and still says so.
    store.acknowledge(ID + 1, 8);
    let empty = store.batch(Some(ID), 20, 4000);
    assert!(empty.is_empty() && empty.restarted());
    assert_eq!((empty.first(), empty.next()), (8, 8));
}

#[test]
fn a_reader_with_no_id_starts_from_the_oldest_record() {
    let mut bytes = vec![0; SIZE];
    let (mut store, _) = Store::open(&mut bytes, ID);
    for n in 0..5 {
        store.push(1, &text(n));
    }
    store.acknowledge(ID, 2);
    let batch = store.batch(None, 4, 4000);
    assert!(!batch.restarted());
    assert_eq!(
        (batch.store(), batch.first(), batch.len(), batch.lost()),
        (ID, 2, 3, 0)
    );
}

#[test]
fn an_acknowledgement_with_the_id_of_an_older_store_is_ignored() {
    let mut bytes = vec![0; SIZE];
    let (mut store, _) = Store::open(&mut bytes, ID);
    for n in 0..5 {
        store.push(1, &text(n));
    }
    store.acknowledge_with(ID + 1, 3, &mut |r| panic!("wrote {r:?}"));
    store.acknowledge(ID - 1, 5);
    assert_eq!((store.acknowledged(), store.len()), (0, 5));
    store.acknowledge(ID, 3);
    assert_eq!((store.acknowledged(), store.len()), (3, 2));
}

#[test]
fn a_full_store_drops_the_oldest_and_counts_them() {
    let mut bytes = vec![0; SIZE];
    let (mut store, _) = Store::open(&mut bytes, ID);
    let size = 12 + text(0).len() as u32;
    let fits = store.capacity() / size;
    for n in 0..fits {
        store.push(1, &text(n));
    }
    assert_eq!((store.len(), store.lost()), (fits, 0));
    store.push(1, &text(fits));
    assert_eq!((store.len(), store.lost()), (fits, 1));
    for n in fits + 1..fits + 20 {
        store.push(1, &text(n));
    }
    assert_eq!(store.lost(), 20);
    assert_eq!(store.next(), fits + 20);
    let got = read(&mut store, 0);
    assert_eq!(got.len() as u32, fits);
    // A reader starting from 0 is told how many numbers were dropped before the first.
    assert_eq!(got[0].1, 20);
    assert_eq!(got[0].2.0, 20);
    for (i, (_, _, (seq, _, t))) in got.iter().enumerate() {
        assert_eq!(*seq, 20 + i as u32);
        assert_eq!(*t, text(*seq));
    }
    // The store survives a reopen in this state.
    let (mut store, opened) = reopen(&mut bytes);
    assert_eq!(
        opened,
        Opened::Kept {
            records: fits,
            damaged: 0
        }
    );
    assert_eq!(store.lost(), 20);
    assert_eq!(read(&mut store, 0).len() as u32, fits);
}

#[test]
fn records_wrap_the_end_of_the_ring_whole() {
    let mut bytes = vec![0; SIZE];
    let (mut store, _) = Store::open(&mut bytes, ID);
    // Texts of varying lengths so that records straddle the end at every offset.
    for n in 0..400u32 {
        let t = "abcdefghij".repeat(1 + (n as usize * 7) % 20);
        store.push(n as u8, &t);
        let got = read(&mut store, 0);
        let last = got.last().unwrap();
        assert_eq!((last.2.0, last.2.2.as_str()), (n, t.as_str()));
        for (_, _, (seq, level, text)) in &got {
            assert_eq!(*level, *seq as u8);
            let want = "abcdefghij".repeat(1 + (*seq as usize * 7) % 20);
            assert_eq!(*text, want);
        }
    }
    assert!(store.lost() > 0);
}

#[test]
fn acknowledging_frees_everything_below_without_losing_it() {
    let mut bytes = vec![0; SIZE];
    let (mut store, _) = Store::open(&mut bytes, ID);
    for n in 0..8 {
        store.push(1, &text(n));
    }
    let used = store.used();
    store.acknowledge(store.id(), 3);
    assert_eq!((store.len(), store.lost()), (5, 0));
    assert!(store.used() < used);
    assert_eq!(numbers(&mut store), [3, 4, 5, 6, 7]);
    store.acknowledge(store.id(), 2);
    assert_eq!(store.len(), 5);
    // The next number frees all, and numbers go on.
    store.acknowledge(store.id(), 8);
    assert!(store.is_empty());
    assert_eq!(store.push(1, "again"), 8);
    // The acknowledgement survives a reopen.
    let (mut store, _) = reopen(&mut bytes);
    assert_eq!(numbers(&mut store), [8]);
}

#[test]
fn a_batch_asked_from_a_number_skips_the_records_below_it() {
    let mut bytes = vec![0; SIZE];
    let (mut store, _) = Store::open(&mut bytes, ID);
    for n in 0..8 {
        store.push(1, &text(n));
    }
    let batch = store.batch(Some(store.id()), 5, 4000);
    assert_eq!(
        (batch.first(), batch.len(), batch.next(), batch.lost()),
        (5, 3, 8, 0)
    );
    assert_eq!(store.len(), 8);
}

#[test]
fn a_text_over_the_limit_is_cut_and_marked() {
    let mut bytes = vec![0; SIZE];
    let (mut store, _) = Store::open(&mut bytes, ID);
    let whole = "a".repeat(MAX_TEXT);
    let over = "b".repeat(MAX_TEXT + 1);
    // Three bytes each, so the cut falls inside a character at every offset.
    let wide = "€".repeat(200);
    let huge = "c".repeat(100_000);
    for t in [&whole, &over, &wide, &huge] {
        store.push(1, t);
    }
    let got = read(&mut store, 0);
    assert_eq!(got[0].2.2, whole);
    assert_eq!(
        got[1].2.2,
        std::format!("{} [+{} cut]", "b".repeat(229), 12)
    );
    assert_eq!(
        got[2].2.2,
        std::format!("{} [+{} cut]", "€".repeat(76), 600 - 228)
    );
    assert_eq!(
        got[3].2.2,
        std::format!("{} [+{} cut]", "c".repeat(226), 100_000 - 226)
    );
    for (_, _, (_, _, t)) in &got {
        assert!(t.len() <= MAX_TEXT);
    }
}

#[test]
fn a_marker_counts_the_whole_line_when_only_its_start_is_given() {
    let mut bytes = vec![0; SIZE];
    let (mut store, _) = Store::open(&mut bytes, ID);
    let start = "d".repeat(600);
    // A start that fits alone, of a line that does not.
    store.push_with(1, "short", 1000, &mut |_| {});
    // A start over the limit, of a longer line: the marker counts from the cut, not from
    // the start's end.
    store.push_with(1, &start, 100_000, &mut |_| {});
    // A start in the middle of what the marker's room allows, cut at a character boundary.
    store.push_with(1, &"€".repeat(200), 5_000, &mut |_| {});
    // The whole line is as given.
    store.push_with(1, "whole", 5, &mut |_| {});
    let got = read(&mut store, 0);
    assert_eq!(
        got[0].2.2,
        std::format!("short [+{} cut]", 1000 - "short".len())
    );
    assert_eq!(
        got[1].2.2,
        std::format!("{} [+{} cut]", "d".repeat(226), 100_000 - 226)
    );
    assert_eq!(
        got[2].2.2,
        std::format!("{} [+{} cut]", "€".repeat(76), 5_000 - 228)
    );
    assert_eq!(got[3].2.2, "whole");
    for (_, _, (_, _, t)) in &got {
        assert!(t.len() <= MAX_TEXT);
    }
}

#[test]
#[should_panic(expected = "at least as long")]
fn a_line_is_not_shorter_than_its_start() {
    let mut bytes = vec![0; SIZE];
    let (mut store, _) = Store::open(&mut bytes, ID);
    store.push_with(1, "four", 3, &mut |_| {});
}

/// The ranges a push reports, in order.
fn pushed(store: &mut Store<'_>, text: &str) -> std::vec::Vec<core::ops::Range<usize>> {
    let mut ranges = std::vec::Vec::new();
    store.push_with(1, text, text.len(), &mut |r| ranges.push(r));
    ranges
}

/// Ranges of the slice, in the order reported.
type Ranges = Vec<core::ops::Range<usize>>;

#[test]
fn open_reports_what_it_wrote() {
    let mut bytes = vec![0; SIZE];
    let mut ranges = Ranges::new();
    Store::open_with(&mut bytes, ID, &mut |r| ranges.push(r));
    // A new store clears its header slots, then publishes one.
    assert_eq!(ranges.len(), 2);
    assert_eq!(ranges[0], 0..RING_START);
    assert!(ranges[1].end <= RING_START);
    // A kept store only publishes.
    let mut ranges = Ranges::new();
    Store::open_with(&mut bytes, ID, &mut |r| ranges.push(r));
    assert_eq!(ranges.len(), 1);
    assert_eq!(ranges[0].len(), SLOT_LEN);
}

#[test]
fn a_push_reports_its_record_and_then_the_slot_that_names_it() {
    let mut bytes = vec![0; SIZE];
    let (mut store, _) = Store::open(&mut bytes, ID);
    pushed(&mut store, "one");
    let ranges = pushed(&mut store, "two");
    let rec = REC_HEAD + 3;
    // The record starts where the one before ended and the slot is not joined to it.
    assert_eq!(ranges.len(), 2);
    assert_eq!(ranges[0], RING_START + rec..RING_START + 2 * rec);
    assert!(ranges[1].end <= RING_START && ranges[1].len() == SLOT_LEN);
}

#[test]
fn a_wrapped_push_reports_two_record_ranges_then_the_slot() {
    let mut bytes = vec![0; SIZE];
    let (mut store, _) = Store::open(&mut bytes, ID);
    let long = "x".repeat(MAX_TEXT);
    let mut seen = false;
    for _ in 0..2 * SIZE / (REC_HEAD + MAX_TEXT) {
        let ranges = pushed(&mut store, &long);
        let in_ring: Vec<_> = ranges.iter().filter(|r| r.start >= RING_START).collect();
        if in_ring.len() == 2 {
            seen = true;
            // The first ends at the end of the ring, the second starts at its start.
            assert_eq!(in_ring[0].end, SIZE);
            assert_eq!(in_ring[1].start, RING_START);
            assert!(ranges.last().unwrap().end <= RING_START);
        }
    }
    assert!(seen);
}

#[test]
fn a_push_that_drops_reports_the_slot_that_publishes_the_drop_first() {
    let mut bytes = vec![0; SIZE];
    let (mut store, _) = Store::open(&mut bytes, ID);
    let long = "x".repeat(MAX_TEXT);
    let mut dropped = false;
    for _ in 0..2 * SIZE / (REC_HEAD + MAX_TEXT) {
        let lost = store.lost();
        let ranges = pushed(&mut store, &long);
        let in_ring = ranges.iter().filter(|r| r.start >= RING_START).count();
        if store.lost() > lost {
            dropped = true;
            // Slot, the record (one or two ranges), slot; none joined to another.
            assert_eq!(ranges.len(), in_ring + 2);
            assert!(ranges[0].end <= RING_START && ranges[0].len() == SLOT_LEN);
            assert!(ranges[1].start >= RING_START);
            assert!(ranges[in_ring + 1].end <= RING_START);
            assert_ne!(ranges[0], ranges[in_ring + 1]);
        } else {
            assert_eq!(ranges.len(), in_ring + 1);
        }
        assert!(ranges.iter().all(|r| r.end <= SIZE));
    }
    assert!(dropped);
}

#[test]
fn an_acknowledgement_reports_its_slot_only_when_it_writes() {
    let mut bytes = vec![0; SIZE];
    let (mut store, _) = Store::open(&mut bytes, ID);
    for n in 0..4 {
        store.push(1, &text(n));
    }
    let mut ranges = Ranges::new();
    store.acknowledge_with(store.id(), 2, &mut |r| ranges.push(r));
    assert_eq!(ranges.len(), 1);
    assert_eq!(ranges[0].len(), SLOT_LEN);
    // Nothing new to free: nothing is written, or reported.
    store.acknowledge_with(store.id(), 2, &mut |r| panic!("wrote {r:?}"));
    store.acknowledge_with(store.id(), 1, &mut |r| panic!("wrote {r:?}"));
}

#[test]
fn a_batch_that_drops_a_damaged_record_reports_its_slot() {
    let mut bytes = vec![0; SIZE];
    let (mut store, _) = Store::open(&mut bytes, ID);
    for n in 0..6 {
        store.push(1, &text(n));
    }
    store.batch_with(Some(store.id()), 0, 4000, &mut |r| panic!("wrote {r:?}"));
    store.buf[RING_START + 3 * 92 + 12 + 5] ^= 0x01;
    let mut ranges = Ranges::new();
    let batch = store.batch_with(Some(store.id()), 0, 4000, &mut |r| ranges.push(r));
    assert!(batch.is_empty());
    assert_eq!(ranges.len(), 1);
    assert_eq!(ranges[0].len(), SLOT_LEN);
}

#[test]
fn many_acknowledgements_then_a_push_keep_their_order() {
    let mut bytes = vec![0; SIZE];
    let (mut store, _) = Store::open(&mut bytes, ID);
    let mut all = Ranges::new();
    for n in 0..40 {
        store.push_with(1, "a", 1, &mut |r| all.push(r));
        store.acknowledge_with(store.id(), n, &mut |r| all.push(r));
    }
    // Every range is one write: a slot (one slot length) or a record (13 bytes).
    assert!(
        all.iter()
            .all(|r| r.len() == SLOT_LEN || r.len() == REC_HEAD + 1)
    );
    // Each record is followed by a slot, never preceded by a merge with one.
    let after_record: Vec<_> = all
        .windows(2)
        .filter(|w| w[0].start >= RING_START)
        .collect();
    assert!(after_record.iter().all(|w| w[1].end <= RING_START));
}

#[test]
fn an_acknowledgement_above_the_next_number_is_ignored() {
    let mut bytes = vec![0; SIZE];
    let (mut store, _) = Store::open(&mut bytes, ID);
    for n in 0..5 {
        store.push(1, &text(n));
    }
    store.acknowledge_with(store.id(), 6, &mut |r| panic!("wrote {r:?}"));
    store.acknowledge(store.id(), 1000);
    assert_eq!((store.len(), store.lost(), store.acknowledged()), (5, 0, 0));
    assert_eq!(numbers(&mut store), [0, 1, 2, 3, 4]);
    // The next number itself frees everything.
    store.acknowledge(store.id(), 5);
    assert!(store.is_empty());
}

#[test]
fn a_damaged_oldest_record_loses_only_those_at_or_above_the_mark() {
    for (damage, mark, lost) in [(0, 3, 3), (2, 3, 3), (0, 0, 6), (1, 6, 0)] {
        let mut bytes = vec![0; SIZE];
        let (mut store, _) = Store::open(&mut bytes, ID);
        for n in 0..6 {
            store.push(1, &text(n));
        }
        store.buf[RING_START + damage * 92 + 12 + 5] ^= 0x01;
        store.acknowledge(store.id(), mark);
        assert!(store.is_empty());
        assert_eq!((store.lost(), store.acknowledged()), (lost, mark));
    }
}

#[test]
fn a_damaged_oldest_record_counts_lost_from_the_numbers_held() {
    // Nothing damaged but the oldest: all six were held, those below the mark were kept.
    let mut bytes = vec![0; SIZE];
    let (mut store, _) = Store::open(&mut bytes, ID);
    for n in 0..6 {
        store.push(1, &text(n));
    }
    store.buf[RING_START + 12 + 5] ^= 0x01;
    store.acknowledge(store.id(), 2);
    assert_eq!((store.lost(), store.len()), (4, 0));
}

/// Flips a byte in the text of the record that is `n`th in a ring of 92-byte records.
fn damage(store: &mut Store<'_>, n: usize) {
    store.buf[RING_START + n * 92 + 12 + 5] ^= 0x01;
}

/// Opens a store, pushes records 0 to 5 and damages record `bad`.
fn damaged_six(bytes: &mut [u8], bad: usize) {
    let (mut store, _) = Store::open(bytes, ID);
    for n in 0..6 {
        store.push(1, &text(n));
    }
    damage(&mut store, bad);
}

#[test]
fn damage_found_on_open_drops_every_record_and_counts_the_unacknowledged() {
    for (mark, lost) in [(0, 6), (2, 4), (6, 0)] {
        let mut bytes = vec![0; SIZE];
        {
            let (mut store, _) = Store::open(&mut bytes, ID);
            for n in 0..6 {
                store.push(1, &text(n));
            }
            store.acknowledge(store.id(), mark);
            damage(&mut store, 2);
        }
        let (mut store, opened) = reopen(&mut bytes);
        assert_eq!(
            opened,
            Opened::Kept {
                records: 0,
                damaged: 6 - mark
            }
        );
        assert_eq!((store.len(), store.lost(), store.next()), (0, lost, 6));
        assert!(read(&mut store, 0).is_empty());
    }
}

#[test]
fn numbering_carries_on_after_a_drop() {
    let mut bytes = vec![0; SIZE];
    damaged_six(&mut bytes, 2);
    let (mut store, _) = reopen(&mut bytes);
    assert_eq!(store.push(1, &text(6)), 6);
    assert_eq!(numbers(&mut store), [6]);
    // A reader that has seen nothing is told the six numbers before it were lost.
    let batch = store.batch(Some(store.id()), 0, 4000);
    assert_eq!((batch.first(), batch.lost(), batch.next()), (6, 6, 7));
    // A reopen keeps the record and loses nothing more.
    let (mut store, opened) = reopen(&mut bytes);
    assert_eq!(
        opened,
        Opened::Kept {
            records: 1,
            damaged: 0
        }
    );
    assert_eq!((store.lost(), store.len()), (6, 1));
    assert_eq!(numbers(&mut store), [6]);
}

#[test]
fn a_second_drop_counts_only_the_records_held_since_the_first() {
    let mut bytes = vec![0; SIZE];
    damaged_six(&mut bytes, 2);
    {
        let (mut store, _) = reopen(&mut bytes);
        for n in 6..9 {
            store.push(1, &text(n));
        }
        damage(&mut store, 1);
    }
    let (mut store, opened) = reopen(&mut bytes);
    assert_eq!(
        opened,
        Opened::Kept {
            records: 0,
            damaged: 3
        }
    );
    assert_eq!((store.lost(), store.next()), (9, 9));
    // Nothing already counted as lost is handed back.
    assert!(store.batch(Some(store.id()), 0, 4000).is_empty());
    assert_eq!(store.push(1, "new"), 9);
    let batch = store.batch(Some(store.id()), 0, 4000);
    assert_eq!((batch.first(), batch.lost(), batch.len()), (9, 9, 1));
}

#[test]
fn damage_found_in_a_batch_drops_every_record_held() {
    let mut bytes = vec![0; SIZE];
    let (mut store, _) = Store::open(&mut bytes, ID);
    for n in 0..6 {
        store.push(1, &text(n));
    }
    store.acknowledge(store.id(), 1);
    damage(&mut store, 3);
    // The records before the damaged one are not handed out either.
    let batch = store.batch(Some(store.id()), 0, 4000);
    assert!(batch.is_empty());
    assert_eq!((batch.first(), batch.next()), (1, 1));
    assert_eq!((store.len(), store.lost(), store.next()), (0, 5, 6));
    let (store, opened) = reopen(&mut bytes);
    assert_eq!(
        opened,
        Opened::Kept {
            records: 0,
            damaged: 0
        }
    );
    assert_eq!(store.lost(), 5);
}

#[test]
fn a_batch_that_stops_before_the_damage_is_whole_and_the_next_one_drops_all() {
    let mut bytes = vec![0; SIZE];
    let (mut store, _) = Store::open(&mut bytes, ID);
    for n in 0..6 {
        store.push(1, &text(n));
    }
    let small = store.batch(Some(store.id()), 0, 245);
    assert_eq!((small.len(), small.lost(), small.next()), (2, 0, 2));
    damage(&mut store, 4);
    assert!(store.batch(Some(store.id()), 2, 4000).is_empty());
    assert_eq!((store.lost(), store.len()), (6, 0));
}

#[test]
fn damage_right_after_the_end_of_a_batch_does_not_empty_it() {
    let mut bytes = vec![0; SIZE];
    let (mut store, _) = Store::open(&mut bytes, ID);
    for n in 0..6 {
        store.push(1, &text(n));
    }
    damage(&mut store, 2);
    // The third record fails its check, but the budget ends the batch before it is read.
    let batch = store.batch(Some(ID), 0, 245);
    assert_eq!((batch.len(), batch.next()), (2, 2));
    assert_eq!((store.len(), store.lost()), (6, 0));
    // A batch that reaches it drops every record.
    assert!(store.batch(Some(ID), 2, 4000).is_empty());
    assert_eq!((store.len(), store.lost()), (0, 6));
}

#[test]
fn damage_found_when_making_room_drops_every_record_held() {
    let mut bytes = vec![0; SIZE];
    let (mut store, _) = Store::open(&mut bytes, ID);
    let size = 12 + text(0).len() as u32;
    for n in 0..store.capacity() / size {
        store.push(1, &text(n));
    }
    let len = store.len();
    damage(&mut store, 0);
    store.push(1, "after");
    assert_eq!((store.len(), store.lost()), (1, len));
    assert_eq!(numbers(&mut store), [len]);
}

#[test]
fn a_store_with_the_older_wider_header_is_started_afresh() {
    // Slots of 60 bytes: the magic, version 2 (not read by this build), the ring size, a valid check.
    let old = 60;
    let mut bytes = vec![0; SIZE + 2 * (old - SLOT_LEN)];
    for slot in 0..2 {
        let s = &mut bytes[slot * old..(slot + 1) * old];
        s[0..4].copy_from_slice(b"iLog");
        s[4..6].copy_from_slice(&2u16.to_le_bytes());
        s[6..10].copy_from_slice(&1200u32.to_le_bytes());
        s[10..14].copy_from_slice(&(slot as u32 + 1).to_le_bytes());
        let check = crc(0xFFFF, &s[..old - 2]);
        s[old - 2..].copy_from_slice(&check.to_le_bytes());
    }
    let (store, opened) = Store::open(&mut bytes, ID);
    assert_eq!(opened, Opened::Fresh);
    assert_eq!((store.len(), store.next()), (0, 0));
}

/// Runs `act` on a store opened over `base`, with writes stopped after `n` bytes, and
/// returns the bytes left behind.
fn stopped_at(base: &[u8], n: usize, act: impl FnOnce(&mut Store<'_>)) -> Vec<u8> {
    let mut bytes = base.to_vec();
    let (mut store, _) = Store::open(&mut bytes, ID);
    // The open's own writes are done; the stop counts from here.
    store.writes_left = Some(n);
    act(&mut store);
    bytes
}

/// How many bytes `act` writes when nothing stops it.
fn bytes_written(base: &[u8], act: impl FnOnce(&mut Store<'_>)) -> usize {
    let mut bytes = base.to_vec();
    let (mut store, _) = Store::open(&mut bytes, ID);
    store.written = 0;
    act(&mut store);
    store.written
}

/// After a stop at any byte of `act`, the reopened store holds either what it held before
/// or what it holds after, with no record damaged.
fn survives_every_stop(base: &[u8], act: impl Fn(&mut Store<'_>) + Copy) {
    let before: Vec<Got> = {
        let mut bytes = base.to_vec();
        let (mut store, _) = Store::open(&mut bytes, ID);
        read(&mut store, 0).into_iter().map(|r| r.2).collect()
    };
    let after: Vec<Got> = {
        let mut bytes = stopped_at(base, usize::MAX, act);
        let (mut store, _) = Store::open(&mut bytes, ID);
        read(&mut store, 0).into_iter().map(|r| r.2).collect()
    };
    let total = bytes_written(base, act);
    assert!(total > 0);
    let (mut as_before, mut as_after) = (0, 0);
    for n in 0..=total {
        let mut bytes = stopped_at(base, n, act);
        let (mut store, opened) = Store::open(&mut bytes, ID);
        let Opened::Kept { damaged, .. } = opened else {
            panic!("stopped at {n}: the store was not kept");
        };
        assert_eq!(damaged, 0, "stopped at {n}");
        let got: Vec<Got> = read(&mut store, 0).into_iter().map(|r| r.2).collect();
        // Dropping the oldest to make room is published before the new record is written,
        // so a stop in between leaves the old records without the oldest.
        let is_before = got == before;
        let is_after = got == after;
        let is_trimmed = got.len() < before.len() && got == before[before.len() - got.len()..];
        assert!(
            is_before || is_after || is_trimmed,
            "stopped at {n}: {got:?}"
        );
        as_before += usize::from(is_before);
        as_after += usize::from(is_after);
    }
    // The last byte of a write is the one that publishes it.
    assert!(as_before > 0 && as_after > 0);
}

#[test]
fn a_push_stopped_at_any_byte_loses_that_record_only() {
    let mut base = vec![0; SIZE];
    {
        let (mut store, _) = Store::open(&mut base, ID);
        for n in 0..3 {
            store.push(1, &text(n));
        }
    }
    survives_every_stop(&base, |s| {
        s.push(7, "the record being written");
    });
}

#[test]
fn a_push_that_drops_the_oldest_stopped_at_any_byte() {
    let mut base = vec![0; SIZE];
    {
        let (mut store, _) = Store::open(&mut base, ID);
        let size = 12 + text(0).len() as u32;
        // Full, and the wrap in the middle of the next record.
        for n in 0..store.capacity() / size + 3 {
            store.push(1, &text(n));
        }
    }
    survives_every_stop(&base, |s| {
        s.push(7, &"a longer record than the one it pushes out, ".repeat(3));
    });
}

#[test]
fn an_acknowledgement_stopped_at_any_byte() {
    let mut base = vec![0; SIZE];
    {
        let (mut store, _) = Store::open(&mut base, ID);
        for n in 0..5 {
            store.push(1, &text(n));
        }
    }
    survives_every_stop(&base, |s| s.acknowledge(s.id(), 3));
}

thread_local! {
    /// How many bytes the next [`Store::open`] on this thread may write.
    pub(crate) static OPEN_LIMIT: Cell<Option<usize>> = const { Cell::new(None) };
}

/// Opens `bytes` with the open's own writes stopped after `n` bytes.
fn open_stopped_at(bytes: &mut [u8], n: usize) -> Opened {
    OPEN_LIMIT.set(Some(n));
    let (_, opened) = Store::open(bytes, ID);
    OPEN_LIMIT.set(None);
    opened
}

#[test]
fn starting_a_store_stopped_at_any_byte_leaves_one_that_opens() {
    for base in [vec![0; SIZE], vec![0xFF; SIZE], vec![0x5A; SIZE]] {
        for n in 0..=RING_START + SLOT_LEN {
            let mut bytes = base.clone();
            open_stopped_at(&mut bytes, n);
            let (mut store, opened) = Store::open(&mut bytes, ID);
            assert!(matches!(
                opened,
                Opened::Fresh
                    | Opened::Kept {
                        records: 0,
                        damaged: 0
                    }
            ));
            store.push(1, "x");
            assert_eq!(numbers(&mut store), [0]);
        }
    }
}

#[test]
fn reopening_stopped_at_any_byte_keeps_the_records() {
    let mut base = vec![0; SIZE];
    {
        let (mut store, _) = Store::open(&mut base, ID);
        store.push(1, "a");
        store.push(1, "b");
    }
    for n in 0..=SLOT_LEN {
        let mut bytes = base.clone();
        assert_eq!(
            open_stopped_at(&mut bytes, n),
            Opened::Kept {
                records: 2,
                damaged: 0
            }
        );
        let (mut store, opened) = Store::open(&mut bytes, ID);
        assert_eq!(
            opened,
            Opened::Kept {
                records: 2,
                damaged: 0
            }
        );
        assert_eq!(numbers(&mut store), [0, 1]);
        // The boot is the next one, or the one after if the first open got to publish.
        assert!((2..=3).contains(&store.boot()), "stopped at {n}");
    }
}

/// Pushes records 0 to 7, which fit the ring.
fn eight(bytes: &mut [u8]) -> Store<'_> {
    let (mut store, _) = Store::open(bytes, ID);
    for n in 0..8 {
        store.push(1, &text(n));
    }
    store
}

#[test]
fn a_batch_from_the_middle_returns_those_records_only() {
    let mut bytes = vec![0; SIZE];
    let mut store = eight(&mut bytes);
    store.acknowledge(store.id(), 2);
    for n in 8..14 {
        store.push(1, &text(n));
    }
    // The ring has wrapped by now.
    let from = store.next() - 3;
    let batch = store.batch(Some(store.id()), from, 4000);
    let seqs: Vec<u32> = batch.lines().map(|line| line.seq()).collect();
    assert_eq!(seqs, [from, from + 1, from + 2]);
    assert_eq!((batch.first(), batch.next(), batch.lost()), (from, 14, 0));
}

/// Eight records, the second damaged, and a batch from 4 that does not see the damage.
fn staged(bytes: &mut [u8]) -> Store<'_> {
    let mut store = eight(bytes);
    damage(&mut store, 1);
    assert_eq!(store.batch(Some(store.id()), 4, 4000).len(), 4);
    assert_eq!((store.len(), store.lost()), (8, 0));
    store
}

#[test]
fn damage_below_the_number_asked_from_is_caught_by_a_full_read_acknowledge_or_open() {
    // A batch checks only the records it returns, so damage below `from` is found by the
    // first read from lower down, by the acknowledgement that frees it, or by an open.
    let mut bytes = vec![0; SIZE];
    let mut store = staged(&mut bytes);
    assert!(store.batch(Some(store.id()), 0, 4000).is_empty());
    assert_eq!((store.len(), store.lost()), (0, 8));

    let mut bytes = vec![0; SIZE];
    let mut store = staged(&mut bytes);
    store.acknowledge(store.id(), 4);
    assert_eq!((store.len(), store.lost(), store.acknowledged()), (0, 4, 4));

    let mut bytes = vec![0; SIZE];
    staged(&mut bytes);
    let (store, opened) = reopen(&mut bytes);
    assert_eq!(
        opened,
        Opened::Kept {
            records: 0,
            damaged: 8
        }
    );
    assert_eq!(store.lost(), 8);
}

#[test]
fn a_length_that_runs_past_the_records_below_the_number_asked_from_is_damage() {
    let mut bytes = vec![0; SIZE];
    let mut store = eight(&mut bytes);
    store.buf[RING_START + 92 + 3] = 255;
    assert!(store.batch(Some(store.id()), 5, 4000).is_empty());
    assert_eq!((store.len(), store.lost()), (0, 8));
}

#[test]
fn numbers_that_run_out_start_the_store_afresh_with_the_next_id() {
    let mut bytes = vec![0; SIZE];
    let (mut store, _) = Store::open(&mut bytes, ID);
    store.state.next = u32::MAX - 2;
    store.state.acked = u32::MAX - 2;
    store.publish(&mut |_| {});
    assert_eq!(store.push(1, &text(0)), u32::MAX - 2);
    assert_eq!(store.push(2, &text(1)), u32::MAX - 1);
    assert_eq!(store.push(3, &text(2)), 0);
    assert_eq!((store.id(), store.next(), store.len()), (ID + 1, 1, 1));
    assert_eq!(
        (store.boot(), store.lost(), store.acknowledged()),
        (1, 0, 0)
    );
    assert_eq!(store.push(4, &text(3)), 1);
    let batch = store.batch(Some(ID), u32::MAX - 1, 4000);
    assert_eq!(
        (batch.store(), batch.restarted(), batch.first()),
        (ID + 1, true, 0)
    );
    assert_eq!(numbers(&mut store), [0, 1]);
    let (mut store, _) = reopen(&mut bytes);
    assert_eq!((store.id(), store.next()), (ID + 1, 2));
    assert_eq!(store.push(5, &text(4)), 2);
}

#[test]
fn the_id_wraps_when_numbers_run_out() {
    let mut bytes = vec![0; SIZE];
    let (mut store, _) = Store::open(&mut bytes, u32::MAX);
    store.state.next = u32::MAX;
    store.publish(&mut |_| {});
    assert_eq!(store.push(1, "a"), 0);
    assert_eq!((store.id(), store.lost()), (0, 0));
}

#[test]
fn sizes_that_do_not_add_up_to_the_bytes_used_are_damage_on_open() {
    for (records, extra) in [(3, 5), (3, 0), (0, 5)] {
        let mut bytes = vec![0; SIZE];
        {
            let (mut store, _) = Store::open(&mut bytes, ID);
            for n in 0..records {
                store.push(1, &text(n));
            }
            store.state.used += extra;
            store.publish(&mut |_| {});
        }
        let (store, opened) = reopen(&mut bytes);
        let damaged = if extra == 0 { 0 } else { records };
        assert_eq!(
            opened,
            Opened::Kept {
                records: if extra == 0 { records } else { 0 },
                damaged
            }
        );
        assert_eq!((store.used() == 0), extra != 0 || records == 0);
    }
}
