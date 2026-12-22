//! GT911 capacitive touch controller over I²C.

#![no_std]
#![forbid(unsafe_code)]
#[cfg(test)]
extern crate std;

use embedded_hal::i2c::I2c;

/// What one read of the touch controller found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Report {
    /// No new report since the last read.
    Nothing,
    /// Fingers on the panel; `x` and `y` are the first finger's position.
    Touching { fingers: u8, x: u16, y: u16 },
    /// The fingers have lifted.
    Lifted,
}

/// How the controller drives its INT line when a report is ready.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trigger {
    Rising,
    Falling,
    LowLevel,
    HighLevel,
}

/// A GT911 found on the bus, at `address` (0x5d or 0x14).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gt911 {
    pub address: u8,
}

/// What `find` can fail on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error<E> {
    /// The bus failed, or nothing answered.
    Bus(E),
    /// Something answered, but its product ID is not a GT911's; these are the bytes it gave.
    NotGt911([u8; 4]),
}

impl<E: core::fmt::Debug> core::fmt::Display for Error<E> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Error::Bus(e) => write!(f, "touch bus error: {e:?}"),
            Error::NotGt911(id) => write!(f, "product ID {id:?} is not a GT911's"),
        }
    }
}

impl<E: core::fmt::Debug> core::error::Error for Error<E> {}

impl<E> From<E> for Error<E> {
    fn from(e: E) -> Self {
        Error::Bus(e)
    }
}

const ID: u16 = 0x8140;
/// The product ID register reads ASCII "911", then a zero byte.
const PRODUCT_ID: [u8; 4] = *b"911\0";
const MODE: u16 = 0x804D;
const REPORT_RATE: u16 = 0x8056;
const POINT: u16 = 0x8150;
const STATUS: u16 = 0x814E;

impl Gt911 {
    /// Looks for the controller at 0x5d, then at 0x14, and checks its product ID.
    /// A device with another ID is not taken for a GT911: the other address is tried, and
    /// `NotGt911` carries the first foreign ID read when neither address has one.
    pub fn find<B: I2c>(bus: &mut B) -> Result<Gt911, Error<B::Error>> {
        let mut foreign = None;
        let mut last = None;
        for address in [0x5d, 0x14] {
            let mut id = [0u8; 4];
            match read(bus, address, ID, &mut id) {
                Ok(()) if id == PRODUCT_ID => return Ok(Gt911 { address }),
                Ok(()) => foreign = foreign.or(Some(id)),
                Err(e) => last = Some(e),
            }
        }
        match (foreign, last) {
            (Some(id), _) => Err(Error::NotGt911(id)),
            (None, Some(e)) => Err(Error::Bus(e)),
            (None, None) => unreachable!("both addresses were tried"),
        }
    }

    /// Bit 7 of the status says a new report is ready; its low bits count the fingers.
    /// A report with no fingers is the lift. Either way the status is then cleared.
    pub fn poll<B: I2c>(&self, bus: &mut B) -> Result<Report, B::Error> {
        let mut status = [0u8];
        read(bus, self.address, STATUS, &mut status)?;
        if status[0] & 0x80 == 0 {
            return Ok(Report::Nothing);
        }
        let fingers = status[0] & 0x0f;
        let mut point = [0u8; 4];
        if fingers > 0 {
            read(bus, self.address, POINT, &mut point)?;
        }
        clear_status(bus, self.address)?;
        Ok(if fingers > 0 {
            Report::Touching {
                fingers,
                x: u16::from_le_bytes([point[0], point[1]]),
                y: u16::from_le_bytes([point[2], point[3]]),
            }
        } else {
            Report::Lifted
        })
    }

    /// The INT trigger mode from the controller's configuration (register 0x804D, bits 1:0).
    pub fn trigger<B: I2c>(&self, bus: &mut B) -> Result<Trigger, B::Error> {
        let mut mode = [0u8];
        read(bus, self.address, MODE, &mut mode)?;
        Ok(match mode[0] & 0b11 {
            0 => Trigger::Rising,
            1 => Trigger::Falling,
            2 => Trigger::LowLevel,
            _ => Trigger::HighLevel,
        })
    }

    /// The report interval in milliseconds.
    pub fn report_ms<B: I2c>(&self, bus: &mut B) -> Result<u8, B::Error> {
        let mut rate = [0u8];
        read(bus, self.address, REPORT_RATE, &mut rate)?;
        Ok(5 + (rate[0] & 0x0f))
    }
}

