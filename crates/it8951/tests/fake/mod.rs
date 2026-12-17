//! A hand-written IT8951 behind the embedded-hal traits. Every handle shares one state.

use std::cell::RefCell;
use std::collections::HashMap;
use std::convert::Infallible;
use std::rc::Rc;

use embedded_hal::delay::DelayNs;
use embedded_hal::digital::{ErrorType as PinErrorType, InputPin, OutputPin};
use embedded_hal::spi::{ErrorType as SpiErrorType, SpiBus};
use it8951::LoadClock;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Reset(bool),
    Delay(u64),
    /// One chip-select frame: the bytes written and whether ready was high when it opened.
    Frame {
        bytes: Vec<u8>,
        ready: bool,
    },
    /// The chip-select frame of a load's pixels.
    Pixels,
}

const WIDTH: usize = 1872;
const HEIGHT: usize = 1404;

#[derive(Default)]
struct State {
    events: Vec<Event>,
    info: [u16; 20],
    /// Polls of the ready line that answer low after each word.
    busy_after_word: u32,
    stuck_busy: bool,
    busy: u32,
    frame: Option<(Vec<u8>, bool)>,
    read_queue: Vec<u8>,
    read_pos: usize,
    /// Whether the bus was flushed since the last write.
    flushed: bool,
    /// Frames closed without a flush after their last write.
    unflushed_frames: u32,
    /// The command in progress and its data words so far.
    command: u16,
    args: Vec<u16>,
    registers: HashMap<u16, u16>,
    /// The controller's memory, `WIDTH` by `HEIGHT`: a byte a pixel, the level in the high nibble.
    memory: Vec<u8>,
    /// Image address of the last load.
    load_address: u32,
    /// The last load's pixel bytes, after the preamble, and the length of each write of them.
    pixels: Vec<u8>,
    writes: Vec<usize>,
    /// A waveform is running until the test ends it.
    waveform: bool,
    /// The bus is at its load clock.
    fast: bool,
    /// Whether the last load's pixels went at the load clock.
    pixels_fast: bool,
    /// A read at the load clock, which the controller would corrupt.
    fast_read: bool,
}

impl State {
    fn is_ready(&self) -> bool {
        !self.stuck_busy && !self.waveform && self.busy == 0
    }

    fn end_frame(&mut self) {
        let Some((bytes, ready)) = self.frame.take() else {
            return;
        };
        self.unflushed_frames += u32::from(!self.flushed);
        if self.command == 0x0021 && self.args.len() == 5 {
            self.load_pixels(&bytes);
            self.pixels = bytes[2..].to_vec();
            self.events.push(Event::Pixels);
            self.command = 0;
            self.busy = self.busy_after_word;
            return;
        }
        if let [p0, p1, w0, w1] = bytes[..] {
            self.word(u16::from_be_bytes([p0, p1]), u16::from_be_bytes([w0, w1]));
        }
        if bytes == [0x60, 0x00, 0x03, 0x02] {
            self.read_queue = self.info.iter().flat_map(|w| w.to_be_bytes()).collect();
        }
        self.events.push(Event::Frame { bytes, ready });
        self.busy = self.busy_after_word;
    }
}

impl State {
    /// Tracks commands and their arguments; a started display command runs a waveform.
    fn word(&mut self, preamble: u16, word: u16) {
        if preamble == 0x6000 {
            if word == 0x0013 {
                self.read_queue = self.burst();
            }
            (self.command, self.args) = (word, Vec::new());
            return;
        }
        self.args.push(word);
        match (self.command, self.args[..].len()) {
            (0x0011, 2) => {
                self.registers.insert(self.args[0], self.args[1]);
            }
            (0x0021, 5) => {
                self.writes.clear();
                let low = self.registers.get(&0x0208).copied().unwrap_or(0);
                let high = self.registers.get(&0x020A).copied().unwrap_or(0);
                self.load_address = u32::from(low) | u32::from(high) << 16;
            }
            (0x0034, 5) => self.waveform = true,
            _ => {}
        }
    }

    /// The words of the memory burst the last 0x0012 asked for: two pixels to a word, the first in
    /// the low byte.
    fn burst(&self) -> Vec<u8> {
        let [lo, hi, len_lo, len_hi] = self.args[..] else {
            return Vec::new();
        };
        let address = u32::from(lo) | u32::from(hi) << 16;
        let first = (address - 0x0011_36E0) as usize;
        let len = usize::from(len_lo) | usize::from(len_hi) << 16;
        (first..first + len * 2)
            .step_by(2)
            .flat_map(|i| {
                let word = u16::from(self.memory[i]) | u16::from(self.memory[i + 1]) << 8;
                word.to_be_bytes()
            })
            .collect()
    }

