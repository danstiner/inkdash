//! IT8951 e-paper controller over SPI: one word at a time, each after the ready line.

#![no_std]
#![forbid(unsafe_code)]

use embedded_hal::delay::DelayNs;
use embedded_hal::digital::{Error as _, ErrorKind, InputPin, OutputPin};
use embedded_hal::spi::SpiBus;

const PREAMBLE_COMMAND: u16 = 0x6000;
const PREAMBLE_DATA: u16 = 0x0000;
const PREAMBLE_READ: u16 = 0x1000;

const CMD_RUN: u16 = 0x0001;
const CMD_SLEEP: u16 = 0x0003;
const CMD_WRITE_REG: u16 = 0x0011;
const CMD_VCOM: u16 = 0x0039;
const CMD_TEMPERATURE: u16 = 0x0040;
const CMD_DEVICE_INFO: u16 = 0x0302;

/// I80CPCR: packed pixel writes.
const REG_PACKED_WRITES: u16 = 0x0004;

const READY_TIMEOUT_NS: u64 = 5_000_000_000;
const SHORT_WAIT_NS: u64 = 5_000_000;
const SHORT_STEP_US: u32 = 10;

#[derive(Debug)]
pub enum Error<S> {
    Spi(S),
    Pin(ErrorKind),
    /// The ready line stayed low for 5 s.
    NotReady,
}

impl<S: core::fmt::Debug> core::fmt::Display for Error<S> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Error::Spi(e) => write!(f, "IT8951 SPI error: {e:?}"),
            Error::Pin(kind) => write!(f, "IT8951 pin error: {kind:?}"),
            Error::NotReady => f.write_str("IT8951 not ready after 5 s"),
        }
    }
}

impl<S: core::fmt::Debug> core::error::Error for Error<S> {}

/// Text from the device info block: its non-zero ASCII bytes, up to 16.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Text {
    bytes: [u8; 16],
    len: usize,
}

