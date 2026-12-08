//! A hand-written IT8951 behind the embedded-hal traits. Every handle shares one state.

use std::cell::RefCell;
use std::collections::HashMap;
use std::convert::Infallible;
use std::rc::Rc;

use embedded_hal::delay::DelayNs;
use embedded_hal::digital::{ErrorType as PinErrorType, InputPin, OutputPin};
use embedded_hal::spi::{ErrorType as SpiErrorType, SpiBus};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Reset(bool),
    Delay(u64),
    /// One chip-select frame: the bytes written and whether ready was high when it opened.
    Frame {
        bytes: Vec<u8>,
        ready: bool,
    },
}

/// One 16-bit word sent to the controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Word {
    pub preamble: u16,
    pub value: u16,
    pub ready: bool,
}

#[derive(Default)]
struct State {
    events: Vec<Event>,
    registers: HashMap<u16, u16>,
    info: [u16; 20],
    /// Polls of the ready line that answer low after each word.
    busy_after_word: u32,
    stuck_busy: bool,
    busy: u32,
    frame: Option<(Vec<u8>, bool)>,
    command: Option<(u16, Vec<u16>)>,
    read_queue: Vec<u8>,
    read_pos: usize,
}

impl State {
    fn is_ready(&self) -> bool {
        !self.stuck_busy && self.busy == 0
    }

    fn end_frame(&mut self) {
        let Some((bytes, ready)) = self.frame.take() else {
            return;
        };
        if bytes.len() == 4 {
            let preamble = u16::from_be_bytes([bytes[0], bytes[1]]);
            let value = u16::from_be_bytes([bytes[2], bytes[3]]);
            match preamble {
                0x6000 => self.command = Some((value, Vec::new())),
                0x0000 => {
                    if let Some((_, args)) = &mut self.command {
                        args.push(value);
                    }
                }
                _ => {}
            }
            self.apply();
        }
        self.events.push(Event::Frame { bytes, ready });
        self.busy = self.busy_after_word;
    }

    /// Effects of the command as far as its arguments have arrived.
    fn apply(&mut self) {
        let Some((cmd, args)) = &self.command else {
            return;
        };
        match (*cmd, args.as_slice()) {
            (0x0011, [reg, value]) => {
                self.registers.insert(*reg, *value);
            }
            (0x0010, [reg]) => {
                let v = self.registers.get(reg).copied().unwrap_or(0);
                self.read_queue = v.to_be_bytes().to_vec();
            }
            (0x0302, []) => {
                self.read_queue = self.info.iter().flat_map(|w| w.to_be_bytes()).collect();
            }
            _ => {}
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

    pub fn events(&self) -> Vec<Event> {
        self.0.borrow().events.clone()
    }

    pub fn register(&self, reg: u16) -> u16 {
        self.0.borrow().registers.get(&reg).copied().unwrap_or(0)
    }

    /// Every word sent, in order.
    pub fn words(&self) -> Vec<Word> {
        self.0
            .borrow()
            .events
            .iter()
            .filter_map(|e| match e {
                Event::Frame { bytes, ready } if bytes.len() == 4 => Some(Word {
                    preamble: u16::from_be_bytes([bytes[0], bytes[1]]),
                    value: u16::from_be_bytes([bytes[2], bytes[3]]),
                    ready: *ready,
                }),
                _ => None,
            })
            .collect()
    }

    /// Words as `(preamble, value)`, for comparing sequences.
    pub fn pairs(&self) -> Vec<(u16, u16)> {
        self.words().iter().map(|w| (w.preamble, w.value)).collect()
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

impl SpiErrorType for Spi {
    type Error = Infallible;
}

impl SpiBus for Spi {
    fn read(&mut self, words: &mut [u8]) -> Result<(), Infallible> {
        let mut s = (self.0).0.borrow_mut();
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
        if words == [0x10, 0x00] {
            s.read_pos = 0;
        }
        if let Some((bytes, _)) = &mut s.frame {
            bytes.extend_from_slice(words);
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
        (self.0).0.borrow_mut().events.push(Event::Delay(ns.into()));
    }

    fn delay_us(&mut self, us: u32) {
        self.delay_ns(us * 1_000);
    }

    fn delay_ms(&mut self, ms: u32) {
        (self.0)
            .0
            .borrow_mut()
            .events
            .push(Event::Delay(u64::from(ms) * 1_000_000));
    }
}
