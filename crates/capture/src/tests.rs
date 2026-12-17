use std::vec;
use std::vec::Vec;

use render::{E1003, Frame, Panel};

use crate::{Decoder, Encoder, Error, Fnv, MIN_PIECE, Screen, Source, decode_piece};

/// A repeatable stream of noise.
fn noise(len: usize, seed: u32) -> Vec<u8> {
    let mut x = seed | 1;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x >> 11) as u8
        })
        .collect()
}

/// Codes `bytes` into pieces of at most `size`.
fn pieces(bytes: &[u8], size: usize) -> (Vec<Vec<u8>>, u32) {
    let mut e = Encoder::new(bytes);
    let mut out = vec![0; size];
    let mut all = Vec::new();
    loop {
        let n = e.next_piece(&mut out);
        if n == 0 {
            break;
        }
        all.push(out[..n].to_vec());
    }
    assert!(e.done());
    assert_eq!(e.coded(), bytes.len());
    assert_eq!(e.pieces(), all.len());
    (all, e.hash())
}

/// Decodes `pieces` as a frame of `len` bytes.
fn decoded(pieces: &[Vec<u8>], len: usize) -> Result<(Vec<u8>, u32), Error> {
    let (mut d, mut frame) = (Decoder::new(len), vec![0; len]);
    for p in pieces {
        d.feed(p, &mut frame)?;
    }
    d.finish().map(|hash| (frame, hash))
}

fn fnv(bytes: &[u8]) -> u32 {
    let mut h = Fnv::new();
    h.update(bytes);
    h.value()
}

/// Round trip at `size`: every piece is within it and decodes alone, and the whole matches.
fn round_trip(bytes: &[u8], size: usize) {
    let (all, hash) = pieces(bytes, size);
    assert!(all.iter().all(|p| p.len() <= size));
    let mut one = vec![0; bytes.len()];
    let sum: usize = all.iter().map(|p| decode_piece(p, &mut one).unwrap()).sum();
    assert_eq!(sum, bytes.len());
    let (frame, h) = decoded(&all, bytes.len()).unwrap();
    assert_eq!(frame, bytes, "size {size}");
    assert_eq!((h, hash), (fnv(bytes), fnv(bytes)), "size {size}");
}

fn every_size(bytes: &[u8]) {
    for size in MIN_PIECE..=4000 {
        round_trip(bytes, size);
    }
}

#[test]
fn noise_round_trips_at_every_piece_size() {
    every_size(&noise(6000, 7));
}

#[test]
fn long_runs_round_trip_at_every_piece_size() {
    let mut bytes = vec![0xFF; 70_000];
    bytes.extend(vec![0x12; 129]);
    bytes.extend(vec![0x34; 130]);
    bytes.extend(vec![0x56; 3]);
    bytes.extend(vec![0xFF; 65_665]);
    bytes.extend(vec![0xFF; 65_666]);
    bytes.push(1);
    for size in [2, 3, 4, 5, 129, 130, 131, 4000] {
        round_trip(&bytes, size);
    }
}

#[test]
fn alternating_patterns_round_trip_at_every_piece_size() {
    let ab: Vec<u8> = (0..5000)
        .map(|i| if i % 2 == 0 { 0xAB } else { 0xBA })
        .collect();
    every_size(&ab);
    // Pairs, which are never a run of three.
    let pairs: Vec<u8> = (0..5000).map(|i| (i / 2 % 2) as u8).collect();
    every_size(&pairs);
    // Runs just short of and at the shortest run.
    let mixed: Vec<u8> = (0..5000).map(|i| (i / (2 + i % 3) % 7) as u8).collect();
    every_size(&mixed);
}

#[test]
fn an_empty_source_makes_no_piece() {
    let (all, hash) = pieces(&[], 10);
    assert!(all.is_empty());
    assert_eq!(hash, Fnv::new().value());
    assert_eq!(decoded(&all, 0), Ok((vec![], hash)));
}

#[test]
fn a_single_byte_and_a_pair_are_literals() {
    assert_eq!(pieces(&[9], 4).0, [vec![0, 9]]);
    assert_eq!(pieces(&[9, 9], 4).0, [vec![1, 9, 9]]);
    assert_eq!(pieces(&[9, 9, 9], 4).0, [vec![0x80, 9]]);
}

#[test]
fn a_piece_holds_whole_tokens_and_a_long_run_is_split_to_fit() {
    let (all, _) = pieces(&[5; 1000], 3);
    assert!(all.len() > 1);
    assert!(all.iter().all(|p| p.len() == 2));
}

