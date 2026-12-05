//! Minimal IT8951 driver over SPI for the reTerminal E1003 (spike quality).

use std::time::{Duration, Instant};

use anyhow::{bail, Result};
use esp_idf_svc::hal::delay::FreeRtos;
use esp_idf_svc::hal::gpio::{Input, Output, PinDriver};
use esp_idf_svc::hal::spi::{SpiBusDriver, SpiDriver};

pub const WIDTH: u16 = 1872;
pub const HEIGHT: u16 = 1404;
/// The panel is mounted mirrored left to right.
const MIRROR_X: bool = true;

/// Waveform mode numbers of this panel's firmware.
#[derive(Clone, Copy, Debug)]
#[repr(u16)]
pub enum Mode {
    Init = 0,
    Du = 1,
    Gc16 = 2,
    Gl16 = 3,
    Du4 = 6,
    A2 = 7,
}

pub struct Info {
    pub width: u16,
    pub height: u16,
    pub firmware: String,
    pub lut: String,
}

pub struct It8951<'d> {
    spi: SpiBusDriver<'d, SpiDriver<'d>>,
    cs: PinDriver<'d, Output>,
    hrdy: PinDriver<'d, Input>,
    reset: PinDriver<'d, Output>,
    image_buffer: u32,
    stats: (Duration, Duration, u32),
    /// Wait before each word since the last `take_stats`, for the first 16 words.
    pub per_word: Vec<Duration>,
    armed: bool,
    pub disarms: u32,
    pub disarm_time: Duration,
}

impl<'d> It8951<'d> {
    pub fn new(
        spi: SpiBusDriver<'d, SpiDriver<'d>>,
        cs: PinDriver<'d, Output>,
        hrdy: PinDriver<'d, Input>,
        reset: PinDriver<'d, Output>,
    ) -> Self {
        It8951 { spi, cs, hrdy, reset, image_buffer: 0, stats: Default::default(), per_word: Vec::new(), armed: false, disarms: 0, disarm_time: Duration::ZERO }
    }

    fn wait_ready(&mut self) -> Result<()> {
        let end = Instant::now() + Duration::from_secs(5);
        let start = Instant::now();
        while self.hrdy.is_low() {
            if Instant::now() > end {
                bail!("IT8951 not ready after 5 s");
            }
            // Spin for short waits (the controller is usually ready within microseconds);
            // sleep a tick at a time only for long ones such as a running waveform.
            if start.elapsed() > Duration::from_millis(5) {
                FreeRtos::delay_ms(1);
            }
        }
        Ok(())
    }

    fn word(&mut self, preamble: u16, word: u16) -> Result<()> {
        let t = Instant::now();
        self.wait_ready()?;
        self.stats.0 += t.elapsed();
        if self.per_word.len() < 16 {
            self.per_word.push(t.elapsed());
        }
        let t = Instant::now();
        self.cs.set_low()?;
        let p = preamble.to_be_bytes();
        let w = word.to_be_bytes();
        let r = self.spi.write(&[p[0], p[1], w[0], w[1]]);
        self.cs.set_high()?;
        self.stats.1 += t.elapsed();
        self.stats.2 += 1;
        Ok(r?)
    }

    /// Time spent waiting for the controller, time in SPI writes, words sent; then reset.
    pub fn take_stats(&mut self) -> (Duration, Duration, u32) {
        self.per_word.clear();
        std::mem::take(&mut self.stats)
    }

    fn cmd(&mut self, cmd: u16, args: &[u16]) -> Result<()> {
        self.disarm()?;
        // Each word in its own transaction, once the controller is ready. It holds its
        // ready line low for about 2 ms after every word (measured), and rejects words
        // sent before then, so nothing is gained by batching them.
        self.word(0x6000, cmd)?;
        for a in args {
            self.word(0x0000, *a)?;
        }
        Ok(())
    }

