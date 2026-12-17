mod fake;

use embedded_hal::spi::SpiBus;
use fake::{Event, Fake};
use it8951::{Area, CHUNK, Error, It8951, Mode, ReadError};

type Driver = It8951<fake::Spi, fake::Cs, fake::Rdy, fake::Rst, fake::Delay>;

fn driver(fake: &Fake) -> Driver {
    let (spi, cs, rdy, rst, delay) = fake.handles();
    It8951::new(spi, cs, rdy, rst, delay)
}

#[test]
fn a_command_goes_out_word_by_word_each_after_ready() {
    let fake = Fake::new();
    fake.busy_polls_after_word(3);
    let mut d = driver(&fake);
    d.run().unwrap();
    d.set_temperature(22).unwrap();
    let words = fake.words();
    assert_eq!(words.len(), 4);
    assert!(
        fake.every_frame_flushed(),
        "chip select rose before a flush"
    );
    assert!(words.iter().all(|w| w.2), "a word went out while busy");
    assert_eq!(
        fake.pairs(),
        [
            (0x6000, 0x0001),
            (0x6000, 0x0040),
            (0x0000, 1),
            (0x0000, 22)
        ]
    );
}

#[test]
fn init_resets_runs_and_declares_vcom_and_temperature() {
    let fake = Fake::new();
    let mut d = driver(&fake);
    d.init(1400, 22).unwrap();
    let events = fake.events();
    let reset: Vec<_> = events
        .iter()
        .filter(|e| !matches!(e, Event::Frame { .. }))
        .cloned()
        .collect();
    assert_eq!(
        reset,
        [
            Event::Reset(false),
            Event::Delay(20_000_000),
            Event::Reset(true),
            Event::Delay(200_000_000),
        ]
    );
    assert_eq!(
        fake.pairs(),
        [
            (0x6000, 0x0001),
            (0x6000, 0x0039),
            (0x0000, 2),
            (0x0000, 1400),
            (0x6000, 0x0040),
            (0x0000, 1),
            (0x0000, 22),
            (0x6000, 0x0302),
            (0x6000, 0x0011),
            (0x0000, 0x0004),
            (0x0000, 1),
            (0x6000, 0x0011),
            (0x0000, 0x0208),
            (0x0000, 0x36E0),
            (0x6000, 0x0011),
            (0x0000, 0x020A),
            (0x0000, 0x0011),
        ]
    );
    assert!(fake.every_frame_opened_ready());
    assert!(fake.every_frame_flushed());
}

#[test]
fn info_is_read_back() {
    let fake = Fake::new();
    let info = driver(&fake).init(1400, 22).unwrap();
    assert_eq!((info.width, info.height), (1872, 1404));
    assert_eq!(info.image_buffer, 0x0011_36E0);
    assert_eq!(info.firmware.as_str(), "SWv_1.0");
    assert_eq!(info.waveform.as_str(), "3M29T");
}

#[test]
fn the_temperature_picks_the_table() {
    let fake = Fake::new();
    driver(&fake).set_temperature(45).unwrap();
    assert_eq!(fake.pairs(), [(0x6000, 0x0040), (0x0000, 1), (0x0000, 45)]);
}

#[test]
fn sleep_and_run_send_their_commands() {
    let fake = Fake::new();
    let mut d = driver(&fake);
    d.sleep().unwrap();
    d.run().unwrap();
    assert_eq!(fake.pairs(), [(0x6000, 0x0003), (0x6000, 0x0001)]);
}

#[test]
fn a_controller_that_stays_busy_is_an_error() {
    let fake = Fake::new();
    fake.stuck_busy();
    let err = driver(&fake).run().unwrap_err();
    assert!(matches!(err, Error::NotReady));
    assert!(fake.words().is_empty());
    let waited = fake.total_delay_ns();
    assert!(
        (5_000_000_000..5_100_000_000).contains(&waited),
        "waited {waited} ns"
    );
}

fn ready_driver(fake: &Fake) -> Driver {
    let mut d = driver(fake);
    d.init(1400, 22).unwrap();
    fake.clear_events();
    d
}

fn levels(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i * 7 % 16) as u8).collect()
}

fn area(x: u16, y: u16, w: u16, h: u16) -> Area {
    Area { x, y, w, h }
}