impl Text {
    fn from_words(words: &[u16]) -> Self {
        let mut text = Text {
            bytes: [0; 16],
            len: 0,
        };
        for byte in words.iter().flat_map(|w| w.to_be_bytes()) {
            if byte != 0 && byte.is_ascii() && text.len < text.bytes.len() {
                text.bytes[text.len] = byte;
                text.len += 1;
            }
        }
        text
    }

    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap_or("")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Info {
    pub width: u16,
    pub height: u16,
    /// Address of the controller's image buffer.
    pub image_buffer: u32,
    pub firmware: Text,
    pub waveform: Text,
}

pub struct It8951<SPI, CS, RDY, RST, D> {
    spi: SPI,
    cs: CS,
    rdy: RDY,
    rst: RST,
    delay: D,
}

impl<SPI, CS, RDY, RST, D> It8951<SPI, CS, RDY, RST, D>
where
    SPI: SpiBus,
    CS: OutputPin,
    RDY: InputPin,
    RST: OutputPin,
    D: DelayNs,
{
    pub fn new(spi: SPI, cs: CS, rdy: RDY, rst: RST, delay: D) -> Self {
        It8951 {
            spi,
            cs,
            rdy,
            rst,
            delay,
        }
    }

    /// Waits for the ready line: short steps for the first 5 ms, then 1 ms steps.
    fn wait_ready(&mut self) -> Result<(), Error<SPI::Error>> {
        let mut waited_ns = 0u64;
        while !self.rdy.is_high().map_err(|e| Error::Pin(e.kind()))? {
            if waited_ns >= READY_TIMEOUT_NS {
                return Err(Error::NotReady);
            }
            if waited_ns < SHORT_WAIT_NS {
                self.delay.delay_us(SHORT_STEP_US);
                waited_ns += u64::from(SHORT_STEP_US) * 1_000;
            } else {
                self.delay.delay_ms(1);
                waited_ns += 1_000_000;
            }
        }
        Ok(())
    }

    fn select(&mut self) -> Result<(), Error<SPI::Error>> {
        self.cs.set_low().map_err(|e| Error::Pin(e.kind()))
    }

    fn deselect(&mut self) -> Result<(), Error<SPI::Error>> {
        self.cs.set_high().map_err(|e| Error::Pin(e.kind()))
    }

    /// One preamble and word in their own chip-select frame, once ready.
    fn word(&mut self, preamble: u16, word: u16) -> Result<(), Error<SPI::Error>> {
        self.wait_ready()?;
        self.select()?;
        let (p, w) = (preamble.to_be_bytes(), word.to_be_bytes());
        let sent = self
            .spi
            .write(&[p[0], p[1], w[0], w[1]])
            .map_err(Error::Spi);
        let flushed = self.spi.flush().map_err(Error::Spi);
        self.deselect()?;
        sent.and(flushed)
    }

    fn command(&mut self, command: u16, args: &[u16]) -> Result<(), Error<SPI::Error>> {
        self.word(PREAMBLE_COMMAND, command)?;
        for arg in args {
            self.word(PREAMBLE_DATA, *arg)?;
        }
        Ok(())
    }

    /// Reads `out.len()` words in one frame: preamble, then the dummy word, then the data.
    fn read(&mut self, out: &mut [u16]) -> Result<(), Error<SPI::Error>> {
        self.wait_ready()?;
        self.select()?;
        let read = self.read_frame(out);
        let flushed = self.spi.flush().map_err(Error::Spi);
        self.deselect()?;
        read.and(flushed)
    }

    fn read_frame(&mut self, out: &mut [u16]) -> Result<(), Error<SPI::Error>> {
        self.spi
            .write(&PREAMBLE_READ.to_be_bytes())
            .map_err(Error::Spi)?;
        self.wait_ready()?;
        let mut word = [0u8; 2];
        self.spi.read(&mut word).map_err(Error::Spi)?;
        self.wait_ready()?;
        for slot in out {
            self.spi.read(&mut word).map_err(Error::Spi)?;
            *slot = u16::from_be_bytes(word);
        }
        Ok(())
    }

    fn write_register(&mut self, register: u16, value: u16) -> Result<(), Error<SPI::Error>> {
        self.command(CMD_WRITE_REG, &[register, value])
    }

    /// Resets the controller, runs it, sets VCOM and the temperature, reads its
    /// device info and turns on packed pixel writes.
    pub fn init(&mut self, vcom_mv: u16, celsius: u16) -> Result<Info, Error<SPI::Error>> {
        self.deselect()?;
        self.rst.set_low().map_err(|e| Error::Pin(e.kind()))?;
        self.delay.delay_ms(20);
        self.rst.set_high().map_err(|e| Error::Pin(e.kind()))?;
        self.delay.delay_ms(200);
        self.run()?;
        self.command(CMD_VCOM, &[2, vcom_mv])?;
        // Without a declared temperature the waveforms come from the wrong table.
        self.set_temperature(celsius)?;
        self.command(CMD_DEVICE_INFO, &[])?;
        let mut raw = [0u16; 20];
        self.read(&mut raw)?;
        self.write_register(REG_PACKED_WRITES, 1)?;
        Ok(Info {
            width: raw[0],
            height: raw[1],
            image_buffer: u32::from(raw[2]) | u32::from(raw[3]) << 16,
            firmware: Text::from_words(&raw[4..12]),
            waveform: Text::from_words(&raw[12..20]),
        })
    }

    /// Declares the panel temperature, which picks the waveform table.
    pub fn set_temperature(&mut self, celsius: u16) -> Result<(), Error<SPI::Error>> {
        self.command(CMD_TEMPERATURE, &[1, celsius])
    }

    /// Wakes the controller: run mode.
    pub fn run(&mut self) -> Result<(), Error<SPI::Error>> {
        self.command(CMD_RUN, &[])
    }

    /// Sleep: the image memory is kept, the clocks stop.
    pub fn sleep(&mut self) -> Result<(), Error<SPI::Error>> {
        self.command(CMD_SLEEP, &[])
    }
}
