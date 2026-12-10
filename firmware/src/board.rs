//! The E1003's pins, power-up and buses.

use esp_idf_svc::hal::delay::{Delay, FreeRtos};
use esp_idf_svc::hal::gpio::{AnyInputPin, AnyOutputPin, Input, Output, PinDriver, Pull};
use esp_idf_svc::hal::i2c::{I2cConfig, I2cDriver};
use esp_idf_svc::hal::peripherals::Peripherals;
use esp_idf_svc::hal::spi::config::{Config as SpiConfig, DriverConfig as SpiDriverConfig};
use esp_idf_svc::hal::spi::{Dma, SpiDeviceDriver, SpiDriver, SpiError};
use esp_idf_svc::hal::units::{FromValueType, Hertz};

/// The clock of every transfer but a load's pixels: reads are corrupt at 20 MHz.
const BASE_HZ: u32 = 10_000_000;
/// The clock of a load's pixels: 80 MHz over three. This overdrives the IT8951 past its advertised
/// 24 MHz limit, which the ESP32-S3 cannot make; the clock test found every clock up to 40 MHz
/// clean (measured, 22 C). If loads ever go wrong, fall back to 20 MHz, 80 MHz over four.
pub const LOAD_HZ: u32 = 26_666_667;

type Device = SpiDeviceDriver<'static, &'static SpiDriver<'static>>;

/// The panel's SPI bus: two devices on one bus, at the base clock and at the load's. The chip
/// select is a pin of the controller driver's, so neither device has one.
pub struct Bus {
    #[cfg(feature = "clock")]
    bus: &'static SpiDriver<'static>,
    base: Device,
    load: Device,
    loading: bool,
}

impl Bus {
    fn new(bus: &'static SpiDriver<'static>, load_hz: u32) -> anyhow::Result<Self> {
        Ok(Bus {
            #[cfg(feature = "clock")]
            bus,
            base: device(bus, BASE_HZ)?,
            load: device(bus, load_hz)?,
            loading: false,
        })
    }

    /// Changes the load clock; for the bench build's clock test.
    #[cfg(feature = "clock")]
    pub fn set_load_clock(&mut self, hz: u32) -> anyhow::Result<()> {
        self.load = device(self.bus, hz)?;
        Ok(())
    }

    fn active(&mut self) -> &mut Device {
        if self.loading {
            &mut self.load
        } else {
            &mut self.base
        }
    }
}

fn device(bus: &'static SpiDriver<'static>, hz: u32) -> anyhow::Result<Device> {
    let config = SpiConfig::new().baudrate(Hertz(hz));
    Ok(SpiDeviceDriver::new(bus, None::<AnyOutputPin>, &config)?)
}

impl it8951::LoadClock for Bus {
    fn load_clock(&mut self, fast: bool) {
        self.loading = fast;
    }
}

impl embedded_hal::spi::ErrorType for Bus {
    type Error = SpiError;
}

impl embedded_hal::spi::SpiBus for Bus {
    fn read(&mut self, words: &mut [u8]) -> Result<(), SpiError> {
        self.active().read(words).map_err(SpiError::other)
    }

    fn write(&mut self, words: &[u8]) -> Result<(), SpiError> {
        self.active().write(words).map_err(SpiError::other)
    }

    fn transfer(&mut self, read: &mut [u8], write: &[u8]) -> Result<(), SpiError> {
        self.active().transfer(read, write).map_err(SpiError::other)
    }

    fn transfer_in_place(&mut self, words: &mut [u8]) -> Result<(), SpiError> {
        self.active()
            .transfer_in_place(words)
            .map_err(SpiError::other)
    }

    fn flush(&mut self) -> Result<(), SpiError> {
        // The device's writes block until sent, so nothing is in flight when the clock switches.
        Ok(())
    }
}

pub type Panel = it8951::It8951<
    Bus,
    PinDriver<'static, Output>,
    PinDriver<'static, Input>,
    PinDriver<'static, Output>,
    Delay,
>;

/// The board after power-up: the panel controller is wired but not yet initialised.
pub struct Board {
    pub panel: Panel,
    /// The task watchdog, which the bench build reconfigures.
    #[cfg(feature = "bench")]
    pub twdt: Option<esp_idf_svc::hal::task::watchdog::TWDT<'static>>,
    /// The touch controller's INT line, taken by the I/O thread's `touch::Touch`. It must stay
    /// an input: the controller reads its I2C address from this pin's level while it resets,
    /// and `Touch` leaves a pull on it, so a later controller reset must reconfigure this pin
    /// first.
    pub touch_int: Option<AnyInputPin<'static>>,
    /// Dropping a pin driver releases the pin, so the power and SD card select pins live here.
    _held: [PinDriver<'static, Output>; 3],
}

/// Cuts both rails for 300 ms so the controller starts clean, then opens the SPI and I2C buses.
/// The I2C bus is not the board's: the UI thread uses it to bring the chips up, then the I/O
/// thread takes it.
pub fn power_up() -> anyhow::Result<(Board, I2cDriver<'static>)> {
    let p = Peripherals::take()?;
    let mut controller_power = PinDriver::output(p.pins.gpio21)?;
    let mut panel_power = PinDriver::output(p.pins.gpio11)?;
    controller_power.set_low()?;
    panel_power.set_low()?;
    FreeRtos::delay_ms(300);
    controller_power.set_high()?;
    panel_power.set_high()?;
    // The SD card shares the SPI pins and stays deselected.
    let mut sd_cs = PinDriver::output(p.pins.gpio14)?;
    sd_cs.set_high()?;

    // Made once at start and never freed: the devices borrow it for good.
    let spi: &'static SpiDriver<'static> = Box::leak(Box::new(SpiDriver::new(
        p.spi2,
        p.pins.gpio7,
        p.pins.gpio9,
        Some(p.pins.gpio8),
        &SpiDriverConfig::new().dma(Dma::Auto(4096)),
    )?));
    let bus = Bus::new(spi, LOAD_HZ)?;
    let cs = PinDriver::output(p.pins.gpio10)?;
    let ready = PinDriver::input(p.pins.gpio13, Pull::Up)?;
    let reset = PinDriver::output(p.pins.gpio12)?;
    let i2c = I2cDriver::new(
        p.i2c0,
        p.pins.gpio19,
        p.pins.gpio20,
        &I2cConfig::new().baudrate(400.kHz().into()),
    )?;
    let board = Board {
        panel: it8951::It8951::new(bus, cs, ready, reset, Delay::new_default())
            .mirror_x(render::E1003.mirror_x),
        #[cfg(feature = "bench")]
        twdt: Some(p.twdt),
        touch_int: Some(p.pins.gpio2.degrade_input()),
        _held: [controller_power, panel_power, sd_cs],
    };
    Ok((board, i2c))
}