/// Rows of `w` levels packed as a load takes them: four to a word, the first of the
/// controller's columns in the low nibble. Mirrored, its columns run right to left.
fn pack(levels: &[u8], w: usize, mirror: bool) -> Vec<u16> {
    let word = |four: &[u8]| four.iter().rev().fold(0, |w, &l| w << 4 | u16::from(l));
    let row = |row: &[u8]| {
        let mut row = row.to_vec();
        if mirror {
            row.reverse();
        }
        row.chunks(4).map(word).collect::<Vec<u16>>()
    };
    levels.chunks(w).flat_map(row).collect()
}

#[test]
fn the_load_is_the_frames_bytes() {
    // Rows of 200 bytes, so a chunk ends inside a row.
    let words: Vec<u16> = (0..100 * 50u32)
        .map(|i| (i.wrapping_mul(0x9e37_79b9) >> 13) as u16)
        .collect();
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_be_bytes()).collect();
    for mirror in [false, true] {
        let fake = Fake::new();
        let mut d = ready_driver(&fake).mirror_x(mirror);
        d.load(area(8, 0, 400, 50), &words, || {}).unwrap();
        assert_eq!(fake.pixel_bytes(), bytes, "mirror {mirror}");
        assert_eq!(fake.pixel_writes(), [4092, 4092, 1816]);
    }
    // The words a mirrored frame keeps for levels 0 to 7 at x 16 to 23, as render's
    // `a_frame_is_packed_as_the_controller_takes_it` has them.
    let frame = [0x4567, 0x0123];
    assert_eq!(pack(&[0, 1, 2, 3, 4, 5, 6, 7], 8, true), frame);
    let fake = Fake::new();
    let mut d = ready_driver(&fake).mirror_x(true);
    d.load(area(16, 5, 8, 1), &frame, || {}).unwrap();
    assert_eq!(fake.pixel_bytes(), [0x45, 0x67, 0x01, 0x23]);
    let memory = fake.memory();
    for x in 0..8 {
        assert_eq!(memory[5 * 1872 + 1872 - 1 - (16 + x)], x as u8);
    }
}

#[test]
fn a_load_lands_pixel_for_pixel() {
    let fake = Fake::new();
    let mut d = ready_driver(&fake);
    let px = levels(8 * 3);
    d.load(area(16, 5, 8, 3), &pack(&px, 8, false), || {})
        .unwrap();
    assert_eq!(fake.load_address(), 0x0011_36E0);
    assert_eq!(fake.pixel_frames(), 1);
    let memory = fake.memory();
    for (i, level) in px.iter().enumerate() {
        assert_eq!(memory[(5 + i / 8) * 1872 + 16 + i % 8], *level);
    }
    assert_eq!(
        memory.iter().filter(|&&l| l != 0).count(),
        px.iter().filter(|&&l| l != 0).count()
    );
    let pairs = fake.pairs();
    // The image address was written at init and is not written again.
    assert_eq!(
        pairs,
        [
            (0x6000, 0x0021),
            (0, 0x20),
            (0, 16),
            (0, 5),
            (0, 8),
            (0, 3),
            (0x6000, 0x0022)
        ]
    );
    assert!(fake.every_frame_opened_ready());
    assert!(fake.every_frame_flushed());
    assert!(fake.pixels_went_fast());
    assert!(!fake.read_went_fast());
}

/// Words that differ from one another, from a fixed seed.
fn noise(n: usize, seed: u32) -> Vec<u16> {
    (0..n as u32)
        .map(|i| (i.wrapping_add(seed).wrapping_mul(0x9e37_79b9) >> 11) as u16)
        .collect()
}

/// The rows of a read of the area, in the order they came.
fn rows(d: &mut Driver, a: Area) -> Vec<Vec<u16>> {
    let mut rows = Vec::new();
    d.read_area(a, |row| {
        rows.push(row.to_vec());
        Ok::<(), ()>(())
    })
    .unwrap();
    rows
}

/// The commands sent, in order, without their arguments.
fn commands(fake: &Fake) -> Vec<u16> {
    let commands = fake.pairs().into_iter().filter(|p| p.0 == 0x6000);
    commands.map(|p| p.1).collect()
}

