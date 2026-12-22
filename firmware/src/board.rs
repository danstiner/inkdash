//! The E1003's pins, power-up and buses.

use std::sync::{Arc, Mutex, MutexGuard};

use crate::gauge::Meter;

use esp_idf_svc::hal::adc::ADC1;
use esp_idf_svc::hal::delay::{Delay, FreeRtos};
use esp_idf_svc::hal::gpio::{
    AnyInputPin, AnyOutputPin, Gpio1, Gpio2, Gpio7, Gpio8, Gpio9, Gpio10, Gpio12, Gpio13, Gpio19,
    Gpio20, Gpio40, Input, Output, PinDriver, Pull,
};
use esp_idf_svc::hal::i2c::{I2C0, I2cConfig, I2cDriver};
use esp_idf_svc::hal::modem::Modem;
use esp_idf_svc::hal::peripherals::Peripherals;
use esp_idf_svc::hal::spi::config::{Config as SpiConfig, DriverConfig as SpiDriverConfig};
use esp_idf_svc::hal::spi::{Dma, SPI2, SpiDeviceDriver, SpiDriver, SpiError};
use esp_idf_svc::hal::units::{FromValueType, Hertz};
#[cfg(feature = "clock")]
use esp_idf_svc::sys::spi_bus_remove_device;
use esp_idf_svc::sys::{
    esp, gpio_num_t, gpio_pull_mode_t, gpio_pull_mode_t_GPIO_FLOATING,
    gpio_pull_mode_t_GPIO_PULLUP_ONLY, gpio_set_pull_mode, spi_bus_add_device, spi_device_handle_t,
    spi_device_interface_config_t,
};

/// The clock of every transfer but a load's pixels: reads are corrupt at 20 MHz.
const BASE_HZ: u32 = 10_000_000;
/// The clock of a load's pixels: 80 MHz over three. This overdrives the IT8951 past its advertised
/// 24 MHz limit, which the ESP32-S3 cannot make; the clock test found every clock up to 40 MHz
/// clean (measured, 22 C). If loads ever go wrong, fall back to 20 MHz, 80 MHz over four.
pub const LOAD_HZ: u32 = 26_666_667;
/// The panel's VCOM in millivolts, which the controller is initialised with.
pub const VCOM_MV: u16 = 1400;

type Device = SpiDeviceDriver<'static, &'static SpiDriver<'static>>;

/// The panel's SPI bus: two devices on one bus, at the base clock and at the load's. The chip
/// select is a pin of the controller driver's, so neither device has one.
pub struct Bus {
    #[cfg(feature = "clock")]
    bus: &'static SpiDriver<'static>,
    base: Device,
    load: Device,
    /// A third device at the load clock, for the queued pixels of a turn (`wire::Wire`).
    queued: spi_device_handle_t,
    loading: bool,
}

impl Bus {
    fn new(bus: &'static SpiDriver<'static>, load_hz: u32) -> anyhow::Result<Self> {
        Ok(Bus {
            #[cfg(feature = "clock")]
            bus,
            base: device(bus, BASE_HZ)?,
            load: device(bus, load_hz)?,
            queued: queued_device(bus, load_hz)?,
            loading: false,
        })
    }

    /// Changes the load clock; for the bench build's clock test.
    #[cfg(feature = "clock")]
    pub fn set_load_clock(&mut self, hz: u32) -> anyhow::Result<()> {
        self.load = device(self.bus, hz)?;
        // SAFETY: the old handle is this bus's, made by `queued_device`. Nothing is queued on it
        // unless a `Wire` gave up on a chunk, which turns streaming off for good (`wire::usable`):
        // a turn's `Wire` is dropped before any call that could change the clock, and the bench
        // build that calls this has never seen it give up.
        esp!(unsafe { spi_bus_remove_device(self.queued) })?;
        self.queued = queued_device(self.bus, hz)?;
        Ok(())
    }

    /// The device whose queue the pixels of a turn go through.
    pub fn queued_device(&self) -> spi_device_handle_t {
        self.queued
    }

    fn active(&mut self) -> &mut Device {
        if self.loading {
            &mut self.load
        } else {
            &mut self.base
        }
    }
}

