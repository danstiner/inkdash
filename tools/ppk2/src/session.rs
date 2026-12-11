//! The command sequence, over any byte port.

use crate::protocol::{Calibration, Decoder, cmd, metadata_text, regulator_command};
use anyhow::{Result, bail};
use std::io::{ErrorKind, Read, Write};

/// Which role the PPK2 plays for the board.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// It supplies the voltage, standing in for the battery.
    Source,
    /// It measures in series with a supply it does not provide.
    Ammeter,
}

/// A PPK2 on a port. `P` is a serial port, or a fake in tests.
pub struct Ppk2<P: Read + Write> {
    port: P,
    cal: Calibration,
    vdd_mv: u16,
}

impl<P: Read + Write> Ppk2<P> {
    /// Reads the calibration. The port should have a read timeout.
    pub fn open(mut port: P, vdd_mv: u16) -> Result<Self> {
        regulator_command(vdd_mv)?;
        port.write_all(&[cmd::GET_META_DATA])?;
        let mut buf = Vec::new();
        let mut chunk = [0u8; 256];
        let text = loop {
            match port.read(&mut chunk) {
                Ok(0) => bail!("the port closed before the metadata ended"),
                Ok(n) => buf.extend_from_slice(&chunk[..n]),
                Err(e) if e.kind() == ErrorKind::TimedOut => {
                    bail!("no complete metadata from the device (is this the PPK2's data port?)")
                }
                Err(e) => return Err(e.into()),
            }
            if let Some(t) = metadata_text(&buf)? {
                break t;
            }
        };
        Ok(Ppk2 {
            port,
            cal: Calibration::parse(&text)?,
            vdd_mv,
        })
    }

    /// Starts sampling. Source mode sets the voltage and switches the DUT on;
    /// ammeter mode only selects the mode (UNVERIFIED on hardware).
    pub fn start(&mut self, mode: Mode) -> Result<()> {
        match mode {
            Mode::Source => {
                self.port.write_all(&regulator_command(self.vdd_mv)?)?;
                self.port
                    .write_all(&[cmd::SET_POWER_MODE, cmd::MODE_SOURCE])?;
                self.port.write_all(&[cmd::DEVICE_RUNNING_SET, 1])?;
            }
            Mode::Ammeter => self
                .port
                .write_all(&[cmd::SET_POWER_MODE, cmd::MODE_AMPERE])?,
        }
        self.port.write_all(&[cmd::AVERAGE_START])?;
        self.port.flush()?;
        Ok(())
    }

    /// Stops sampling; in source mode also switches the DUT off.
    pub fn stop(&mut self, mode: Mode) -> Result<()> {
        self.port.write_all(&[cmd::AVERAGE_STOP])?;
        if mode == Mode::Source {
            self.port.write_all(&[cmd::DEVICE_RUNNING_SET, 0])?;
        }
        self.port.flush()?;
        Ok(())
    }

    pub fn decoder(&self) -> Decoder {
        Decoder::new(self.cal.clone(), self.vdd_mv)
    }

    /// Reads what is available; a timeout reads as nothing.
    pub fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        match self.port.read(buf) {
            Ok(n) => Ok(n),
            Err(e) if matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::Interrupted) => Ok(0),
            Err(e) => Err(e.into()),
        }
    }

    pub fn into_port(self) -> P {
        self.port
    }
}