#[test]
fn an_area_reads_back_what_was_loaded() {
    let areas = [
        area(0, 0, 1872, 1404),
        area(0, 7, 1872, 10),
        area(8, 5, 400, 50),
        area(0, 0, 4, 1),
        area(1868, 1403, 4, 1),
        area(1868, 0, 4, 1404),
        area(0, 1400, 12, 4),
        area(20, 100, 20, 3),
    ];
    for mirror in [false, true] {
        for a in areas {
            let fake = Fake::new();
            let mut d = ready_driver(&fake).mirror_x(mirror);
            let words = noise(usize::from(a.w / 4) * usize::from(a.h), u32::from(a.x));
            d.load(a, &words, || {}).unwrap();
            let back = rows(&mut d, a);
            let width = usize::from(a.w / 4);
            assert_eq!(back.len(), usize::from(a.h), "{a:?} mirror {mirror}");
            assert!(back.iter().all(|r| r.len() == width), "{a:?}");
            assert!(back.concat() == words, "{a:?} mirror {mirror}");
            assert!(!fake.read_went_fast());
        }
    }
}

#[test]
fn an_inner_area_reads_its_part_of_a_load() {
    let fake = Fake::new();
    let mut d = ready_driver(&fake);
    let outer = noise(468 * 6, 1);
    d.load(area(0, 10, 1872, 6), &outer, || {}).unwrap();
    let inner = rows(&mut d, area(40, 12, 20, 2));
    assert_eq!(inner.len(), 2);
    for (row, got) in inner.iter().enumerate() {
        let from = (2 + row) * 468 + 10;
        assert!(got[..] == outer[from..][..5]);
    }
}

#[test]
fn a_read_of_many_bursts_sends_each_burst_its_commands() {
    let a = area(8, 5, 400, 50);
    let words = noise(100 * 50, 9);
    // The words read, from the area's first to its last: 936 for each row but the last.
    let span: usize = 49 * 936 + 200;
    let fake = Fake::new();
    let mut d = ready_driver(&fake);
    d.load(a, &words, || {}).unwrap();
    fake.clear_events();
    assert!(rows(&mut d, a).concat() == words);
    assert!(commands(&fake) == [0x0012, 0x0013, 0x0015].repeat(span.div_ceil(4096)));
}

#[test]
fn a_read_waits_for_ready() {
    let fake = Fake::new();
    let mut d = ready_driver(&fake);
    fake.busy_polls_after_word(3);
    rows(&mut d, area(0, 0, 8, 1));
    assert!(fake.every_frame_opened_ready());
    fake.stuck_busy();
    assert!(matches!(
        d.read_area(area(0, 0, 8, 1), |_| Ok::<(), ()>(())),
        Err(ReadError::Driver(Error::NotReady))
    ));
}

#[test]
fn a_row_that_fails_ends_the_read_after_the_burst_is_drained() {
    let a = area(8, 5, 400, 50);
    let fake = Fake::new();
    let mut d = ready_driver(&fake);
    d.load(a, &noise(100 * 50, 4), || {}).unwrap();
    fake.clear_events();
    let mut seen = 0;
    let result = d.read_area(a, |_| {
        seen += 1;
        if seen == 3 { Err("stop") } else { Ok(()) }
    });
    assert!(matches!(result, Err(ReadError::Row("stop"))));
    assert_eq!(seen, 3);
    assert_eq!(commands(&fake).last(), Some(&0x0015));
    // The third row ends inside the first burst, which is read to its end.
    assert_eq!(fake.last_read_words(), 4096);
    assert!(fake.every_frame_flushed());

    // A row in the last, partial burst: that burst is read to its end.
    let fake = Fake::new();
    let mut d = ready_driver(&fake);
    d.load(a, &noise(100 * 50, 4), || {}).unwrap();
    fake.clear_events();
    let mut seen = 0;
    let result = d.read_area(a, |_| {
        seen += 1;
        if seen == 49 { Err("stop") } else { Ok(()) }
    });
    assert!(matches!(result, Err(ReadError::Row("stop"))));
    assert_eq!(seen, 49);
    assert_eq!(commands(&fake).last(), Some(&0x0015));
    // The 49th row ends at word 48 * 936 + 199, in the burst after 11 full ones.
    let span = 49 * 936 + 200;
    assert_eq!(fake.last_read_words(), span - 11 * 4096);
    assert!(fake.every_frame_flushed());
}

#[test]
fn a_read_of_the_wrong_place_is_an_area_error_before_anything_is_sent() {
    let fake = Fake::new();
    let mut d = ready_driver(&fake);
    for a in [
        area(2, 0, 8, 1),
        area(0, 0, 6, 1),
        area(1868, 0, 8, 1),
        area(0, 1404, 8, 1),
        area(0, 0, 0, 1),
        area(0, 0, 8, 0),
    ] {
        let result = d.read_area(a, |_| Ok::<(), ()>(()));
        assert!(
            matches!(result, Err(ReadError::Driver(Error::Area))),
            "{a:?}"
        );
    }
    assert!(fake.words().is_empty());
}

