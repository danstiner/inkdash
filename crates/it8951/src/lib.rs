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
const CMD_LOAD_AREA: u16 = 0x0021;
const CMD_READ_MEMORY: u16 = 0x0012;
const CMD_READ_MEMORY_START: u16 = 0x0013;
const CMD_READ_MEMORY_END: u16 = 0x0015;
const CMD_WRITE_REG: u16 = 0x0011;
const CMD_LOAD_END: u16 = 0x0022;
const CMD_DISPLAY_AREA: u16 = 0x0034;
const CMD_VCOM: u16 = 0x0039;
const CMD_TEMPERATURE: u16 = 0x0040;
const CMD_DEVICE_INFO: u16 = 0x0302;

/// I80CPCR: packed pixel writes.
const REG_PACKED_WRITES: u16 = 0x0004;

/// LISAR: the image address, low half then high half.
const REG_IMAGE_ADDRESS: u16 = 0x0208;
/// Pixel format word of a load: 4 bits a pixel, no rotation.
const FORMAT_4_BIT: u16 = 2 << 4;
/// Longest run of pixel bytes the firmware sends in one write: its bus's transfer size.
pub const CHUNK: usize = 4092;

/// Longest run of words read back in one burst, until `set_read_burst` says otherwise. Longer
/// bursts save about 4% (one burst over a whole screen against this default). The row callback of
/// `read_area` runs inside the burst, with chip-select held, so a caller that waits in it holds
/// the bus until the burst ends. A caller that must wait (the screen capture) reads in bands, one
/// `read_area` call per band, and waits between the calls.
pub const READ_BURST: usize = 4096;
/// Words copied out of the bus at a time in a read.
const READ_CHUNK: usize = 256;
/// Words in the widest row of the screen (1872 px) as the memory holds it, a byte a pixel,
/// which a read assembles before packing it.
const ROW_WORDS: usize = 936;

const READY_TIMEOUT_NS: u64 = 5_000_000_000;
const SHORT_WAIT_NS: u64 = 5_000_000;
const SHORT_STEP_US: u32 = 10;

/// A bus with a second, faster clock for the pixels of a load. Everything else runs at the
/// bus's own clock.
pub trait LoadClock {
    /// Switches to the load clock when `fast`, back to the bus's own clock when not.
    fn load_clock(&mut self, fast: bool);
}

#[derive(Debug)]
pub enum Error<S> {
    Spi(S),
    Pin(ErrorKind),
    /// The ready line stayed low for 5 s.
    NotReady,
    /// The area is off the 4 px grid or the screen, or its words are not `w / 4 * h`.
    Area,
}

/// Why `read_area` stopped.
#[derive(Debug)]
pub enum ReadError<S, E> {
    /// The controller or the bus failed, or the area was refused.
    Driver(Error<S>),
    /// The caller's row callback failed.
    Row(E),
}

/// Waveform numbers of this panel's firmware.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Init = 0,
    Du = 1,
    Gc16 = 2,
}

/// A rectangle in screen pixels. `x` and `w` are multiples of 4: whole words of a load.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
}

impl<S: core::fmt::Debug> core::fmt::Display for Error<S> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Error::Spi(e) => write!(f, "IT8951 SPI error: {e:?}"),
            Error::Pin(kind) => write!(f, "IT8951 pin error: {kind:?}"),
            Error::NotReady => f.write_str("IT8951 not ready after 5 s"),
            Error::Area => f.write_str("IT8951 area off the grid or the screen"),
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

/// Where a load that is fed stands: which words of the source go next.
///
/// It holds no borrow of the source, so the caller may keep drawing into it: `pack` is given
/// the words each time, and reads only the rows the caller says are final.
pub struct Rows {
    /// Words in a row of the source.
    stride: usize,
    /// A row's first word to send, and how many words of it go.
    first: usize,
    width: usize,
    /// The source row being sent, how many of its words went, and the row after the last one.
    row: usize,
    at: usize,
    end: usize,
}