    /// Decodes a load's frame: a preamble, then 4-bit pixels, four to a word, low nibble first.
    fn load_pixels(&mut self, bytes: &[u8]) {
        let [_, x, y, w, h] = self.args[..] else {
            unreachable!()
        };
        let (x, y, w, h) = (
            usize::from(x),
            usize::from(y),
            usize::from(w),
            usize::from(h),
        );
        let nibbles = bytes[2..].chunks(2).flat_map(|b| {
            (0..4).map(move |k| (u16::from_be_bytes([b[0], b[1]]) >> (4 * k)) as u8 & 0xF)
        });
        for (i, level) in nibbles.take(w * h).enumerate() {
            self.memory[(y + i / w) * WIDTH + x + i % w] = level << 4;
        }
    }
}

#[derive(Clone)]
pub struct Fake(Rc<RefCell<State>>);

pub struct Spi(Fake);
pub struct Cs(Fake);
pub struct Rdy(Fake);
pub struct Rst(Fake);
pub struct Delay(Fake);

fn text_words(text: &str, words: usize) -> Vec<u16> {
    let mut bytes = text.as_bytes().to_vec();
    bytes.resize(words * 2, 0);
    bytes
        .chunks(2)
        .map(|c| u16::from_be_bytes([c[0], c[1]]))
        .collect()
}

impl Fake {
    /// A controller reporting 1872 x 1404, image buffer 0x0011_36E0, waveform `3M29T`.
    pub fn new() -> Self {
        let mut info = [0u16; 20];
        info[0] = 1872;
        info[1] = 1404;
        info[2] = 0x36E0;
        info[3] = 0x0011;
        info[4..12].copy_from_slice(&text_words("SWv_1.0", 8));
        info[12..20].copy_from_slice(&text_words("3M29T", 8));
        Fake(Rc::new(RefCell::new(State {
            info,
            memory: vec![0; WIDTH * HEIGHT],
            ..State::default()
        })))
    }

    pub fn handles(&self) -> (Spi, Cs, Rdy, Rst, Delay) {
        (
            Spi(self.clone()),
            Cs(self.clone()),
            Rdy(self.clone()),
            Rst(self.clone()),
            Delay(self.clone()),
        )
    }

    /// After each word the ready line reads low for this many polls.
    pub fn busy_polls_after_word(&self, polls: u32) {
        self.0.borrow_mut().busy_after_word = polls;
    }

    pub fn stuck_busy(&self) {
        self.0.borrow_mut().stuck_busy = true;
    }

    /// The controller's image memory as levels: `HEIGHT` rows of `WIDTH`. It holds a byte a
    /// pixel, the level in the high nibble.
    pub fn memory(&self) -> Vec<u8> {
        self.0.borrow().memory.iter().map(|b| b >> 4).collect()
    }

    /// Whether the last load's pixels went at the load clock.
    pub fn pixels_went_fast(&self) -> bool {
        self.0.borrow().pixels_fast
    }

    /// Whether any read came while the bus ran at the load clock.
    pub fn read_went_fast(&self) -> bool {
        self.0.borrow().fast_read
    }

    pub fn load_address(&self) -> u32 {
        self.0.borrow().load_address
    }

    /// The bytes of the last load's pixels, as the bus got them.
    pub fn pixel_bytes(&self) -> Vec<u8> {
        self.0.borrow().pixels.clone()
    }

    /// How long each write of the last load's pixels was, in bytes.
    pub fn pixel_writes(&self) -> Vec<usize> {
        self.0.borrow().writes.clone()
    }

    /// How many load frames of pixels were sent.
    pub fn pixel_frames(&self) -> usize {
        let events = self.0.borrow().events.clone();
        events.iter().filter(|e| **e == Event::Pixels).count()
    }

    /// Forgets what was sent so far.
    pub fn clear_events(&self) {
        self.0.borrow_mut().events.clear();
    }

    pub fn end_waveform(&self) {
        self.0.borrow_mut().waveform = false;
    }

    pub fn events(&self) -> Vec<Event> {
        self.0.borrow().events.clone()
    }

    /// Every word sent, in order, as `(preamble, value, ready)`.
    pub fn words(&self) -> Vec<(u16, u16, bool)> {
        self.0
            .borrow()
            .events
            .iter()
            .filter_map(|e| match e {
                Event::Frame { bytes, ready } if bytes.len() == 4 => Some((
                    u16::from_be_bytes([bytes[0], bytes[1]]),
                    u16::from_be_bytes([bytes[2], bytes[3]]),
                    *ready,
                )),
                _ => None,
            })
            .collect()
    }

