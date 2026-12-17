use std::vec;
use std::vec::Vec;

use render::{E1003, Panel};

use crate::{
    Decoder, Encoder, Error, Fnv, MIN_PIECE, Totals, decode_piece, encode_rows, screen_row,
};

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

/// Codes `bytes` pushed `chunk` at a time into pieces of at most `size`.
fn pieces(bytes: &[u8], size: usize, chunk: usize) -> (Vec<Vec<u8>>, Totals) {
    let mut buffer = vec![0; size];
    let mut e = Encoder::new(&mut buffer);
    let mut all = Vec::new();
    for part in bytes.chunks(chunk) {
        e.push(part, |p| -> Result<(), ()> {
            all.push(p.to_vec());
            Ok(())
        })
        .unwrap();
    }
    let totals = e
        .finish(|p| -> Result<(), ()> {
            all.push(p.to_vec());
            Ok(())
        })
        .unwrap();
    assert_eq!(totals.bytes, bytes.len());
    assert_eq!(totals.pieces, all.len());
    (all, totals)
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

/// Push sizes tried beyond the whole input at once: a byte, an odd size, and a row of the panel.
const CHUNKS: [usize; 3] = [1, 7, 936];

/// Piece sizes where the encoder's limits meet: the smallest pieces, a literal span (128) and a
/// short run (129) beside a piece, a row of the panel, and the largest size tried.
fn is_edge(size: usize) -> bool {
    matches!(size, 2..=8 | 127..=132 | 931..=940 | 3995..=4000)
}

/// Round trip at `size` with the bytes pushed at once: every piece is within it and decodes
/// alone, and the whole matches. With `chunked`, also checks that the pieces do not depend on how
/// the bytes were pushed.
fn round_trip_with(bytes: &[u8], size: usize, chunked: bool) {
    let (all, totals) = pieces(bytes, size, usize::MAX);
    assert!(all.iter().all(|p| p.len() <= size));
    let mut one = vec![0; bytes.len()];
    let sum: usize = all.iter().map(|p| decode_piece(p, &mut one).unwrap()).sum();
    assert_eq!(sum, bytes.len());
    let (frame, h) = decoded(&all, bytes.len()).unwrap();
    assert_eq!(frame, bytes, "size {size}");
    assert_eq!((h, totals.hash), (fnv(bytes), fnv(bytes)), "size {size}");
    if chunked {
        for chunk in CHUNKS {
            assert!(
                pieces(bytes, size, chunk) == (all.clone(), totals),
                "size {size}, pushes of {chunk}"
            );
        }
    }
}

/// Round trip at `size`, whatever the push size.
fn round_trip(bytes: &[u8], size: usize) {
    round_trip_with(bytes, size, true);
}

/// Every piece size is pushed at once; the edge sizes are also pushed in smaller chunks.
fn every_size(bytes: &[u8]) {
    for size in MIN_PIECE..=4000 {
        round_trip_with(bytes, size, is_edge(size));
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
    let (all, totals) = pieces(&[], 10, 1);
    assert!(all.is_empty());
    assert_eq!(totals.hash, Fnv::new().value());
    assert_eq!(decoded(&all, 0), Ok((vec![], totals.hash)));
}

#[test]
fn a_single_byte_and_a_pair_are_literals() {
    assert_eq!(pieces(&[9], 4, 1).0, [vec![0, 9]]);
    assert_eq!(pieces(&[9, 9], 4, 1).0, [vec![1, 9, 9]]);
    assert_eq!(pieces(&[9, 9, 9], 4, 1).0, [vec![0x80, 9]]);
}

#[test]
fn a_piece_holds_whole_tokens_and_a_long_run_is_split_to_fit() {
    let (all, _) = pieces(&[5; 1000], 3, 1);
    assert!(all.len() > 1);
    assert!(all.iter().all(|p| p.len() == 2));
}

#[test]
fn a_rows_bytes_are_the_panels_own_unpack() {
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
        let want: Vec<u8> = unpacked.chunks(2).map(|p| p[0] << 4 | p[1]).collect();
        let mut row = vec![0; w / 2];
        for (y, row_words) in words.chunks(w / 4).enumerate() {
            screen_row(row_words, panel.mirror_x, &mut row);
            assert_eq!(row, want[y * row.len()..(y + 1) * row.len()], "row {y}");
        }
    }
}

#[test]
fn a_frame_coded_row_by_row_round_trips() {
    for panel in [
        E1003,
        Panel {
            mirror_x: false,
            ..E1003
        },
    ] {
        let (w, h) = (usize::from(panel.width), 12);
        // Noise, with whole rows and stretches of a row left blank so runs cross rows.
        let mut levels: Vec<u8> = noise(w * h, 5).iter().map(|b| b % 16).collect();
        levels[3 * w..6 * w].fill(15);
        levels[8 * w + 100..8 * w + 1600].fill(2);
        let words = panel.pack(panel.width, &levels);
        let want: Vec<u8> = levels.chunks(2).map(|p| p[0] << 4 | p[1]).collect();
        for size in [2, 7, 130, 4000] {
            let mut buffer = vec![0; size];
            let mut e = Encoder::new(&mut buffer);
            let (mut d, mut frame) = (Decoder::new(want.len()), vec![0; want.len()]);
            let mut row = vec![0; w / 2];
            let mut feed = |p: &[u8]| d.feed(p, &mut frame);
            for row_words in words.chunks(w / 4) {
                screen_row(row_words, panel.mirror_x, &mut row);
                e.push(&row, &mut feed).unwrap();
            }
            let totals = e.finish(&mut feed).unwrap();
            assert_eq!(frame, want, "size {size}");
            assert_eq!(d.finish(), Ok(totals.hash));
            assert_eq!(totals.bytes, want.len());
        }
    }
}

#[test]
fn a_run_across_pushes_is_one_run() {
    let mut buffer = [0; 4000];
    let mut e = Encoder::new(&mut buffer);
    let mut all = Vec::new();
    let mut keep = |p: &[u8]| -> Result<(), ()> {
        all.push(p.to_vec());
        Ok(())
    };
    for _ in 0..10 {
        e.push(&[7; 30], &mut keep).unwrap();
    }
    e.finish(&mut keep).unwrap();
    // 300 bytes: one long token, 300 - 130 = 170.
    assert_eq!(all, [vec![0xFF, 7, 170, 0]]);
}

#[test]
#[should_panic(expected = "a row's bytes are two a word")]
fn a_row_buffer_of_the_wrong_length_panics() {
    screen_row(&[0; 4], true, &mut [0; 7]);
}

#[test]
#[should_panic(expected = "a piece needs 2 bytes")]
fn a_piece_buffer_of_one_byte_panics() {
    Encoder::new(&mut [0; 1]);
}

#[test]
fn the_decoder_refuses_what_is_not_the_frame() {
    let bytes = noise(300, 1);
    let (all, _) = pieces(&bytes, 50, 1);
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

#[test]
fn a_kept_frame_decodes_to_the_panels_own_unpack() {
    for panel in [
        E1003,
        Panel {
            mirror_x: false,
            ..E1003
        },
    ] {
        let (w, h) = (usize::from(panel.width), 12);
        let mut levels: Vec<u8> = noise(w * h, 9).iter().map(|b| b % 16).collect();
        levels[2 * w..5 * w].fill(15);
        let words = panel.pack(panel.width, &levels);
        let want: Vec<u8> = panel
            .unpack(panel.width, &words)
            .chunks(2)
            .map(|p| p[0] << 4 | p[1])
            .collect();
        for size in [2, 130, 4000] {
            let (mut piece, mut row) = (vec![0; size], vec![0; w / 2]);
            let (mut d, mut frame) = (Decoder::new(want.len()), vec![0; want.len()]);
            let totals = encode_rows(&words, w / 4, panel.mirror_x, &mut piece, &mut row, |p| {
                d.feed(p, &mut frame)
            })
            .unwrap();
            assert_eq!(frame, want, "size {size}");
            assert_eq!(d.finish(), Ok(totals.hash));
            assert_eq!(totals.bytes, want.len());
        }
    }
}

#[test]
fn a_sink_error_stops_the_frame() {
    let words = [0u16; 8 * 100];
    let (mut piece, mut row) = (vec![0; 4000], vec![0; 16]);
    let mut seen = 0;
    let stopped = encode_rows(&words, 8, true, &mut piece, &mut row, |_| {
        seen += 1;
        Err("stop")
    });
    assert_eq!(stopped, Err("stop"));
    assert_eq!(seen, 1);
}

#[test]
#[should_panic(expected = "a frame is whole rows")]
fn a_frame_of_part_of_a_row_panics() {
    let (mut piece, mut row) = (vec![0; 10], vec![0; 16]);
    let _ = encode_rows::<()>(&[0; 12], 8, true, &mut piece, &mut row, |_| Ok(()));
}