#[test]
fn a_mirrored_panel_loads_and_shows_flipped() {
    let fake = Fake::new();
    let mut d = ready_driver(&fake).mirror_x(true);
    let px = levels(8 * 2);
    d.load(area(16, 0, 8, 2), &pack(&px, 8, true), || {})
        .unwrap();
    let memory = fake.memory();
    for (i, level) in px.iter().enumerate() {
        let (row, col) = (i / 8, i % 8);
        assert_eq!(memory[row * 1872 + 1872 - 1 - (16 + col)], *level);
    }
    assert_eq!(fake.pairs()[2], (0, 1872 - 16 - 8));
    fake.clear_events();
    d.start(area(16, 0, 8, 2), Mode::Du).unwrap();
    assert_eq!(fake.pairs()[1], (0, 1872 - 16 - 8));
}

#[test]
fn an_area_off_the_grid_or_the_screen_is_refused() {
    let fake = Fake::new();
    let mut d = ready_driver(&fake);
    for a in [
        area(2, 0, 4, 1),
        area(0, 0, 6, 1),
        area(1868, 0, 8, 1),
        area(0, 1404, 4, 1),
        area(0, 0, 0, 1),
        area(0, 0, 4, 0),
    ] {
        let px = vec![0; usize::from(a.w / 4) * usize::from(a.h)];
        assert!(matches!(d.load(a, &px, || {}), Err(Error::Area)), "{a:?}");
        assert!(matches!(d.start(a, Mode::Gc16), Err(Error::Area)), "{a:?}");
    }
    assert!(matches!(
        d.load(area(0, 0, 4, 2), &[0; 3], || {}),
        Err(Error::Area)
    ));
    assert!(fake.words().is_empty());
}

#[test]
fn between_runs_after_every_chunk() {
    let fake = Fake::new();
    let mut d = ready_driver(&fake).mirror_x(true);
    // 400 x 100 pixels are 20,000 bytes: five chunks.
    let (mut calls, px) = (0, levels(400 * 100));
    d.load(area(8, 0, 400, 100), &pack(&px, 400, true), || calls += 1)
        .unwrap();
    assert_eq!(calls, (400usize * 100 / 2).div_ceil(4092));
    assert_eq!(fake.pixel_frames(), 1);
    let memory = fake.memory();
    for (i, level) in px.iter().enumerate() {
        assert_eq!(memory[i / 400 * 1872 + 1872 - 1 - (8 + i % 400)], *level);
    }
}

#[test]
fn start_is_six_words_and_returns_while_the_waveform_runs() {
    let fake = Fake::new();
    let mut d = ready_driver(&fake);
    assert!(!d.busy().unwrap());
    d.start(area(8, 4, 16, 2), Mode::Gc16).unwrap();
    assert_eq!(
        fake.pairs(),
        [(0x6000, 0x0034), (0, 8), (0, 4), (0, 16), (0, 2), (0, 2)]
    );
    assert!(d.busy().unwrap());
    fake.end_waveform();
    assert!(!d.busy().unwrap());
    d.wait().unwrap();
}

#[test]
fn nothing_is_sent_while_a_waveform_runs() {
    let fake = Fake::new();
    let mut d = ready_driver(&fake);
    d.start(area(0, 0, 4, 1), Mode::Du).unwrap();
    let sent = fake.words().len();
    assert!(matches!(
        d.load(area(0, 0, 4, 1), &[0x1111], || {}),
        Err(Error::NotReady)
    ));
    assert_eq!(fake.words().len(), sent);
    fake.end_waveform();
    d.load(area(0, 0, 4, 1), &[0x1111], || {}).unwrap();
    assert!(fake.every_frame_opened_ready());
}

#[test]
fn modes_are_init_du_and_gc16() {
    for (mode, number) in [(Mode::Init, 0), (Mode::Du, 1), (Mode::Gc16, 2)] {
        let fake = Fake::new();
        let mut d = ready_driver(&fake);
        d.start(area(0, 0, 4, 1), mode).unwrap();
        assert_eq!(fake.pairs()[5], (0, number));
    }
}

