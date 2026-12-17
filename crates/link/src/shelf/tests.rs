use std::cell::Cell;
use std::thread;
use std::time::{Duration, Instant};

use protocol::Part;

use super::*;

const LONG: Duration = Duration::from_secs(10);

/// What the link side saw, owned.
#[derive(Debug, PartialEq)]
enum Seen {
    Begin(u32),
    Piece(Vec<u8>),
    End(u32),
    Failed(String),
}

fn own(part: Part<'_>) -> Seen {
    match part {
        Part::Begin { bytes, .. } => Seen::Begin(bytes),
        Part::Piece(p) => Seen::Piece(p.to_vec()),
        Part::End { pieces, .. } => Seen::End(pieces),
        Part::Failed(r) => Seen::Failed(r.to_string()),
    }
}

/// Polls `taker` until it has a part.
fn take(taker: &mut impl Captures) -> Seen {
    let t = Instant::now();
    loop {
        if let Some(part) = taker.next() {
            return own(part);
        }
        assert!(t.elapsed() < LONG, "no part came");
        thread::yield_now();
    }
}

#[test]
fn a_request_wakes_and_the_maker_begins_on_it_once() {
    let woken = Cell::new(0);
    let (maker, mut taker) = shelf(|| woken.set(woken.get() + 1));
    assert!(maker.begin().is_none());
    taker.request(7);
    assert_eq!(woken.get(), 1);
    assert!(maker.begin().is_some());
    assert!(maker.begin().is_none());
}

#[test]
fn parts_arrive_in_order_one_at_a_time() {
    let (maker, mut taker) = shelf(|| {});
    taker.request(1);
    let started = maker.begin().unwrap();
    let maker_side = thread::spawn(move || {
        let begin = Part::Begin {
            width: 8,
            height: 2,
            bytes: 8,
        };
        maker.put(started, begin, LONG).unwrap();
        for piece in [&[1u8, 2, 3][..], &[4], &[5, 6]] {
            maker.put(started, Part::Piece(piece), LONG).unwrap();
        }
        let end = Part::End {
            pieces: 3,
            bytes: 8,
            hash: 9,
        };
        maker.put(started, end, LONG).unwrap();
    });
    assert_eq!(take(&mut taker), Seen::Begin(8));
    assert_eq!(take(&mut taker), Seen::Piece(vec![1, 2, 3]));
    assert_eq!(take(&mut taker), Seen::Piece(vec![4]));
    assert_eq!(take(&mut taker), Seen::Piece(vec![5, 6]));
    assert_eq!(take(&mut taker), Seen::End(3));
    maker_side.join().unwrap();
    assert!(taker.next().is_none());
}

#[test]
fn a_part_waits_on_the_shelf_until_taken() {
    let (maker, mut taker) = shelf(|| {});
    taker.request(1);
    let started = maker.begin().unwrap();
    let maker_side = thread::spawn(move || {
        let t = Instant::now();
        maker.put(started, Part::Piece(&[1]), LONG).unwrap();
        t.elapsed()
    });
    thread::sleep(Duration::from_millis(100));
    assert_eq!(take(&mut taker), Seen::Piece(vec![1]));
    assert!(maker_side.join().unwrap() >= Duration::from_millis(90));
}

#[test]
fn an_abandon_ends_the_makers_wait() {
    let (maker, mut taker) = shelf(|| {});
    taker.request(1);
    let started = maker.begin().unwrap();
    let maker_side = thread::spawn(move || {
        let first = maker.put(started, Part::Piece(&[1]), LONG);
        let next = maker.put(started, Part::Piece(&[2]), LONG);
        (first, next)
    });
    thread::sleep(Duration::from_millis(50));
    taker.abandon();
    assert_eq!(
        maker_side.join().unwrap(),
        (Err(Stop::Abandoned), Err(Stop::Abandoned))
    );
    assert!(taker.next().is_none());
}

#[test]
fn a_new_request_ends_the_old_capture_and_starts_clean() {
    let (maker, mut taker) = shelf(|| {});
    taker.request(1);
    let old = maker.begin().unwrap();
    taker.abandon();
    taker.request(2);
    assert_eq!(
        maker.put(old, Part::Piece(&[1]), Duration::ZERO),
        Err(Stop::Abandoned)
    );
    assert!(taker.next().is_none());
    let new = maker.begin().unwrap();
    let maker_side = thread::spawn(move || maker.put(new, Part::Piece(&[9]), LONG));
    assert_eq!(take(&mut taker), Seen::Piece(vec![9]));
    assert_eq!(maker_side.join().unwrap(), Ok(()));
}

#[test]
fn a_part_not_taken_in_time_becomes_a_failure() {
    let (maker, mut taker) = shelf(|| {});
    taker.request(1);
    let started = maker.begin().unwrap();
    assert_eq!(
        maker.put(started, Part::Piece(&[1, 2]), Duration::from_millis(20)),
        Err(Stop::TimedOut)
    );
    assert_eq!(take(&mut taker), Seen::Failed("capture timed out".into()));
    assert!(taker.next().is_none());
}

#[test]
fn a_failure_carries_its_reason() {
    let (maker, mut taker) = shelf(|| {});
    taker.request(1);
    let started = maker.begin().unwrap();
    let maker_side = thread::spawn(move || maker.put(started, Part::Failed("no room"), LONG));
    assert_eq!(take(&mut taker), Seen::Failed("no room".into()));
    maker_side.join().unwrap().unwrap();
}

#[test]
fn the_largest_piece_goes_whole() {
    let (maker, mut taker) = shelf(|| {});
    taker.request(1);
    let started = maker.begin().unwrap();
    let big = vec![0xAB; PIECE_MAX];
    let sent = big.clone();
    let maker_side = thread::spawn(move || maker.put(started, Part::Piece(&sent), LONG));
    assert_eq!(take(&mut taker), Seen::Piece(big));
    maker_side.join().unwrap().unwrap();
}