/// A device that queues its transfers, which the driver's interrupt completes. It has no
/// completion callback, so the interrupt handler is the driver's own, which runs from IRAM.
fn queued_device(bus: &SpiDriver<'static>, hz: u32) -> anyhow::Result<spi_device_handle_t> {
    let config = SpiConfig::new().baudrate(Hertz(hz)).queue_size(2);
    let conf: spi_device_interface_config_t = (&config).into();
    let mut handle = std::ptr::null_mut();
    // SAFETY: `conf` is a complete device configuration, `bus.host()` is a bus that is
    // initialised, and the driver writes `handle` on success.
    esp!(unsafe { spi_bus_add_device(bus.host(), &conf, &mut handle) })?;
    Ok(handle)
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

/// The board: the panel controller is wired but not yet initialised.
pub struct Board {
    pub panel: Panel,
    /// The panel controller's and the panel's power.
    pub power: Power,
    /// The task watchdog, which the bench build reconfigures.
    #[cfg(feature = "bench")]
    pub twdt: Option<esp_idf_svc::hal::task::watchdog::TWDT<'static>>,
}

/// The I2C bus, the touch INT pin and the battery's ADC pin and load switch, which the main
/// task opens once the UI thread is away. The controller reads its I2C address from the INT
/// level while it resets, and `Touch` leaves a pull on the pin, so a later controller reset
/// must reconfigure it first.
pub struct I2cParts {
    i2c: I2C0<'static>,
    sda: Gpio19<'static>,
    scl: Gpio20<'static>,
    touch_int: Gpio2<'static>,
    adc: ADC1<'static>,
    battery_pin: Gpio1<'static>,
    battery_switch: Gpio40<'static>,
}

/// The I2C bus, the touch INT pin and the battery's meter, for the I/O thread.
pub struct I2cSide {
    pub i2c: I2cDriver<'static>,
    pub touch_int: AnyInputPin<'static>,
    /// None if the voltage's meter could not be set up; the battery's voltage is then unknown.
    pub meter: Option<Meter>,
}

impl I2cParts {
    /// Opens the I2C bus and the battery's meter; on the main task, so the bus's interrupt is on
    /// core 0. A meter that fails to set up is logged once and left out: the dashboard still
    /// starts.
    pub fn open(self) -> anyhow::Result<I2cSide> {
        let i2c = I2cDriver::new(
            self.i2c,
            self.sda,
            self.scl,
            &I2cConfig::new().baudrate(400.kHz().into()),
        )?;
        let meter = match Meter::new(self.adc, self.battery_pin, self.battery_switch) {
            Ok(meter) => Some(meter),
            Err(e) => {
                log::error!("battery: voltage meter: {e:?}; the voltage stays unknown");
                None
            }
        };
        Ok(I2cSide {
            i2c,
            touch_int: self.touch_int.degrade_input(),
            meter,
        })
    }
}

/// What the UI thread builds the panel's SPI side from.
pub struct PanelParts {
    spi: SPI2<'static>,
    sclk: Gpio7<'static>,
    mosi: Gpio9<'static>,
    miso: Gpio8<'static>,
    cs: Gpio10<'static>,
    ready: Gpio13<'static>,
    reset: Gpio12<'static>,
    power: Power,
    #[cfg(feature = "bench")]
    twdt: esp_idf_svc::hal::task::watchdog::TWDT<'static>,
}

/// The two power rails and the SD card's select line. Dropping a pin driver releases the pin,
/// so a `Power` handle is kept for good.
pub struct Rails {
    controller: PinDriver<'static, Output>,
    panel: PinDriver<'static, Output>,
    _sd_cs: PinDriver<'static, Output>,
}

/// The rails, shared between the main task, which cycles them at start, and the UI thread, which
/// cuts and restores them around the empty-battery screen.
#[derive(Clone)]
pub struct Power(Arc<Mutex<Rails>>);

impl Power {
    fn rails(&self) -> MutexGuard<'_, Rails> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Cuts both rails for 300 ms so the controller starts clean. The panel's drive goes first
    /// and comes back last, as in `off`, so it is never on without the controller.
    pub fn cycle(&self) -> anyhow::Result<()> {
        let mut rails = self.rails();
        rails.panel.set_low()?;
        rails.controller.set_low()?;
        FreeRtos::delay_ms(300);
        rails.controller.set_high()?;
        rails.panel.set_high()?;
        Ok(())
    }

    /// Cuts both rails: the panel's drive first, then the controller, the reverse of the order
    /// `cycle` brings them up in. The panel keeps its image.
    #[expect(dead_code, reason = "nothing powers the controller down yet")]
    pub fn off(&self) -> anyhow::Result<()> {
        let mut rails = self.rails();
        rails.panel.set_low()?;
        rails.controller.set_low()?;
        Ok(())
    }
}

/// Sets the controller's pins to a state that drives nothing into it, for while its rails are
/// off: reset and chip select low, in that order, the ready line an input with no pull. A pin
/// held high, or pulled up, would feed the unpowered controller through its protection diodes.
/// The SPI clock and data lines idle low and stay with the SPI driver. This is not measured: it
/// needs the current meter.
pub fn park(panel: &mut Panel) -> anyhow::Result<()> {
    let (cs, _, reset) = panel.pins();
    reset.set_low()?;
    cs.set_low()?;
    ready_pull(panel, gpio_pull_mode_t_GPIO_FLOATING)
}

/// Puts the controller's pins back as the start has them, before its rails come on: the ready
/// line pulled up. Chip select and reset stay low until `init` deselects and resets.
pub fn unpark(panel: &mut Panel) -> anyhow::Result<()> {
    ready_pull(panel, gpio_pull_mode_t_GPIO_PULLUP_ONLY)
}

/// Sets the ready line's pull. `PinDriver` keeps its own `set_pull` private, so this goes to
/// the IDF, with the number of the pin the driver owns; the driver holds no state of the pull.
fn ready_pull(panel: &mut Panel, mode: gpio_pull_mode_t) -> anyhow::Result<()> {
    let pin = gpio_num_t::from(panel.pins().1.pin());
    // SAFETY: the call changes the pull of one GPIO number, that of the ready pin's own driver,
    // so it is valid on this chip; the driver keeps the pin an input.
    esp!(unsafe { gpio_set_pull_mode(pin, mode) })?;
    Ok(())
}

/// Takes the pins apart: the rails stay with the caller, who cycles them; the UI thread builds
/// the panel's SPI side with `PanelParts::build` and the main task opens I2C with
/// `I2cParts::open`. The rails start low. The modem is for `net::up`.
pub fn split(p: Peripherals) -> anyhow::Result<(Power, PanelParts, I2cParts, Modem<'static>)> {
    let mut controller = PinDriver::output(p.pins.gpio21)?;
    let mut panel_power = PinDriver::output(p.pins.gpio11)?;
    controller.set_low()?;
    panel_power.set_low()?;
    // The SD card shares the SPI pins and stays deselected.
    let mut sd_cs = PinDriver::output(p.pins.gpio14)?;
    sd_cs.set_high()?;
    let power = Power(Arc::new(Mutex::new(Rails {
        controller,
        panel: panel_power,
        _sd_cs: sd_cs,
    })));

    let panel = PanelParts {
        spi: p.spi2,
        sclk: p.pins.gpio7,
        mosi: p.pins.gpio9,
        miso: p.pins.gpio8,
        cs: p.pins.gpio10,
        ready: p.pins.gpio13,
        reset: p.pins.gpio12,
        power: power.clone(),
        #[cfg(feature = "bench")]
        twdt: p.twdt,
    };
    let i2c = I2cParts {
        i2c: p.i2c0,
        sda: p.pins.gpio19,
        scl: p.pins.gpio20,
        touch_int: p.pins.gpio2,
        adc: p.adc1,
        battery_pin: p.pins.gpio1,
        battery_switch: p.pins.gpio40,
    };
    Ok((power, panel, i2c, p.modem))
}

impl PanelParts {
    /// Opens the SPI bus and wires the panel controller; on the UI thread, so the bus's
    /// interrupt is on its core.
    pub fn build(self) -> anyhow::Result<Board> {
        // Made once at start and never freed: the devices borrow it for good.
        let spi: &'static SpiDriver<'static> = Box::leak(Box::new(SpiDriver::new(
            self.spi,
            self.sclk,
            self.mosi,
            Some(self.miso),
            &SpiDriverConfig::new().dma(Dma::Auto(4096)),
        )?));
        let bus = Bus::new(spi, LOAD_HZ)?;
        let cs = PinDriver::output(self.cs)?;
        let ready = PinDriver::input(self.ready, Pull::Up)?;
        let reset = PinDriver::output(self.reset)?;
        Ok(Board {
            panel: it8951::It8951::new(bus, cs, ready, reset, Delay::new_default())
                .mirror_x(render::E1003.mirror_x),
            power: self.power,
            #[cfg(feature = "bench")]
            twdt: Some(self.twdt),
        })
    }
}