/// `a` loaded out of `source`, then cut out and loaded flat: each fake with its `between` count.
fn strided_and_flat(mirror: bool, source: Area, a: Area) -> ((Fake, usize), (Fake, usize)) {
    let all = levels(usize::from(source.w) * usize::from(source.h));
    let (sw, sx, sy) = (usize::from(source.w), source.x, source.y);
    let words = pack(&all, sw, mirror);
    let cut: Vec<u8> = (0..a.h)
        .flat_map(|r| {
            let at = usize::from(a.y - sy + r) * sw + usize::from(a.x - sx);
            all[at..at + usize::from(a.w)].to_vec()
        })
        .collect();
    let (fake, mut calls) = (Fake::new(), 0);
    ready_driver(&fake)
        .mirror_x(mirror)
        .load_from(a, source, &words, || calls += 1)
        .unwrap();
    let (flat, mut flat_calls) = (Fake::new(), 0);
    ready_driver(&flat)
        .mirror_x(mirror)
        .load(a, &pack(&cut, usize::from(a.w), mirror), || flat_calls += 1)
        .unwrap();
    ((fake, calls), (flat, flat_calls))
}

#[test]
fn a_strided_load_sends_what_the_contiguous_load_sends() {
    let sources = [
        area(0, 0, 1872, 1404),
        area(100, 40, 408, 60),
        area(0, 0, 400, 50),
        area(1472, 1354, 400, 50),
    ];
    for mirror in [false, true] {
        for source in sources {
            let wide = (source.w.min(400), source.h.min(50));
            // A wide area, so chunks end inside rows, and a narrow one, each at the source's
            // left, right and middle.
            for (w, h) in [wide, (96, 40.min(source.h))] {
                let right = (source.x + source.w - w, source.y + source.h - h);
                let middle = (
                    source.x + (source.w - w) / 8 * 4,
                    source.y + (source.h - h) / 2,
                );
                for (x, y) in [(source.x, source.y), right, middle] {
                    let a = area(x, y, w, h);
                    let ((fake, calls), (flat, flat_calls)) = strided_and_flat(mirror, source, a);
                    let why = format!("mirror {mirror} source {source:?} area {a:?}");
                    assert_eq!(fake.pixel_bytes(), flat.pixel_bytes(), "{why}");
                    assert_eq!(fake.pixel_writes(), flat.pixel_writes(), "{why}");
                    assert_eq!(calls, flat_calls, "{why}");
                    assert_eq!(fake.memory(), flat.memory(), "{why}");
                }
            }
        }
    }
    // Chunk edges inside rows: the contiguous load's sizes.
    let ((fake, calls), _) = strided_and_flat(false, area(0, 0, 1872, 1404), area(8, 3, 400, 50));
    assert_eq!(fake.pixel_writes(), [4092, 4092, 1816]);
    assert_eq!(calls, 3);
}

#[test]
fn a_source_that_does_not_fit_the_area_is_an_area_error() {
    for mirror in [false, true] {
        a_source_that_does_not_fit(mirror);
    }
}

fn a_source_that_does_not_fit(mirror: bool) {
    let a = area(8, 8, 8, 2);
    let fake = Fake::new();
    let mut d = ready_driver(&fake).mirror_x(mirror);
    let wrong = [
        (area(12, 8, 8, 2), 4),   // starts right of the area's start
        (area(0, 8, 12, 2), 6),   // ends left of the area's end
        (area(8, 9, 8, 2), 4),    // starts below the area's top
        (area(0, 0, 16, 9), 36),  // ends above the area's bottom
        (area(0, 0, 18, 10), 40), // off the 4-px grid, with the words its width gives
    ];
    for (source, n) in wrong {
        assert!(
            matches!(d.load_from(a, source, &vec![0; n], || {}), Err(Error::Area)),
            "{source:?}, mirror {mirror}"
        );
    }
    // Word counts that are not the source's; 4 is the area's.
    for n in [0, 4, 11, 39, 41] {
        assert!(matches!(
            d.load_from(a, area(0, 0, 16, 10), &vec![0; n], || {}),
            Err(Error::Area)
        ));
    }
    assert!(fake.words().is_empty());
    d.load_from(a, area(0, 0, 16, 10), &[0; 40], || {}).unwrap();
}

