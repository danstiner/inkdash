//! SHT4x temperature and humidity sensor over I²C.

#![no_std]
#![forbid(unsafe_code)]
#[cfg(test)]
extern crate std;

pub mod schedule;

use embedded_hal::delay::DelayNs;
use embedded_hal::i2c::I2c;

/// A failed read: the bus, or a checksum that does not match.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error<E> {
    Bus(E),
    Checksum,
}

const ADDRESS: u8 = 0x44;
/// Measure with high repeatability, no heater.
const MEASURE_HIGH: u8 = 0xFD;

/// The wait between `start` and `finish`: command 0xFD (high repeatability) takes at most
/// 8.3 ms by the datasheet, so 10 ms always covers it.
pub const MEASURE_MS: u32 = 10;

/// Requests a measurement, waits for it, and converts the temperature word. It blocks for the
/// measurement, so it is for bring-up only; a loop uses `start` and `finish`.
pub fn celsius<B: I2c, D: DelayNs>(bus: &mut B, delay: &mut D) -> Result<f32, Error<B::Error>> {
    start(bus)?;
    delay.delay_ms(MEASURE_MS);
    finish(bus)
}

/// Requests a measurement. The bus is free for other devices until `finish`.
pub fn start<B: I2c>(bus: &mut B) -> Result<(), Error<B::Error>> {
    bus.write(ADDRESS, &[MEASURE_HIGH]).map_err(Error::Bus)
}

/// Reads the result; call it `MEASURE_MS` or more after `start`.
pub fn finish<B: I2c>(bus: &mut B) -> Result<f32, Error<B::Error>> {
    let mut b = [0u8; 6];
    bus.read(ADDRESS, &mut b).map_err(Error::Bus)?;
    if crc8(&b[0..2]) != b[2] || crc8(&b[3..5]) != b[5] {
        return Err(Error::Checksum);
    }
    let raw = u16::from_be_bytes([b[0], b[1]]);
    Ok(-45.0 + 175.0 * f32::from(raw) / 65535.0)
}

/// CRC-8, polynomial 0x31, initial value 0xFF, as the SHT4x uses for each word.
fn crc8(data: &[u8]) -> u8 {
    let mut crc = 0xFF;
    for &byte in data {
        crc ^= byte;
        for _ in 0..8 {
            crc = if crc & 0x80 != 0 {
                (crc << 1) ^ 0x31
            } else {
                crc << 1
            };
        }
    }
    crc
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use core::cell::RefCell;
    use embedded_hal::i2c::{
        Error as I2cError, ErrorKind, ErrorType, NoAcknowledgeSource, Operation,
    };
    use std::vec::Vec;

    #[derive(Debug, PartialEq, Eq)]
    pub(crate) struct Nack;

    impl I2cError for Nack {
        fn kind(&self) -> ErrorKind {
            ErrorKind::NoAcknowledge(NoAcknowledgeSource::Address)
        }
    }

    #[derive(Debug, PartialEq, Eq)]
    enum Event {
        Write(Vec<u8>),
        Read(usize),
        /// Nanoseconds waited.
        Wait(u64),
    }

    /// Answers at 0x44 with `reply` once a measurement is requested.
    struct FakeBus<'a> {
        reply: [u8; 6],
        log: &'a RefCell<Vec<Event>>,
    }

    impl ErrorType for FakeBus<'_> {
        type Error = Nack;
    }

    impl I2c for FakeBus<'_> {
        fn transaction(
            &mut self,
            address: u8,
            operations: &mut [Operation<'_>],
        ) -> Result<(), Nack> {
            if address != 0x44 {
                return Err(Nack);
            }
            for operation in operations {
                match operation {
                    Operation::Write(bytes) => {
                        let bytes: &[u8] = bytes;
                        self.log.borrow_mut().push(Event::Write(bytes.to_vec()));
                    }
                    Operation::Read(buf) => {
                        buf.copy_from_slice(&self.reply[..buf.len()]);
                        self.log.borrow_mut().push(Event::Read(buf.len()));
                    }
                }
            }
            Ok(())
        }
    }

    struct FakeDelay<'a> {
        log: &'a RefCell<Vec<Event>>,
    }

    impl DelayNs for FakeDelay<'_> {
        fn delay_ns(&mut self, ns: u32) {
            self.log.borrow_mut().push(Event::Wait(u64::from(ns)));
        }

        fn delay_ms(&mut self, ms: u32) {
            self.log
                .borrow_mut()
                .push(Event::Wait(u64::from(ms) * 1_000_000));
        }
    }

    /// Two words, each followed by its checksum.
    fn frame(first: u16, second: u16) -> [u8; 6] {
        let (a, b) = (first.to_be_bytes(), second.to_be_bytes());
        [a[0], a[1], crc8(&a), b[0], b[1], crc8(&b)]
    }

    #[test]
    fn a_reading_becomes_celsius() {
        assert_eq!(crc8(&[0xBE, 0xEF]), 0x92);
        let log = RefCell::new(Vec::new());
        let mut bus = FakeBus {
            reply: frame(0x6666, 0x0000),
            log: &log,
        };
        let mut delay = FakeDelay { log: &log };
        let t = celsius(&mut bus, &mut delay).unwrap();
        assert!((t - 25.0).abs() < 0.01, "{t}");
    }

    #[test]
    fn a_bad_checksum_is_an_error() {
        let log = RefCell::new(Vec::new());
        let good = frame(0x6666, 0x0000);
        let mut first_word = good;
        first_word[2] ^= 1;
        let mut second_word = good;
        second_word[5] ^= 1;
        for reply in [first_word, second_word] {
            let mut bus = FakeBus { reply, log: &log };
            let mut delay = FakeDelay { log: &log };
            assert_eq!(celsius(&mut bus, &mut delay), Err(Error::Checksum));
        }
    }

    #[test]
    fn the_measurement_is_given_10_ms() {
        let log = RefCell::new(Vec::new());
        let mut bus = FakeBus {
            reply: frame(0x6666, 0x0000),
            log: &log,
        };
        let mut delay = FakeDelay { log: &log };
        celsius(&mut bus, &mut delay).unwrap();
        assert_eq!(
            *log.borrow(),
            [
                Event::Write(std::vec![0xFD]),
                Event::Wait(10_000_000),
                Event::Read(6)
            ]
        );
    }
}
