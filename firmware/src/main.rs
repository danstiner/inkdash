//! Spike, device half: the touch latency experiment on the reTerminal E1003.

mod experiment;
mod it8951;

use std::time::{Duration, Instant};

use anyhow::Result;
use esp_idf_svc::hal::delay::{FreeRtos, BLOCK};
use esp_idf_svc::hal::gpio::{PinDriver, Pull};
use esp_idf_svc::hal::i2c::{I2cConfig, I2cDriver};
use esp_idf_svc::hal::peripherals::Peripherals;
use esp_idf_svc::hal::spi::config::Config as SpiConfig;
use esp_idf_svc::hal::spi::config::DriverConfig as SpiDriverConfig;
use esp_idf_svc::hal::spi::{Dma, SpiBusDriver, SpiDriver};
use esp_idf_svc::hal::units::FromValueType;
use esp_idf_svc::sys;

use inkcore::{Update, Waveform};
use it8951::{It8951, Mode};

pub fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1e3
}

pub fn heap(what: &str) {
    unsafe {
        println!(
            "heap [{what}]: internal free {} (lowest {}), psram free {} (lowest {})",
            sys::heap_caps_get_free_size(sys::MALLOC_CAP_INTERNAL),
            sys::heap_caps_get_minimum_free_size(sys::MALLOC_CAP_INTERNAL),
            sys::heap_caps_get_free_size(sys::MALLOC_CAP_SPIRAM),
            sys::heap_caps_get_minimum_free_size(sys::MALLOC_CAP_SPIRAM),
        );
    }
}

/// What one read of the touch controller found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Report {
    /// No new report since the last read (it reports every 10 ms).
    Nothing,
    /// A finger at this panel position.
    Touching(u16, u16),
    /// The finger has lifted.
    Lifted,
}

/// GT911 touch controller.
pub struct Touch<'d> {
    pub i2c: I2cDriver<'d>,
    addr: u8,
}

impl Touch<'_> {
    fn read(&mut self, reg: u16, out: &mut [u8]) -> Result<()> {
        Ok(self.i2c.write_read(self.addr, &reg.to_be_bytes(), out, BLOCK)?)
    }

    /// Bit 7 of the status register says a new report is ready; its low bits count the
    /// fingers. A report with no fingers is the lift.
    pub fn poll(&mut self) -> Result<Report> {
        let mut status = [0u8];
        self.read(0x814E, &mut status)?;
        if status[0] & 0x80 == 0 {
            return Ok(Report::Nothing);
        }
        let fingers = status[0] & 0x0f;
        let mut p = [0u8; 4];
        if fingers > 0 {
            self.read(0x8150, &mut p)?;
        }
        self.i2c.write(self.addr, &[0x81, 0x4E, 0], BLOCK)?;
        Ok(if fingers > 0 {
            Report::Touching(u16::from_le_bytes([p[0], p[1]]), u16::from_le_bytes([p[2], p[3]]))
        } else {
            Report::Lifted
        })
    }
}

/// Send ordinary updates: load each, drive it, wait for the waveform to end.
pub fn send(epd: &mut It8951, updates: &[Update]) -> Result<()> {
    for u in updates {
        let r = u.rect;
        epd.load(r.x as u16, r.y as u16, r.w as u16, r.h as u16, &u.pixels)?;
        let mode = match u.waveform {
            Waveform::Fast => Mode::Du,
            // This panel's waveform file holds only INIT, DU and GC16: GL16 does nothing.
            Waveform::Grey => Mode::Gc16,
        };
        epd.start(r.x as u16, r.y as u16, r.w as u16, r.h as u16, mode)?;
        epd.wait()?;
    }
    Ok(())
}

fn run() -> Result<()> {
    let p = Peripherals::take()?;
    heap("boot");

    // Power: 1.8 V logic for the controller, then the panel supply. Cut both first: an
    // ESP32 reset alone leaves the controller in whatever state it was in.
    let mut ite_enable = PinDriver::output(p.pins.gpio21)?;
    let mut epd_enable = PinDriver::output(p.pins.gpio11)?;
    ite_enable.set_low()?;
    epd_enable.set_low()?;
    FreeRtos::delay_ms(300);
    ite_enable.set_high()?;
    epd_enable.set_high()?;
    // The SD card shares the bus: keep it deselected.
    let mut sd_cs = PinDriver::output(p.pins.gpio14)?;
    sd_cs.set_high()?;
    FreeRtos::delay_ms(50);

    let spi = SpiDriver::new(
        p.spi2,
        p.pins.gpio7,
        p.pins.gpio9,
        Some(p.pins.gpio8),
        &SpiDriverConfig::new().dma(Dma::Auto(4096)),
    )?;
    // Reads from the controller are corrupt at 20 MHz.
    let bus = SpiBusDriver::new(spi, &SpiConfig::new().baudrate(10.MHz().into()))?;
    let cs = PinDriver::output(p.pins.gpio10)?;
    let hrdy = PinDriver::input(p.pins.gpio13, Pull::Up)?;
    let reset = PinDriver::output(p.pins.gpio12)?;
    let mut epd = It8951::new(bus, cs, hrdy, reset);

    let t = Instant::now();
    let info = epd.init(1400, 22)?;
    println!(
        "IT8951 up in {:.0} ms: {}x{}, firmware '{}', waveform '{}'",
        ms(t.elapsed()), info.width, info.height, info.firmware.trim(), info.lut.trim()
    );

    let i2c = I2cDriver::new(
        p.i2c0,
        p.pins.gpio19,
        p.pins.gpio20,
        &I2cConfig::new().baudrate(400.kHz().into()),
    )?;
    let mut touch = Touch { i2c, addr: 0x5d };
    let mut id = [0u8; 4];
    if touch.read(0x8140, &mut id).is_err() {
        touch.addr = 0x14;
        touch.read(0x8140, &mut id)?;
    }
    let mut rate = [0u8];
    touch.read(0x8056, &mut rate)?;
    println!(
        "touch: GT{} at 0x{:02x}, reports every {} ms",
        String::from_utf8_lossy(&id).trim_end_matches('\0'),
        touch.addr,
        5 + (rate[0] & 0x0f) as u32
    );

    // The panel's real temperature, from the SHT40 on the same I2C bus.
    let celsius = {
        touch.i2c.write(0x44, &[0xFD], BLOCK)?;
        FreeRtos::delay_ms(10);
        let mut b = [0u8; 6];
        touch.i2c.read(0x44, &mut b, BLOCK)?;
        -45.0 + 175.0 * u16::from_be_bytes([b[0], b[1]]) as f32 / 65535.0
    };
    let room = celsius.round() as u16;
    epd.set_temperature(room)?;
    println!("temperature: {celsius:.1} C, declared {room} C");

    experiment::run(&mut epd, &mut touch, room)
}

fn main() {
    sys::link_patches();
    // Slint's layout and rendering want more stack than the main task has.
    std::thread::Builder::new()
        .stack_size(128 * 1024)
        .spawn(|| {
            if let Err(e) = run() {
                println!("fatal: {e:?}");
            }
        })
        .unwrap()
        .join()
        .unwrap();
}