impl Rows {
    /// Whether every word has been packed.
    pub fn is_done(&self) -> bool {
        self.row >= self.end
    }

    /// How many bytes `pack` could fill now, with the source's first `ready` rows final.
    pub fn available(&self, ready: u16) -> usize {
        let last = usize::from(ready).min(self.end);
        (last.saturating_sub(self.row) * self.width).saturating_sub(self.at) * 2
    }

    /// Fills `buf` with the next words, high byte first, across rows, and returns the bytes
    /// filled: all of `buf` (an even length) unless the rows final so far run out or the load
    /// ends. `words` is the whole source, of which only the first `ready` rows are read.
    pub fn pack(&mut self, words: &[u16], ready: u16, buf: &mut [u8]) -> usize {
        let last = usize::from(ready).min(self.end);
        let room = buf.len() / 2;
        let mut filled = 0;
        while filled < room && self.row < last {
            let from = self.row * self.stride + self.first + self.at;
            let take = (self.width - self.at).min(room - filled);
            let bytes = &mut buf[filled * 2..(filled + take) * 2];
            for (pair, word) in bytes
                .as_chunks_mut::<2>()
                .0
                .iter_mut()
                .zip(&words[from..][..take])
            {
                *pair = word.to_be_bytes();
            }
            filled += take;
            self.at += take;
            if self.at == self.width {
                (self.row, self.at) = (self.row + 1, 0);
            }
        }
        filled * 2
    }
}

pub struct It8951<SPI, CS, RDY, RST, D> {
    spi: SPI,
    cs: CS,
    rdy: RDY,
    rst: RST,
    delay: D,
    mirror_x: bool,
    /// Longest run of words one memory read command asks for.
    read_burst: usize,
    /// Set by `init`; zero before, so every area is off the screen.
    width: u16,
    height: u16,
    image_buffer: u32,
}