fn read<B: I2c>(bus: &mut B, address: u8, reg: u16, out: &mut [u8]) -> Result<(), B::Error> {
    bus.write_read(address, &reg.to_be_bytes(), out)
}

fn clear_status<B: I2c>(bus: &mut B, address: u8) -> Result<(), B::Error> {
    let [hi, lo] = STATUS.to_be_bytes();
    bus.write(address, &[hi, lo, 0])
}

#[cfg(test)]
mod tests {
    use super::*;
    use embedded_hal::i2c::{
        Error as I2cError, ErrorKind, ErrorType, NoAcknowledgeSource, Operation,
    };
    use std::collections::BTreeMap;
    use std::vec::Vec;

    #[derive(Debug, PartialEq, Eq)]
    struct Nack;

    impl I2cError for Nack {
        fn kind(&self) -> ErrorKind {
            ErrorKind::NoAcknowledge(NoAcknowledgeSource::Address)
        }
    }

    /// One bus access. A `Set` with no data only points the controller at `reg`.
    #[derive(Debug, PartialEq, Eq)]
    enum Access {
        Set { reg: u16, data: Vec<u8> },
        Get { reg: u16, len: usize },
    }

    fn get(reg: u16, len: usize) -> Access {
        Access::Get { reg, len }
    }

    fn set(reg: u16, data: &[u8]) -> Access {
        Access::Set {
            reg,
            data: data.to_vec(),
        }
    }

    /// A register map that answers only at `addr`, and logs every access.
    struct FakeBus {
        addr: u8,
        mem: BTreeMap<u16, u8>,
        pointer: u16,
        log: Vec<Access>,
    }

    impl FakeBus {
        fn at(addr: u8) -> Self {
            FakeBus {
                addr,
                mem: BTreeMap::new(),
                pointer: 0,
                log: Vec::new(),
            }
        }

        fn with(mut self, reg: u16, bytes: &[u8]) -> Self {
            for (i, b) in bytes.iter().enumerate() {
                self.mem.insert(reg + i as u16, *b);
            }
            self
        }

        fn byte(&self, reg: u16) -> u8 {
            self.mem.get(&reg).copied().unwrap_or(0)
        }
    }

    impl ErrorType for FakeBus {
        type Error = Nack;
    }

    impl I2c for FakeBus {
        fn transaction(
            &mut self,
            address: u8,
            operations: &mut [Operation<'_>],
        ) -> Result<(), Nack> {
            if address != self.addr {
                return Err(Nack);
            }
            for operation in operations {
                match operation {
                    Operation::Write(bytes) => {
                        let bytes: &[u8] = bytes;
                        self.pointer = u16::from_be_bytes([bytes[0], bytes[1]]);
                        let data = bytes[2..].to_vec();
                        for (i, b) in data.iter().enumerate() {
                            self.mem.insert(self.pointer + i as u16, *b);
                        }
                        self.log.push(Access::Set {
                            reg: self.pointer,
                            data,
                        });
                    }
                    Operation::Read(buf) => {
                        for (i, slot) in buf.iter_mut().enumerate() {
                            *slot = self.byte(self.pointer + i as u16);
                        }
                        self.log.push(Access::Get {
                            reg: self.pointer,
                            len: buf.len(),
                        });
                    }
                }
            }
            Ok(())
        }
    }

    #[test]
    fn no_new_report_reads_one_register() {
        let mut bus = FakeBus::at(0x5d).with(0x814E, &[0x00]);
        let gt = Gt911 { address: 0x5d };
        assert_eq!(gt.poll(&mut bus), Ok(Report::Nothing));
        assert_eq!(bus.log, [set(0x814E, &[]), get(0x814E, 1)]);
    }

    #[test]
    fn fingers_are_read_and_counted_and_the_report_cleared() {
        let mut bus = FakeBus::at(0x5d)
            .with(0x814E, &[0x81])
            .with(0x8150, &[0x34, 0x12, 0x78, 0x56]);
        let gt = Gt911 { address: 0x5d };
        assert_eq!(
            gt.poll(&mut bus),
            Ok(Report::Touching {
                fingers: 1,
                x: 0x1234,
                y: 0x5678
            })
        );
        assert_eq!(
            bus.log,
            [
                set(0x814E, &[]),
                get(0x814E, 1),
                set(0x8150, &[]),
                get(0x8150, 4),
                set(0x814E, &[0]),
            ]
        );
        assert_eq!(bus.byte(0x814E), 0);

        let mut bus = FakeBus::at(0x5d)
            .with(0x814E, &[0x82])
            .with(0x8150, &[1, 0, 2, 0]);
        assert_eq!(
            gt.poll(&mut bus),
            Ok(Report::Touching {
                fingers: 2,
                x: 1,
                y: 2
            }),
            "two fingers"
        );
        assert_eq!(bus.byte(0x814E), 0, "two fingers");
    }

