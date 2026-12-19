//! SY6974B battery charger over I²C.

#![no_std]
#![forbid(unsafe_code)]
#[cfg(test)]
extern crate std;

use core::fmt;

use embedded_hal::i2c::I2c;

/// The charger's I²C address.
const ADDRESS: u8 = 0x6B;
/// System status: the charge state in bits 4:3, input power good in bit 2.
const STATUS: u8 = 0x08;
/// The part number in bits 6:3.
const PART: u8 = 0x0B;
/// What the part number reads on a SY6974B.
pub const PART_NUMBER: u8 = 0x8;

/// What the charger says about itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Status {
    pub charge: Charge,
    /// Whether the input supply is good, which is to say, whether something is plugged in.
    pub power_good: bool,
}

/// The charger's CHRG_STAT field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Charge {
    NotCharging,
    PreCharge,
    FastCharge,
    Done,
}

impl fmt::Display for Charge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Charge::NotCharging => "not charging",
            Charge::PreCharge => "charging (pre-charge)",
            Charge::FastCharge => "charging (fast)",
            Charge::Done => "charge done",
        })
    }
}

impl Status {
    /// Decodes the system status register.
    pub fn decode(register: u8) -> Self {
        Status {
            charge: match (register >> 3) & 0b11 {
                0 => Charge::NotCharging,
                1 => Charge::PreCharge,
                2 => Charge::FastCharge,
                _ => Charge::Done,
            },
            power_good: register & 0b100 != 0,
        }
    }
}

/// Reads the charger's status. Reads only: the charger keeps its power-on settings.
pub fn read_status<B: I2c>(bus: &mut B) -> Result<Status, B::Error> {
    Ok(Status::decode(read(bus, STATUS)?))
}

/// Reads the charger's part number, which is `PART_NUMBER` on the part the board has.
pub fn read_part<B: I2c>(bus: &mut B) -> Result<u8, B::Error> {
    Ok((read(bus, PART)? >> 3) & 0b1111)
}

fn read<B: I2c>(bus: &mut B, register: u8) -> Result<u8, B::Error> {
    let mut value = [0];
    bus.write_read(ADDRESS, &[register], &mut value)?;
    Ok(value[0])
}

#[cfg(test)]
mod tests {
    use super::*;
    use embedded_hal::i2c::{ErrorKind, ErrorType, Operation};

    #[test]
    fn it_decodes_every_charge_state() {
        let charges = [
            Charge::NotCharging,
            Charge::PreCharge,
            Charge::FastCharge,
            Charge::Done,
        ];
        for (field, charge) in charges.into_iter().enumerate() {
            let register = (field as u8) << 3;
            let off = Status::decode(register);
            let on = Status::decode(register | 0b100);
            assert_eq!(
                off,
                Status {
                    charge,
                    power_good: false
                }
            );
            assert_eq!(
                on,
                Status {
                    charge,
                    power_good: true
                }
            );
        }
    }

    #[test]
    fn it_ignores_the_other_status_bits() {
        let status = Status::decode(0b1110_0011 | (2 << 3));
        assert_eq!(
            status,
            Status {
                charge: Charge::FastCharge,
                power_good: false
            }
        );
    }

    #[test]
    fn it_names_the_charge_states() {
        assert_eq!(std::format!("{}", Charge::FastCharge), "charging (fast)");
        assert_eq!(std::format!("{}", Charge::Done), "charge done");
    }

    struct Fake {
        registers: [u8; 16],
        fail: bool,
    }

    impl ErrorType for Fake {
        type Error = ErrorKind;
    }

    impl I2c for Fake {
        fn transaction(&mut self, address: u8, ops: &mut [Operation<'_>]) -> Result<(), ErrorKind> {
            assert_eq!(address, 0x6B);
            if self.fail {
                return Err(ErrorKind::Other);
            }
            let mut at = 0;
            for op in ops {
                match op {
                    Operation::Write(bytes) => at = bytes[0] as usize,
                    Operation::Read(into) => into[0] = self.registers[at],
                }
            }
            Ok(())
        }
    }

    #[test]
    fn it_reads_the_status_and_the_part_from_their_registers() {
        let mut registers = [0; 16];
        registers[0x08] = 0b0000_1100;
        registers[0x0B] = 0b0100_0000;
        let mut bus = Fake {
            registers,
            fail: false,
        };
        assert_eq!(
            read_status(&mut bus),
            Ok(Status {
                charge: Charge::PreCharge,
                power_good: true
            })
        );
        assert_eq!(read_part(&mut bus), Ok(PART_NUMBER));
    }

    #[test]
    fn it_passes_a_bus_error_on() {
        let mut bus = Fake {
            registers: [0; 16],
            fail: true,
        };
        assert_eq!(read_status(&mut bus), Err(ErrorKind::Other));
        assert_eq!(read_part(&mut bus), Err(ErrorKind::Other));
    }
}