    /// Words as `(preamble, value)`, for comparing sequences.
    pub fn pairs(&self) -> Vec<(u16, u16)> {
        self.words().iter().map(|&(p, v, _)| (p, v)).collect()
    }

    /// Whether every chip-select rise came after a flush of the frame's last write.
    pub fn every_frame_flushed(&self) -> bool {
        self.0.borrow().unflushed_frames == 0
    }

    /// Whether every frame, reads included, opened with the ready line high.
    pub fn every_frame_opened_ready(&self) -> bool {
        self.0
            .borrow()
            .events
            .iter()
            .all(|e| !matches!(e, Event::Frame { ready: false, .. }))
    }

    /// Words clocked out of the controller in the last read frame, the dummy word excluded.
    pub fn last_read_words(&self) -> usize {
        self.0.borrow().read_pos.saturating_sub(2) / 2
    }

    pub fn total_delay_ns(&self) -> u64 {
        self.0
            .borrow()
            .events
            .iter()
            .map(|e| if let Event::Delay(ns) = e { *ns } else { 0 })
            .sum()
    }
}

impl LoadClock for Spi {
    fn load_clock(&mut self, fast: bool) {
        (self.0).0.borrow_mut().fast = fast;
    }
}

impl SpiErrorType for Spi {
    type Error = Infallible;
}

impl SpiBus for Spi {
    fn read(&mut self, words: &mut [u8]) -> Result<(), Infallible> {
        let mut s = (self.0).0.borrow_mut();
        s.fast_read |= s.fast;
        for w in words {
            // The first two bytes of a read are the dummy word.
            *w = if s.read_pos < 2 {
                0
            } else {
                s.read_queue.get(s.read_pos - 2).copied().unwrap_or(0)
            };
            s.read_pos += 1;
        }
        Ok(())
    }

    fn write(&mut self, words: &[u8]) -> Result<(), Infallible> {
        let mut s = (self.0).0.borrow_mut();
        s.flushed = false;
        if words == [0x10, 0x00] {
            s.read_pos = 0;
        }
        if let Some((bytes, _)) = &mut s.frame {
            bytes.extend_from_slice(words);
        }
        // In a load's frame, every write after the preamble is pixels.
        let pixels = s.command == 0x0021 && s.args.len() == 5 && words != [0, 0];
        if pixels && s.frame.is_some() {
            s.writes.push(words.len());
            s.pixels_fast = s.fast;
        }
        Ok(())
    }

    fn transfer(&mut self, _: &mut [u8], _: &[u8]) -> Result<(), Infallible> {
        unimplemented!("the driver never transfers")
    }

    fn transfer_in_place(&mut self, _: &mut [u8]) -> Result<(), Infallible> {
        unimplemented!("the driver never transfers")
    }

    fn flush(&mut self) -> Result<(), Infallible> {
        (self.0).0.borrow_mut().flushed = true;
        Ok(())
    }
}

impl PinErrorType for Cs {
    type Error = Infallible;
}

impl OutputPin for Cs {
    fn set_low(&mut self) -> Result<(), Infallible> {
        let mut s = (self.0).0.borrow_mut();
        let ready = s.is_ready();
        s.frame = Some((Vec::new(), ready));
        Ok(())
    }

    fn set_high(&mut self) -> Result<(), Infallible> {
        (self.0).0.borrow_mut().end_frame();
        Ok(())
    }
}

impl PinErrorType for Rst {
    type Error = Infallible;
}

impl OutputPin for Rst {
    fn set_low(&mut self) -> Result<(), Infallible> {
        (self.0).0.borrow_mut().events.push(Event::Reset(false));
        Ok(())
    }

    fn set_high(&mut self) -> Result<(), Infallible> {
        (self.0).0.borrow_mut().events.push(Event::Reset(true));
        Ok(())
    }
}

impl PinErrorType for Rdy {
    type Error = Infallible;
}

impl InputPin for Rdy {
    fn is_high(&mut self) -> Result<bool, Infallible> {
        let mut s = (self.0).0.borrow_mut();
        if s.is_ready() {
            return Ok(true);
        }
        s.busy = s.busy.saturating_sub(1);
        Ok(false)
    }

    fn is_low(&mut self) -> Result<bool, Infallible> {
        self.is_high().map(|h| !h)
    }
}

impl DelayNs for Delay {
    fn delay_ns(&mut self, ns: u32) {
        let mut s = (self.0).0.borrow_mut();
        match s.events.last_mut() {
            Some(Event::Delay(total)) => *total += u64::from(ns),
            _ => s.events.push(Event::Delay(ns.into())),
        }
    }
}