    fn read(&mut self, out: &mut [u16]) -> Result<()> {
        self.wait_ready()?;
        self.cs.set_low()?;
        let r = (|| -> Result<()> {
            self.spi.write(&0x1000u16.to_be_bytes())?;
            self.wait_ready()?;
            let mut b = [0u8; 2];
            self.spi.read(&mut b)?; // dummy word
            self.wait_ready()?;
            for o in out.iter_mut() {
                self.spi.read(&mut b)?;
                *o = u16::from_be_bytes(b);
            }
            Ok(())
        })();
        self.cs.set_high()?;
        r
    }

    fn read_reg(&mut self, reg: u16) -> Result<u16> {
        self.cmd(0x0010, &[reg])?;
        let mut v = [0u16];
        self.read(&mut v)?;
        Ok(v[0])
    }

    fn write_reg(&mut self, reg: u16, value: u16) -> Result<()> {
        self.cmd(0x0011, &[reg, value])
    }

    /// Hardware reset, run mode, VCOM, packed pixel writes.
    pub fn init(&mut self, vcom_mv: u16, temp_c: u16) -> Result<Info> {
        self.cs.set_high()?;
        self.reset.set_high()?;
        FreeRtos::delay_ms(5);
        self.reset.set_low()?;
        FreeRtos::delay_ms(20);
        self.reset.set_high()?;
        FreeRtos::delay_ms(200);
        self.wait_ready().map_err(|e| e.context("after reset"))?;
        self.run().map_err(|e| e.context("SYS_RUN"))?;
        self.cmd(0x0039, &[0x0002, vcom_mv])?;
        // This board ships with the controller's temperature sensing off; without a
        // declared temperature the waveforms come from the wrong table.
        self.cmd(0x0040, &[0x0001, temp_c])?;
        self.cmd(0x0302, &[])?;
        let mut raw = [0u16; 20];
        self.read(&mut raw)?;
        self.image_buffer = raw[2] as u32 | (raw[3] as u32) << 16;
        let text = |w: &[u16]| -> String {
            w.iter()
                .flat_map(|v| v.to_be_bytes())
                .filter(|b| *b != 0)
                .map(|b| b as char)
                .collect()
        };
        self.write_reg(0x0004, 1)?; // I80CPCR: packed writes
        Ok(Info { width: raw[0], height: raw[1], firmware: text(&raw[4..12]), lut: text(&raw[12..20]) })
    }

    /// Declare the panel temperature, which picks the waveform table.
    pub fn set_temperature(&mut self, celsius: u16) -> Result<()> {
        self.cmd(0x0040, &[0x0001, celsius])
    }

    /// Any mode number, for probing what this panel's waveform file contains.
    pub fn display_raw(&mut self, x: u16, y: u16, w: u16, h: u16, mode: u16) -> Result<Duration> {
        let lx = if MIRROR_X { WIDTH - x - w } else { x };
        self.cmd(0x0034, &[lx, y, w, h, mode])?;
        let t = Instant::now();
        self.wait_ready()?;
        Ok(t.elapsed())
    }

    pub fn run(&mut self) -> Result<()> {
        self.cmd(0x0001, &[])?;
        self.wait_ready()
    }

    /// Controller sleep: its memory keeps the image, its clocks stop.
    pub fn sleep(&mut self) -> Result<()> {
        self.cmd(0x0003, &[])
    }