impl<SPI, CS, RDY, RST, D> It8951<SPI, CS, RDY, RST, D>
where
    SPI: SpiBus + LoadClock,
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
            mirror_x: false,
            read_burst: READ_BURST,
            width: 0,
            height: 0,
            image_buffer: 0,
        }
    }

    /// The bus: for the pixels of a load the caller feeds, and settings the driver does not
    /// know.
    pub fn bus(&mut self) -> &mut SPI {
        &mut self.spi
    }

    /// For a panel mounted mirrored left to right: an area's x is counted from the other
    /// edge. What a load sends is not reordered, so its words run the controller's way.
    pub fn mirror_x(mut self, on: bool) -> Self {
        self.mirror_x = on;
        self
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
        let mut filled = 0;
        self.read_words(out.len(), |bytes| {
            for pair in bytes.as_chunks::<2>().0 {
                out[filled] = u16::from_be_bytes(*pair);
                filled += 1;
            }
        })
    }

    /// Reads `len` words in one frame, handing their bytes (big-endian pairs) to `sink` in runs
    /// of up to `READ_CHUNK` words.
    fn read_words(&mut self, len: usize, sink: impl FnMut(&[u8])) -> Result<(), Error<SPI::Error>> {
        self.wait_ready()?;
        self.select()?;
        let read = self.read_frame(len, sink);
        let flushed = self.spi.flush().map_err(Error::Spi);
        self.deselect()?;
        read.and(flushed)
    }

    fn read_frame(
        &mut self,
        len: usize,
        mut sink: impl FnMut(&[u8]),
    ) -> Result<(), Error<SPI::Error>> {
        self.spi
            .write(&PREAMBLE_READ.to_be_bytes())
            .map_err(Error::Spi)?;
        self.wait_ready()?;
        self.spi.read(&mut [0u8; 2]).map_err(Error::Spi)?;
        self.wait_ready()?;
        let mut bytes = [0u8; 2 * READ_CHUNK];
        let mut left = len;
        while left > 0 {
            let n = left.min(READ_CHUNK);
            self.spi.read(&mut bytes[..n * 2]).map_err(Error::Spi)?;
            sink(&bytes[..n * 2]);
            left -= n;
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
        self.width = raw[0];
        self.height = raw[1];
        self.image_buffer = u32::from(raw[2]) | u32::from(raw[3]) << 16;
        self.set_image_address()?;
        Ok(Info {
            width: self.width,
            height: self.height,
            image_buffer: self.image_buffer,
            firmware: Text::from_words(&raw[4..12]),
            waveform: Text::from_words(&raw[12..20]),
        })
    }

    /// Points loads at the image buffer.
    fn set_image_address(&mut self) -> Result<(), Error<SPI::Error>> {
        let address = self.image_buffer;
        self.write_register(REG_IMAGE_ADDRESS, address as u16)?;
        self.write_register(REG_IMAGE_ADDRESS + 2, (address >> 16) as u16)
    }

    /// Sets the longest run of words one read command asks for (at least 1). The length goes to
    /// the controller as 32 bits.
    pub fn set_read_burst(&mut self, words: usize) {
        self.read_burst = words.clamp(1, u32::MAX as usize);
    }

    /// Reads the area of the image memory back, at the bus's own clock, one row at a time. `row`
    /// is called once per row of the area, top to bottom, with that row's words in the packing a
    /// load of the area sends: four pixels to a word, left to right in the area. The area must
    /// fit the screen on the 4 px grid, or this is `Error::Area` before anything is sent. If
    /// `row` fails, it is not called again, the burst in progress is read to its end and dropped,
    /// and the read ends with its error. `row` runs with chip-select held: a caller that must
    /// wait reads in bands, one call per band.
    ///
    /// The memory holds a byte a pixel, the level in the high nibble, in rows of the screen's
    /// width in bytes. A word read holds two pixels, the first in its low byte, as a load's word
    /// holds its first pixel in its low nibble. A row of the area is read from its bytes and
    /// packed back to four bits a pixel. The mirror is undone by the same controller-area step a
    /// load uses, and the controller keeps the loaded order within a row: pixels are never
    /// reordered, so the rows of an area just loaded are the loaded words.
    ///
    /// The memory is read as one run of words, a row after another. The words from the area's
    /// first to its last are read in bursts, which may span many rows, and those between its
    /// rows are dropped. Only one row is held, in a buffer of the screen's widest row. Measured on
    /// the board, a whole screen (1,314,144 words) takes about 2.7 s at the default burst and
    /// 2.65 s in one burst, and a 400 x 100 area takes about 180 ms. A read keeps about 2.4 KB
    /// on the stack, for the row buffer and the bytes of one chunk.
    pub fn read_area<E>(
        &mut self,
        area: Area,
        mut row: impl FnMut(&[u16]) -> Result<(), E>,
    ) -> Result<(), ReadError<SPI::Error, E>> {
        let sent = self
            .controller_area(area, None)
            .map_err(ReadError::Driver)?;
        // Counted in words of two pixels, the memory's rows being bytes.
        let stride = usize::from(self.width / 2);
        let width = usize::from(sent.w / 2);
        if width > ROW_WORDS {
            return Err(ReadError::Driver(Error::Area));
        }
        let first = usize::from(sent.y) * usize::from(self.width) + usize::from(sent.x);
        let span = (usize::from(sent.h) - 1) * stride + width;
        let mut at = self.image_buffer + first as u32;
        let mut done = 0;
        let mut cells = [0u16; ROW_WORDS];
        // Where the next word of the span goes: its column in the memory's row.
        let mut col = 0;
        let mut failed = None;
        while done < span {
            let len = (span - done).min(self.read_burst);
            let n = len as u32;
            self.command(
                CMD_READ_MEMORY,
                &[at as u16, (at >> 16) as u16, n as u16, (n >> 16) as u16],
            )
            .map_err(ReadError::Driver)?;
            // From here the burst is ended whatever fails.
            let started = self.command(CMD_READ_MEMORY_START, &[]);
            let read = started.and_then(|()| {
                self.read_words(len, |bytes| {
                    for pair in bytes.as_chunks::<2>().0 {
                        if col < width {
                            cells[col] = u16::from_be_bytes(*pair);
                        }
                        col += 1;
                        if col == width && failed.is_none() {
                            // Each output word comes from two input words at or after its own
                            // index, so the row packs in place.
                            for j in 0..width / 2 {
                                cells[j] = pack_pixels(cells[2 * j], cells[2 * j + 1]);
                            }
                            if let Err(e) = row(&cells[..width / 2]) {
                                failed = Some(e);
                            }
                        }
                        if col == stride {
                            col = 0;
                        }
                    }
                })
            });
            let ended = self.command(CMD_READ_MEMORY_END, &[]);
            read.map_err(ReadError::Driver)?;
            if let Some(e) = failed {
                return Err(ReadError::Row(e));
            }
            ended.map_err(ReadError::Driver)?;
            at += 2 * n;
            done += len;
        }
        Ok(())
    }

    /// Declares the panel temperature, which picks the waveform table.
    pub fn set_temperature(&mut self, celsius: u16) -> Result<(), Error<SPI::Error>> {
        self.command(CMD_TEMPERATURE, &[1, celsius])
    }

    /// Wakes the controller: run mode.
    pub fn run(&mut self) -> Result<(), Error<SPI::Error>> {
        self.command(CMD_RUN, &[])
    }

    /// Sleep: the image memory is kept, the clocks stop. The image address is only proven to
    /// hold across loads, reads, temperature writes and waveforms: write it again after a wake.
    pub fn sleep(&mut self) -> Result<(), Error<SPI::Error>> {
        self.command(CMD_SLEEP, &[])
    }

    /// The area as the controller sees it, or `Error::Area`.
    fn controller_area(&self, a: Area, words: Option<usize>) -> Result<Area, Error<SPI::Error>> {
        let (x, y, w, h) = (
            u32::from(a.x),
            u32::from(a.y),
            u32::from(a.w),
            u32::from(a.h),
        );
        let width = u32::from(self.width);
        let sized = w > 0 && h > 0 && words.is_none_or(|n| n == (w / 4 * h) as usize);
        if !a.x.is_multiple_of(4)
            || !a.w.is_multiple_of(4)
            || x + w > width
            || y + h > u32::from(self.height)
            || !sized
        {
            return Err(Error::Area);
        }
        let x = if self.mirror_x { width - x - w } else { x };
        Ok(Area { x: x as u16, ..a })
    }

    /// Loads the area's levels into the image memory. `words` hold them packed, four pixels to
    /// a word, row after row, and go to the controller as they are: a word's low nibble is the
    /// first of its four columns in the controller's order, which on a mirrored panel runs
    /// right to left. `between` runs after each chunk, inside the chip-select frame.
    pub fn load(
        &mut self,
        area: Area,
        words: &[u16],
        between: impl FnMut(),
    ) -> Result<(), Error<SPI::Error>> {
        self.load_from(area, area, words, between)
    }

    /// Like `load`, but `words` hold `source`, which must contain the area, in the controller's
    /// order. The stride is the source's width, never the device's: a mismatch would shift rows
    /// silently. Chunks fill across rows, so a narrow area costs no extra writes. Every check
    /// runs before any command is sent.
    pub fn load_from(
        &mut self,
        area: Area,
        source: Area,
        words: &[u16],
        mut between: impl FnMut(),
    ) -> Result<(), Error<SPI::Error>> {
        let mut rows = self.begin_load(area, source, words.len())?;
        // The bus takes bytes, so each chunk is copied out of the words.
        let mut buf = [0u8; CHUNK];
        let sent = loop {
            let n = rows.pack(words, source.h, &mut buf);
            if n == 0 {
                break Ok(());
            }
            if let Err(e) = self.spi.write(&buf[..n]).map_err(Error::Spi) {
                break Err(e);
            }
            between();
        };
        self.finish_load(sent)
    }

    /// The first part of a load the caller feeds, for rows that are drawn while it goes: the
    /// checks of `load_from` (`len` is the length of the source's words), the area command,
    /// then the chip-select frame opens at the load clock with the pixels' preamble sent. The
    /// caller then writes what `Rows::pack` fills, a chunk at a time, to `bus`, and ends with
    /// `finish_load` whatever the writes did. If this fails, nothing is left open. Nothing else
    /// may use the controller until `finish_load`.
    pub fn begin_load(
        &mut self,
        area: Area,
        source: Area,
        len: usize,
    ) -> Result<Rows, Error<SPI::Error>> {
        let sent = self.controller_area(area, None)?;
        let from = self.controller_area(source, Some(len))?;
        let (ax, ay) = (u32::from(area.x), u32::from(area.y));
        let inside = ax >= u32::from(source.x)
            && ay >= u32::from(source.y)
            && ax + u32::from(area.w) <= u32::from(source.x) + u32::from(source.w)
            && ay + u32::from(area.h) <= u32::from(source.y) + u32::from(source.h);
        if !inside {
            return Err(Error::Area);
        }
        let top = usize::from(area.y - source.y);
        let rows = Rows {
            stride: usize::from(source.w / 4),
            // A row's first word: mirrored, the gap is to the source's right edge.
            first: usize::from((sent.x - from.x) / 4),
            width: usize::from(area.w / 4),
            row: top,
            at: 0,
            end: top + usize::from(area.h),
        };
        self.command(
            CMD_LOAD_AREA,
            &[FORMAT_4_BIT, sent.x, sent.y, sent.w, sent.h],
        )?;
        self.wait_ready()?;
        self.select()?;
        self.spi.load_clock(true);
        let opened = self.open_pixels();
        if opened.is_err() {
            self.close_pixels().ok();
        }
        opened.map(|()| rows)
    }

    /// The 0x0000 preamble, then the controller must be ready for the words.
    fn open_pixels(&mut self) -> Result<(), Error<SPI::Error>> {
        self.spi
            .write(&PREAMBLE_DATA.to_be_bytes())
            .map_err(Error::Spi)?;
        self.wait_ready()
    }

    fn close_pixels(&mut self) -> Result<(), Error<SPI::Error>> {
        self.spi.load_clock(false);
        let flushed = self.spi.flush().map_err(Error::Spi);
        self.deselect()?;
        flushed
    }

    /// Ends a load begun with `begin_load`: back to the base clock, the frame closes and, when
    /// the pixels `sent` all went, the load ends. A failure of `sent` is returned once the
    /// frame is closed, and nothing more is sent.
    pub fn finish_load(
        &mut self,
        sent: Result<(), Error<SPI::Error>>,
    ) -> Result<(), Error<SPI::Error>> {
        let closed = self.close_pixels();
        sent.and(closed)?;
        self.command(CMD_LOAD_END, &[])
    }

    /// Starts a waveform on the area and returns; ready stays low until it ends.
    pub fn start(&mut self, area: Area, mode: Mode) -> Result<(), Error<SPI::Error>> {
        let a = self.controller_area(area, None)?;
        self.command(CMD_DISPLAY_AREA, &[a.x, a.y, a.w, a.h, mode as u16])
    }

    /// Whether a waveform (or a command) is still running: the ready line is low.
    pub fn busy(&mut self) -> Result<bool, Error<SPI::Error>> {
        self.rdy.is_low().map_err(|e| Error::Pin(e.kind()))
    }

    /// Waits for the running waveform to end, up to 5 s.
    pub fn wait(&mut self) -> Result<(), Error<SPI::Error>> {
        self.wait_ready()
    }
}

/// The levels of four pixels, held a byte each in two read words (first pixel in the low byte),
/// as the word of a load: the first pixel in the low nibble.
fn pack_pixels(a: u16, b: u16) -> u16 {
    (a >> 4) & 0xF | ((a >> 12) & 0xF) << 4 | ((b >> 4) & 0xF) << 8 | ((b >> 12) & 0xF) << 12
}
