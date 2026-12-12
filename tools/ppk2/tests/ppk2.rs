//! No test opens a serial port: a scripted fake stands in.

use ppk2::protocol::{Calibration, Decoder, Sample, regulator_command, unpack};
use ppk2::record::{Capture, Header, Writer, capture};
use ppk2::report::{Phase, offset_from_rise, parse_phases, report};
use ppk2::session::{Mode, Ppk2};
use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::sync::atomic::AtomicBool;

/// Reads come from a queue of chunks, then time out; writes are kept.
#[derive(Default)]
struct FakePort {
    reads: VecDeque<Vec<u8>>,
    writes: Vec<u8>,
}

impl Read for FakePort {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let Some(mut chunk) = self.reads.pop_front() else {
            return Err(io::ErrorKind::TimedOut.into());
        };
        let n = chunk.len().min(buf.len());
        buf[..n].copy_from_slice(&chunk[..n]);
        if n < chunk.len() {
            self.reads.push_front(chunk.split_off(n));
        }
        Ok(n)
    }
}

impl Write for FakePort {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.writes.extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// One microamp per ADC count in every range: x = count, amps = x * 1e-6.
fn meta() -> Vec<u8> {
    let r = (1.8 / 163_840.0) * 4.0 * 1e6;
    let mut t = String::from("Calibrated: 1\n");
    for i in 0..5 {
        t += &format!("R{i}: {r}\nO{i}: 0\nGS{i}: 0\nGI{i}: 1\nS{i}: 0\nI{i}: 0\nUG{i}: 1\n");
    }
    t += "HW: 1\nEND\n";
    t.into_bytes()
}

fn word(adc: u32, range: u32, logic: u32) -> [u8; 4] {
    (adc | range << 14 | logic << 24).to_le_bytes()
}

fn cal() -> Calibration {
    Calibration::parse(std::str::from_utf8(&meta()).unwrap()).unwrap()
}

#[test]
fn sample_word_fields() {
    assert_eq!(
        unpack(u32::from_le_bytes(word(0x1234, 3, 0xA5))),
        (0x1234, 3, 0xA5)
    );
    // A range above 4 is clamped.
    assert_eq!(unpack(7 << 14).1, 4);
}

#[test]
fn regulator_bytes() {
    assert_eq!(regulator_command(800).unwrap(), [0x0D, 3, 32]);
    assert_eq!(regulator_command(3700).unwrap(), [0x0D, 14, 0x74]);
    assert!(regulator_command(799).is_err());
    assert!(regulator_command(5001).is_err());
}

#[test]
fn calibration_needs_r_and_o() {
    assert!(Calibration::parse("R0: 1\nEND").is_err());
    assert!(Calibration::parse(std::str::from_utf8(&meta()).unwrap()).is_ok());
}

#[test]
fn decoder_converts_and_survives_split_words() {
    let mut bytes = Vec::new();
    bytes.extend(word(100, 0, 0x01));
    bytes.extend(word(2500, 4, 0x80));
    let mut dec = Decoder::new(cal(), 3700);
    let mut got: Vec<Sample> = vec![];
    for b in &bytes {
        dec.feed(std::slice::from_ref(b), |s| got.push(s));
    }
    assert_eq!(got.len(), 2);
    assert!((got[0].microamps - 100.0).abs() < 1e-6);
    assert_eq!(got[0].logic, 0x01);
    assert!((got[1].microamps - 2500.0).abs() < 1e-6);
    assert_eq!(got[1].logic, 0x80);
}

#[test]
fn start_and_stop_send_the_command_sequence() {
    let mut port = FakePort::default();
    port.reads.push_back(meta());
    let mut p = Ppk2::open(port, 3700).unwrap();
    p.start(Mode::Source).unwrap();
    p.stop(Mode::Source).unwrap();
    let w = p.into_port().writes;
    assert_eq!(
        w,
        [
            0x19, // metadata
            0x0D, 14, 0x74, // 3700 mV
            0x11, 2, // source meter
            0x0C, 1,    // DUT power on
            0x06, // start
            0x07, // stop
            0x0C, 0, // DUT power off
        ]
    );
}

#[test]
fn metadata_arrives_in_pieces_and_a_silent_device_fails() {
    let m = meta();
    let mut port = FakePort::default();
    for c in m.chunks(50) {
        port.reads.push_back(c.to_vec());
    }
    assert!(Ppk2::open(port, 3700).is_ok());
    assert!(Ppk2::open(FakePort::default(), 3700).is_err());
}

#[test]
fn capture_stops_after_the_time_and_averages() {
    let mut port = FakePort::default();
    port.reads.push_back(meta());
    // 200 samples: 100 at 10 uA then 100 at 30 uA, in uneven chunks.
    let mut bytes = Vec::new();
    for i in 0..200 {
        bytes.extend(word(if i < 100 { 10 } else { 30 }, 0, 0));
    }
    for c in bytes.chunks(333) {
        port.reads.push_back(c.to_vec());
    }
    let mut p = Ppk2::open(port, 3700).unwrap();
    let mut w = Writer::new(Vec::new(), 10, 3700).unwrap();
    // 0.001 s is 100 samples: the second half is ignored.
    let n = capture(&mut p, &mut w, Some(0.001), &AtomicBool::new(false)).unwrap();
    assert_eq!(n, 10);
    let cap = Capture::read(&w.finish().unwrap()[..]).unwrap();
    assert_eq!(
        cap.header,
        Header {
            rate_hz: 10_000,
            voltage_mv: 3700
        }
    );
    assert!(cap.microamps.iter().all(|&x| (x - 10.0).abs() < 1e-4));
}

#[test]
fn capture_gives_up_on_a_silent_device() {
    let mut port = FakePort::default();
    port.reads.push_back(meta());
    let mut p = Ppk2::open(port, 3700).unwrap();
    let mut w = Writer::new(Vec::new(), 10, 3700).unwrap();
    assert!(capture(&mut p, &mut w, None, &AtomicBool::new(false)).is_err());
}

#[test]
fn file_rejects_other_files_and_survives_truncation() {
    assert!(Capture::read(&b"not a capture at all"[..]).is_err());
    let mut w = Writer::new(Vec::new(), 10, 4000).unwrap();
    for _ in 0..20 {
        w.push(Sample {
            microamps: 5.0,
            logic: 0,
        })
        .unwrap();
    }
    let mut bytes = w.finish().unwrap();
    bytes.truncate(bytes.len() - 2);
    assert_eq!(Capture::read(&bytes[..]).unwrap().microamps.len(), 1);
}

fn square_wave() -> Capture {
    // 10 kHz: one second at 100 uA, one at 300 uA, 3.7 V.
    let mut microamps = vec![100.0; 10_000];
    microamps.extend(vec![300.0; 10_000]);
    let logic = vec![0; 20_000];
    Capture {
        header: Header {
            rate_hz: 10_000,
            voltage_mv: 3700,
        },
        microamps,
        logic,
    }
}

fn phase(a: f64, b: f64, name: &str) -> Phase {
    Phase {
        start_ms: a,
        end_ms: b,
        name: name.into(),
    }
}

#[test]
fn square_wave_gives_exact_charge_and_energy() {
    let r = report(
        &square_wave(),
        &[phase(0.0, 1000.0, "low"), phase(1000.0, 2000.0, "high")],
        0.0,
        3000.0,
    );
    let (low, high) = (&r.phases[0], &r.phases[1]);
    assert!((low.seconds - 1.0).abs() < 1e-12);
    assert!((low.mean_ua - 100.0).abs() < 1e-9 && (low.peak_ua - 100.0).abs() < 1e-9);
    assert!((low.mas - 0.1).abs() < 1e-12);
    assert!((low.uah - 100.0 / 3600.0).abs() < 1e-12);
    assert!((low.mj - 0.1 * 3.7).abs() < 1e-12);
    assert!((high.mas - 0.3).abs() < 1e-12 && (high.mj - 0.3 * 3.7).abs() < 1e-12);
    assert!((r.total.mean_ua - 200.0).abs() < 1e-9);
    assert!((r.battery_hours.unwrap() - 15_000.0).abs() < 1e-6);
    assert!(!low.clipped && !high.clipped);
}

#[test]
fn offset_shifts_phases_and_clips_at_the_end() {
    let r = report(&square_wave(), &[phase(0.0, 1000.0, "a")], 1500.0, 3000.0);
    // Capture time 1.5 s to 2.5 s: half inside, all at 300 uA.
    assert!((r.phases[0].seconds - 0.5).abs() < 1e-12);
    assert!((r.phases[0].mean_ua - 300.0).abs() < 1e-9);
    assert!(r.phases[0].clipped);
}

#[test]
fn rise_marker_gives_the_offset() {
    // The step to 300 uA is at 1000 ms of capture; the device logged it at 250 ms.
    let off = offset_from_rise(&square_wave(), 200.0, 250.0).unwrap();
    assert!((off - 750.0).abs() < 1e-9);
    assert!(offset_from_rise(&square_wave(), 500.0, 0.0).is_err());
}

#[test]
fn phase_file_parsing() {
    let p = parse_phases("# comment\n\n0 100 boot\n100 250.5 draw the page\n").unwrap();
    assert_eq!(
        p,
        vec![
            phase(0.0, 100.0, "boot"),
            phase(100.0, 250.5, "draw the page")
        ]
    );
    assert!(parse_phases("5 3 backwards").is_err());
    assert!(parse_phases("1 2").is_err());
}

#[test]
fn zero_current_has_no_battery_estimate() {
    let cap = Capture {
        header: Header {
            rate_hz: 10,
            voltage_mv: 3700,
        },
        microamps: vec![0.0; 10],
        logic: vec![0; 10],
    };
    assert!(report(&cap, &[], 0.0, 3000.0).battery_hours.is_none());
}

#[test]
fn ammeter_mode_leaves_the_supply_alone() {
    let mut port = FakePort::default();
    port.reads.push_back(meta());
    let mut p = Ppk2::open(port, 3700).unwrap();
    p.start(Mode::Ammeter).unwrap();
    p.stop(Mode::Ammeter).unwrap();
    assert_eq!(p.into_port().writes, [0x19, 0x11, 1, 0x06, 0x07]);
}