/// `a` loaded out of `source` as a caller that draws it feeds it: `step` more rows become final
/// at a time, and a chunk of `chunk` bytes goes out once it is full, or once the last row is in.
/// The rows not final yet hold garbage, so a load that reads one sends the wrong bytes.
fn fed(fake: &Fake, mirror: bool, a: Area, source: Area, words: &[u16], step: u16, chunk: usize) {
    let mut d = ready_driver(fake).mirror_x(mirror);
    let mut rows = d.begin_load(a, source, words.len()).unwrap();
    let stride = usize::from(source.w / 4);
    let mut drawn = vec![0xDEAD; words.len()];
    let mut buf = vec![0u8; chunk];
    let mut ready = 0;
    while !rows.is_done() {
        let before = usize::from(ready);
        ready = (ready + step).min(source.h);
        let rows_in = before * stride..usize::from(ready) * stride;
        drawn[rows_in.clone()].copy_from_slice(&words[rows_in]);
        while rows.available(ready) >= chunk || (ready == source.h && rows.available(ready) > 0) {
            let n = rows.pack(&drawn, ready, &mut buf);
            assert!(n > 0);
            d.bus().write(&buf[..n]).unwrap();
        }
        assert!(ready < source.h || rows.is_done(), "the last row is in");
    }
    d.finish_load(Ok(())).unwrap();
}

#[test]
fn a_fed_load_sends_the_same_bytes() {
    let source = area(0, 0, 1872, 1404);
    let all = levels(1872 * 1404);
    for mirror in [false, true] {
        let words = pack(&all, 1872, mirror);
        // Whole rows, chunk edges inside rows, a narrow area and the far corner.
        for a in [
            area(0, 0, 1872, 1404),
            area(8, 3, 400, 50),
            area(100, 300, 96, 40),
            area(4, 0, 1868, 2),
            area(1472, 1354, 400, 50),
        ] {
            let flat = Fake::new();
            ready_driver(&flat)
                .mirror_x(mirror)
                .load_from(a, source, &words, || {})
                .unwrap();
            // One row, a few and many at a time, whole chunks and short ones.
            for (step, chunk) in [(1, CHUNK), (7, CHUNK), (300, 1000), (1404, 64)] {
                let via = Fake::new();
                fed(&via, mirror, a, source, &words, step, chunk);
                let why = format!("mirror {mirror} area {a:?} step {step} chunk {chunk}");
                assert_eq!(via.pixel_bytes(), flat.pixel_bytes(), "{why}");
                assert_eq!(via.pixel_frames(), 1, "{why}");
                assert_eq!(via.memory(), flat.memory(), "{why}");
                assert!(via.every_frame_flushed(), "{why}");
            }
        }
    }
}

#[test]
fn a_chunk_waits_for_the_rows_it_holds() {
    let source = area(0, 0, 64, 40);
    let words = pack(&levels(64 * 40), 64, false);
    let fake = Fake::new();
    let mut d = ready_driver(&fake);
    let mut rows = d.begin_load(source, source, words.len()).unwrap();
    // A row is 16 words: 32 bytes.
    assert_eq!(rows.available(0), 0);
    assert_eq!(rows.available(3), 96);
    let mut buf = [0u8; 100];
    assert_eq!(rows.pack(&words, 3, &mut buf), 96);
    assert_eq!(rows.available(3), 0);
    assert_eq!(rows.pack(&words, 3, &mut buf), 0);
    assert!(!rows.is_done());
    assert_eq!(rows.available(40), 37 * 32);
    assert_eq!(rows.pack(&words, 40, &mut buf), 100);
}

#[test]
fn a_fed_load_refuses_what_a_load_refuses_before_sending() {
    let fake = Fake::new();
    let mut d = ready_driver(&fake);
    assert!(matches!(
        d.begin_load(area(8, 8, 8, 2), area(12, 8, 8, 2), 4),
        Err(Error::Area)
    ));
    assert!(matches!(
        d.begin_load(area(8, 8, 8, 2), area(8, 8, 8, 2), 5),
        Err(Error::Area)
    ));
    assert!(fake.words().is_empty());
    assert_eq!(fake.pixel_frames(), 0);
}

#[test]
fn a_fed_load_that_fails_closes_its_frame_and_ends_nothing() {
    let fake = Fake::new();
    let mut d = ready_driver(&fake);
    let a = area(0, 0, 8, 2);
    let mut rows = d.begin_load(a, a, 4).unwrap();
    let mut buf = [0u8; 4];
    assert_eq!(rows.pack(&[1, 2, 3, 4], 2, &mut buf), 4);
    d.bus().write(&buf).unwrap();
    assert!(matches!(
        d.finish_load(Err(Error::NotReady)),
        Err(Error::NotReady)
    ));
    assert!(fake.every_frame_flushed());
    assert!(!fake.pairs().contains(&(0x6000, 0x0022)), "no load end");
    // The next load starts clean.
    d.load(a, &[1, 2, 3, 4], || {}).unwrap();
    assert!(fake.pairs().contains(&(0x6000, 0x0022)));
}
