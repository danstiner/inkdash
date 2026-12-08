mod fake;

use fake::{Event, Fake};
use it8951::{Error, It8951};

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