#[test]
fn a_frame_in_pieces_is_equal_to_the_panels_own_unpack() {
    for panel in [
        E1003,
        Panel {
            mirror_x: false,
            ..E1003
        },
    ] {
        let (w, h) = (usize::from(panel.width), 8);
        let levels: Vec<u8> = noise(w * h, 3).iter().map(|b| b % 16).collect();
        let words = panel.pack(panel.width, &levels);
        let unpacked = panel.unpack(panel.width, &words);
        assert_eq!(unpacked, levels);
        let screen = Screen::new(&words, panel.width, panel.mirror_x).unwrap();
        let want: Vec<u8> = unpacked.chunks(2).map(|p| p[0] << 4 | p[1]).collect();
        assert_eq!(screen.len(), want.len());
        let got: Vec<u8> = (0..screen.len()).map(|i| screen.at(i)).collect();
        assert_eq!(got, want);
        let mut row = vec![0; screen.row_bytes()];
        screen.row(3, &mut row);
        assert_eq!(row, want[3 * row.len()..4 * row.len()]);
        // Fills from any start, across rows, agree with `at`.
        for from in [
            0,
            1,
            row.len() - 1,
            row.len(),
            row.len() + 1,
            want.len() - 5,
        ] {
            let mut got = [0; 7];
            let n = screen.fill(from, &mut got);
            assert_eq!(n, 7.min(want.len() - from));
            assert_eq!(got[..n], want[from..from + n]);
        }
        round_trip_screen(&screen, &want);
    }
}

fn round_trip_screen(screen: &Screen, want: &[u8]) {
    for size in [2, 7, 130, 4000] {
        let mut e = Encoder::new(screen);
        let mut out = vec![0; size];
        let mut d = Decoder::new(want.len());
        let mut frame = vec![0; want.len()];
        loop {
            let n = e.next_piece(&mut out);
            if n == 0 {
                break;
            }
            d.feed(&out[..n], &mut frame).unwrap();
        }
        assert_eq!(frame, want);
        assert_eq!(d.finish(), Ok(e.hash()));
    }
}

#[test]
fn a_screen_needs_whole_rows_of_four_pixel_words() {
    let words = [0u16; 6];
    assert!(Screen::new(&words, 8, true).is_some());
    assert!(Screen::new(&words, 12, true).is_some());
    assert!(Screen::new(&words, 16, true).is_none());
    assert!(Screen::new(&words, 6, true).is_none());
    assert!(Screen::new(&words, 0, true).is_none());
}

#[test]
fn the_decoder_refuses_what_is_not_the_frame() {
    let bytes = noise(300, 1);
    let (all, _) = pieces(&bytes, 50);
    assert!(matches!(
        decoded(&all[..all.len() - 1], 300),
        Err(Error::Short { .. })
    ));
    assert_eq!(decoded(&all, 299), Err(Error::Long));
    assert_eq!(
        decoded(&all, 301),
        Err(Error::Short {
            have: 300,
            want: 301
        })
    );
    // A piece cut inside a token.
    let mut out = [0; 300];
    assert_eq!(decode_piece(&[5, 1, 2], &mut out), Err(Error::Cut));
    assert_eq!(decode_piece(&[0x80], &mut out), Err(Error::Cut));
    assert_eq!(decode_piece(&[0xFF, 1, 0], &mut out), Err(Error::Cut));
    // A repeated piece is a wrong length or hash, never a panic.
    let mut twice = all.clone();
    twice.push(all[0].clone());
    assert!(decoded(&twice, 300).is_err());
}

#[test]
fn a_frame_of_a_panel_is_the_same_bytes_as_its_unpacked_levels() {
    let frame = Frame::new(E1003);
    let screen = Screen::new(&frame.levels, E1003.width, E1003.mirror_x).unwrap();
    assert_eq!(screen.len(), 1_314_144);
    assert!((0..screen.len()).all(|i| screen.at(i) == 0xFF));
}

#[test]
#[should_panic(expected = "a row buffer is a row long")]
fn a_row_buffer_of_the_wrong_length_panics() {
    let words = [0u16; 8];
    let screen = Screen::new(&words, 8, true).unwrap();
    screen.row(1, &mut [0; 5]);
}

#[test]
fn a_frame_buffer_shorter_than_the_frame_is_an_error() {
    let mut d = Decoder::new(10);
    assert_eq!(
        d.feed(&[0, 1], &mut [0; 9]),
        Err(Error::Room { have: 9, want: 10 })
    );
}

#[test]
fn a_literal_cut_near_the_frames_end_is_cut_not_long() {
    // Room for three bytes, a literal of four with only two in the piece.
    assert_eq!(decode_piece(&[3, 1, 2], &mut [0; 3]), Err(Error::Cut));
    assert_eq!(
        decode_piece(&[3, 1, 2, 3, 4], &mut [0; 3]),
        Err(Error::Long)
    );
}