    #[test]
    fn a_new_report_with_no_fingers_is_a_lift() {
        let mut bus = FakeBus::at(0x5d).with(0x814E, &[0x80]);
        let gt = Gt911 { address: 0x5d };
        assert_eq!(gt.poll(&mut bus), Ok(Report::Lifted));
        assert!(!bus.log.contains(&get(0x8150, 4)));
        assert_eq!(bus.byte(0x814E), 0);
    }

    #[test]
    fn the_controller_is_found_at_either_address() {
        let mut at_5d = FakeBus::at(0x5d).with(0x8140, b"911\0");
        assert_eq!(Gt911::find(&mut at_5d), Ok(Gt911 { address: 0x5d }));

        let mut at_14 = FakeBus::at(0x14).with(0x8140, b"911\0");
        assert_eq!(Gt911::find(&mut at_14), Ok(Gt911 { address: 0x14 }));
    }

    #[test]
    fn a_wrong_id_is_refused_at_either_address_and_the_error_names_the_bytes() {
        for addr in [0x5d, 0x14] {
            let mut bus = FakeBus::at(addr).with(0x8140, b"912\0");
            assert_eq!(
                Gt911::find(&mut bus),
                Err(Error::NotGt911(*b"912\0")),
                "address {addr:#x}"
            );
        }
        let mut blank = FakeBus::at(0x5d);
        assert_eq!(
            Gt911::find(&mut blank),
            Err(Error::NotGt911([0; 4])),
            "a chip that reads zeros"
        );
    }

    #[test]
    fn a_foreign_device_at_5d_does_not_hide_a_gt911_at_14() {
        struct Two(FakeBus, FakeBus);
        impl ErrorType for Two {
            type Error = Nack;
        }
        impl I2c for Two {
            fn transaction(&mut self, a: u8, ops: &mut [Operation<'_>]) -> Result<(), Nack> {
                if a == 0x5d {
                    self.0.transaction(a, ops)
                } else {
                    self.1.transaction(a, ops)
                }
            }
        }
        let mut bus = Two(
            FakeBus::at(0x5d).with(0x8140, b"abcd"),
            FakeBus::at(0x14).with(0x8140, b"911\0"),
        );
        assert_eq!(Gt911::find(&mut bus), Ok(Gt911 { address: 0x14 }));
    }

    #[test]
    fn a_foreign_device_at_5d_and_nothing_at_14_reports_the_bytes_from_5d() {
        let mut bus = FakeBus::at(0x5d).with(0x8140, b"abcd");
        assert_eq!(Gt911::find(&mut bus), Err(Error::NotGt911(*b"abcd")));
    }

    #[test]
    fn the_error_text_names_the_bytes() {
        use std::string::ToString;
        assert_eq!(
            Error::<Nack>::NotGt911(*b"912\0").to_string(),
            "product ID [57, 49, 50, 0] is not a GT911's"
        );
    }

    #[test]
    fn nothing_on_the_bus_is_a_bus_error() {
        let mut bus = FakeBus::at(0x30);
        assert_eq!(Gt911::find(&mut bus), Err(Error::Bus(Nack)));
    }

    #[test]
    fn the_report_rate_is_read() {
        let mut bus = FakeBus::at(0x5d).with(0x8056, &[0x03]);
        let gt = Gt911 { address: 0x5d };
        assert_eq!(gt.report_ms(&mut bus), Ok(8));
        assert_eq!(bus.log.last(), Some(&get(0x8056, 1)));
    }

    #[test]
    fn the_trigger_mode_is_the_low_two_bits() {
        let gt = Gt911 { address: 0x5d };
        for (byte, want) in [
            (0x00, Trigger::Rising),
            (0xa1, Trigger::Falling),
            (0x02, Trigger::LowLevel),
            (0xfb, Trigger::HighLevel),
        ] {
            let mut bus = FakeBus::at(0x5d).with(0x804D, &[byte]);
            assert_eq!(gt.trigger(&mut bus), Ok(want));
            assert_eq!(bus.log.last(), Some(&get(0x804D, 1)));
        }
    }
}
