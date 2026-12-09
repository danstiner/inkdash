//! The E1003's pins, power-up and buses.

use esp_idf_svc::hal::delay::{Delay, FreeRtos};
use esp_idf_svc::hal::gpio::{AnyInputPin, Input, Output, PinDriver, Pull};
use esp_idf_svc::hal::i2c::{I2cConfig, I2cDriver};
use esp_idf_svc::hal::peripherals::Peripherals;
use esp_idf_svc::hal::spi::config::{Config as SpiConfig, DriverConfig as SpiDriverConfig};
use esp_idf_svc::hal::spi::{Dma, SpiBusDriver, SpiDriver};
use esp_idf_svc::hal::units::FromValueType;

pub type Panel = it8951::It8951<
    SpiBusDriver<'static, SpiDriver<'static>>,
    PinDriver<'static, Output>,
    PinDriver<'static, Input>,
    PinDriver<'static, Output>,
    Delay,
>;

/// The board after power-up: the panel controller is wired but not yet initialised.
pub struct Board {
    pub panel: Panel,
    pub i2c: I2cDriver<'static>,
    /// The task watchdog, which the bench build reconfigures.
    #[cfg(feature = "bench")]
    pub twdt: Option<esp_idf_svc::hal::task::watchdog::TWDT<'static>>,
    /// The touch controller's INT line, taken by `touch::Touch`. It must stay an input: the
    /// controller reads its I2C address from this pin's level while it resets, and `Touch` leaves
    /// a pull on it, so a later controller reset must reconfigure this pin first.
    pub touch_int: Option<AnyInputPin<'static>>,
    /// Dropping a pin driver releases the pin, so the power and SD card select pins live here.
    _held: [PinDriver<'static, Output>; 3],
}

/// Cuts both rails for 300 ms so the controller starts clean, then opens the SPI and I2C buses.
pub fn power_up() -> anyhow::Result<Board> {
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

    let spi = SpiDriver::new(
        p.spi2,
        p.pins.gpio7,
        p.pins.gpio9,
        Some(p.pins.gpio8),
        &SpiDriverConfig::new().dma(Dma::Auto(4096)),
    )?;
    let bus = SpiBusDriver::new(spi, &SpiConfig::new().baudrate(10.MHz().into()))?;
    let cs = PinDriver::output(p.pins.gpio10)?;
    let ready = PinDriver::input(p.pins.gpio13, Pull::Up)?;
    let reset = PinDriver::output(p.pins.gpio12)?;
    let i2c = I2cDriver::new(
        p.i2c0,
        p.pins.gpio19,
        p.pins.gpio20,
        &I2cConfig::new().baudrate(400.kHz().into()),
    )?;
    Ok(Board {
        panel: it8951::It8951::new(bus, cs, ready, reset, Delay::new_default())
            .mirror_x(render::E1003.mirror_x),
        i2c,
        #[cfg(feature = "bench")]
        twdt: Some(p.twdt),
        touch_int: Some(p.pins.gpio2.degrade_input()),
        _held: [controller_power, panel_power, sd_cs],
    })
}