    /// Load `levels` (0..=15, one byte per pixel) into the controller's image memory.
    /// `x` and `w` must be multiples of 4.
    pub fn load(&mut self, x: u16, y: u16, w: u16, h: u16, levels: &[u8]) -> Result<()> {
        assert!(x % 4 == 0 && w % 4 == 0 && levels.len() == w as usize * h as usize);
        let (w_, h_) = (w as usize, h as usize);
        // Four pixels per 16-bit word, first pixel in the low nibble, word sent high byte first.
        let mut packed = vec![0u8; w_ / 2 * h_];
        for row in 0..h_ {
            let src = &levels[row * w_..][..w_];
            let dst = &mut packed[row * w_ / 2..][..w_ / 2];
            for (i, d) in dst.chunks_exact_mut(2).enumerate() {
                let p = |k: usize| if MIRROR_X { src[w_ - 1 - (i * 4 + k)] } else { src[i * 4 + k] };
                d[0] = p(3) << 4 | p(2);
                d[1] = p(1) << 4 | p(0);
            }
        }
        let lx = if MIRROR_X { WIDTH - x - w } else { x };
        self.write_reg(0x0208 + 2, (self.image_buffer >> 16) as u16)?;
        self.write_reg(0x0208, self.image_buffer as u16)?;
        self.cmd(0x0021, &[2 << 4, lx, y, w, h])?;
        self.wait_ready()?;
        self.cs.set_low()?;
        let r = (|| -> Result<()> {
            self.spi.write(&[0, 0])?;
            self.wait_ready()?;
            for chunk in packed.chunks(4092) {
                self.spi.write(chunk)?;
            }
            Ok(())
        })();
        self.cs.set_high()?;
        r?;
        self.cmd(0x0022, &[])
    }

    /// Send a display command up to its width and leave it waiting for the height. The
    /// controller spends about 2 ms digesting each word before it takes the next (5.7 ms
    /// after the command word); arming pays those waits while idle.
    pub fn arm(&mut self, x: u16, y: u16, w: u16) -> Result<()> {
        self.disarm()?;
        let lx = if MIRROR_X { WIDTH - x - w } else { x };
        self.word(0x6000, 0x0034)?;
        for a in [lx, y, w] {
            self.word(0x0000, a)?;
        }
        self.armed = true;
        Ok(())
    }

    /// Finish the armed command: drive `h` rows from its top with `mode`.
    pub fn fire(&mut self, h: u16, mode: Mode) -> Result<()> {
        assert!(self.armed, "fire without arm");
        self.armed = false;
        self.word(0x0000, h)?;
        self.word(0x0000, mode as u16)
    }

    pub fn is_armed(&self) -> bool {
        self.armed
    }

    /// Finish an armed command without changing the panel: drive only its top row, which
    /// the caller made sure reads the same in the image memory as on the panel. Waits for
    /// that waveform to end.
    pub fn disarm(&mut self) -> Result<()> {
        if self.armed {
            let t = Instant::now();
            self.fire(1, Mode::Du)?;
            self.wait_ready()?;
            self.disarms += 1;
            self.disarm_time += t.elapsed();
        }
        Ok(())
    }

    /// Start driving an area with a waveform and return at once; the controller holds its
    /// ready line busy until the waveform ends.
    pub fn start(&mut self, x: u16, y: u16, w: u16, h: u16, mode: Mode) -> Result<()> {
        let lx = if MIRROR_X { WIDTH - x - w } else { x };
        self.cmd(0x0034, &[lx, y, w, h, mode as u16])
    }

    /// Wait for the running waveform (or command) to finish.
    pub fn wait(&mut self) -> Result<()> {
        self.wait_ready()
    }

    /// Drive an area with a waveform. Returns how long the command took to send and how
    /// long the controller then held its ready line busy.
    pub fn display(&mut self, x: u16, y: u16, w: u16, h: u16, mode: Mode) -> Result<(Duration, Duration)> {
        let lx = if MIRROR_X { WIDTH - x - w } else { x };
        let t = Instant::now();
        self.cmd(0x0034, &[lx, y, w, h, mode as u16])?;
        let sent = t.elapsed();
        let t = Instant::now();
        self.wait_ready()?;
        Ok((sent, t.elapsed()))
    }

    /// Vendor command 0x0038: keep the panel's supply rails up (true) or let them drop.
    pub fn panel_power(&mut self, on: bool) -> Result<()> {
        self.cmd(0x0038, &[on as u16])?;
        self.wait_ready()
    }

    /// Wait until no waveform is running. Returns how long that took.
    pub fn wait_idle(&mut self) -> Result<Duration> {
        let start = Instant::now();
        while self.read_reg(0x1224)? != 0 {
            if start.elapsed() > Duration::from_secs(20) {
                bail!("IT8951 still driving after 20 s");
            }
            FreeRtos::delay_ms(2);
        }
        Ok(start.elapsed())
    }
}
