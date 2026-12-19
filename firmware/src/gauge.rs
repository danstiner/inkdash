//! The battery on the I/O thread: its voltage through the ADC and the charger's state over I2C.

use std::time::{Duration, Instant};

use battery::{Battery, Charger};
use embedded_hal::i2c::I2c;
use esp_idf_svc::hal::adc::attenuation::DB_12;
use esp_idf_svc::hal::adc::oneshot::config::{AdcChannelConfig, Calibration};
use esp_idf_svc::hal::adc::oneshot::{AdcChannelDriver, AdcDriver};
use esp_idf_svc::hal::adc::{ADC1, ADCCH0, ADCU1};
use esp_idf_svc::hal::gpio::{Gpio1, Gpio40, Output, PinDriver};
use esp_idf_svc::sys::EspError;
use link::{NOTE_EVERY, Note, Streak};
use sy6974b::{Charge, PART_NUMBER, Status};

/// How often the I/O thread reads the battery's voltage. The charge changes over hours and the
/// screen shows it in four steps. The charger's status is read more often, with the sensor's
/// schedule (see [`Monitor::check`]).
pub const EVERY: Duration = Duration::from_secs(60 * 60);
/// How long the load switch takes to settle the divider before the pin is read.
const SETTLE: Duration = Duration::from_millis(10);
/// Readings of the pin that one voltage averages.
const READINGS: usize = 4;
/// The battery's divider halves its voltage on the way to the ADC pin.
const DIVIDER: u32 = 2;

/// Reads the battery and says what changed. A part that fails is unknown in the reading, and
/// its failure is logged once until it recovers.
pub struct Monitor {
    /// None if the meter could not be set up, which `open` logged.
    meter: Option<Meter>,
    adc_errors: Streak,
    charger_errors: Streak,
    /// The voltage last read, which a check of the charger alone logs beside the status.
    millivolts: Option<u16>,
    /// The status last logged at info.
    logged: Option<Status>,
}

impl Monitor {
    pub fn new(meter: Option<Meter>) -> Self {
        Monitor {
            meter,
            adc_errors: Streak::new(NOTE_EVERY),
            charger_errors: Streak::new(NOTE_EVERY),
            millivolts: None,
            logged: None,
        }
    }

    /// Checks that the charger is the part the board has.
    pub fn check_charger<B: I2c>(&mut self, i2c: &mut B) {
        match sy6974b::read_part(i2c) {
            Ok(PART_NUMBER) => log::debug!("battery: charger part number {PART_NUMBER:#x}"),
            Ok(other) => log::warn!(
                "battery: charger part number {other:#x}, expected {PART_NUMBER:#x}; \
                 reading it as a SY6974B anyway"
            ),
            Err(e) => log::warn!("battery: charger part number: {e:?}"),
        }
    }

    /// Takes a reading: the voltage and the charger's status.
    pub fn read<B: I2c>(&mut self, i2c: &mut B) -> Battery {
        let millivolts = match self.meter.as_mut().map(Meter::millivolts) {
            None => None,
            Some(Ok(Some(mv))) => {
                if let Some(n) = self.adc_errors.recovered() {
                    log::info!("battery: voltage reading again after {n} errors");
                }
                Some(mv)
            }
            Some(Ok(None)) => {
                self.adc_failed(&"voltage out of range");
                None
            }
            Some(Err(e)) => {
                self.adc_failed(&e);
                None
            }
        };
        self.millivolts = millivolts;
        let status = self.status(i2c);
        let reading = Battery {
            percent: millivolts.map(battery::percent),
            charger: status.map(charger),
        };
        self.log(status, reading);
        reading
    }

    /// Checks the charger alone, once a minute: `last` with the charger's status now. The
    /// divider stays off and the voltage is the one last read.
    pub fn check<B: I2c>(&mut self, i2c: &mut B, last: Battery) -> Battery {
        let status = self.status(i2c);
        let reading = battery::with_charger(last, status.map(charger));
        self.log(status, reading);
        reading
    }

    /// Reads the charger's status, none if it could not be read.
    fn status<B: I2c>(&mut self, i2c: &mut B) -> Option<Status> {
        match sy6974b::read_status(i2c) {
            Ok(status) => {
                if let Some(n) = self.charger_errors.recovered() {
                    log::info!("battery: charger reading again after {n} errors");
                }
                Some(status)
            }
            Err(e) => {
                match self.charger_errors.failed(Instant::now()) {
                    Some(Note::First) => log::warn!("battery: charger: {e:?}"),
                    Some(still) => log::warn!("battery: charger still failing, {still}"),
                    None => {}
                }
                None
            }
        }
    }

    fn adc_failed(&mut self, why: &dyn std::fmt::Display) {
        match self.adc_errors.failed(Instant::now()) {
            Some(Note::First) => log::warn!("battery: voltage: {why}"),
            Some(still) => log::warn!("battery: voltage still failing, {still}"),
            None => {}
        }
    }

    /// Routine readings at trace; a change of the charger's state at info.
    fn log(&mut self, status: Option<Status>, reading: Battery) {
        let volts = self.millivolts.map(|mv| f32::from(mv) / 1000.0);
        log::trace!("battery: {reading:?}");
        let Some(status) = status else { return };
        if self.logged == Some(status) {
            return;
        }
        self.logged = Some(status);
        let power = if status.power_good {
            "input power good"
        } else {
            "no input power"
        };
        match volts {
            Some(v) => log::info!("battery: {}, {v:.2} V, {power}", status.charge),
            None => log::info!("battery: {}, voltage unknown, {power}", status.charge),
        }
    }
}

/// What the rules want to know of the charger's status.
fn charger(status: Status) -> Charger {
    Charger {
        charging: matches!(status.charge, Charge::PreCharge | Charge::FastCharge),
        full: status.charge == Charge::Done,
        power_good: status.power_good,
    }
}

/// The ADC pin that reads half the battery's voltage, and the load switch that powers its
/// divider. The switch is off between readings, so the divider does not drain the battery.
pub struct Meter {
    pin: AdcChannelDriver<'static, ADCCH0<ADCU1>, AdcDriver<'static, ADCU1>>,
    switch: PinDriver<'static, Output>,
}

impl Meter {
    pub fn new(
        adc: ADC1<'static>,
        pin: Gpio1<'static>,
        switch: Gpio40<'static>,
    ) -> anyhow::Result<Self> {
        let config = AdcChannelConfig {
            attenuation: DB_12,
            calibration: Calibration::Curve,
            ..Default::default()
        };
        let mut switch = PinDriver::output(switch)?;
        switch.set_low()?;
        Ok(Meter {
            pin: AdcChannelDriver::new(AdcDriver::new(adc)?, pin, &config)?,
            switch,
        })
    }

    /// The battery's voltage in millivolts. `None` when the ADC gives nothing usable.
    fn millivolts(&mut self) -> Result<Option<u16>, EspError> {
        if let Err(e) = self.switch.set_high() {
            // The switch may be half on: try to leave it off.
            let _ = self.switch.set_low();
            return Err(e);
        }
        std::thread::sleep(SETTLE);
        let readings = self.readings();
        // Off again whatever the readings did. A failure to switch off is reported first: the
        // divider would drain the battery.
        self.switch.set_low()?;
        Ok(battery::millivolts(&readings?, DIVIDER))
    }

    fn readings(&mut self) -> Result<[u16; READINGS], EspError> {
        let mut readings = [0; READINGS];
        for reading in &mut readings {
            *reading = self.pin.read()?;
        }
        Ok(readings)
    }
}
