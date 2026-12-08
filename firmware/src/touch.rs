//! The GT911 read on its interrupt line instead of on a timer.

use std::future::{Future, poll_fn};
use std::pin::pin;
use std::task::Poll;
use std::time::{Duration, Instant};

use esp_idf_svc::hal::gpio::{Gpio2, Input, InterruptType, PinDriver, Pull};
use esp_idf_svc::hal::i2c::I2cDriver;
use esp_idf_svc::hal::task::block_on;
use esp_idf_svc::sys::EspError;
use esp_idf_svc::timer::{EspAsyncTimer, EspTaskTimerService};
use gt911::{Gt911, Report, Trigger};

pub struct Touch {
    gt: Gt911,
    int: PinDriver<'static, Input>,
    edge: InterruptType,
    timer: EspAsyncTimer,
}

impl Touch {
    /// Reads the controller's INT mode, logs it, and listens on GPIO 2 for that edge.
    pub fn new(
        i2c: &mut I2cDriver<'static>,
        pin: Gpio2<'static>,
        gt: Gt911,
    ) -> anyhow::Result<Self> {
        let mode = gt
            .trigger(i2c)
            .map_err(|e| anyhow::anyhow!("INT mode: {e:?}"))?;
        // The controller drives INT itself. The pull only holds the idle level if it lets go,
        // so the line makes no edge of its own: high for a falling trigger, low for a rising one.
        let (edge, pull, name) = match mode {
            Trigger::Rising => (InterruptType::PosEdge, Pull::Down, "rising edge"),
            Trigger::Falling => (InterruptType::NegEdge, Pull::Up, "falling edge"),
            Trigger::LowLevel => (InterruptType::LowLevel, Pull::Up, "low level"),
            Trigger::HighLevel => (InterruptType::HighLevel, Pull::Down, "high level"),
        };
        let int = PinDriver::input(pin, pull)?;
        let ms = gt
            .report_ms(i2c)
            .map_err(|e| anyhow::anyhow!("report rate: {e:?}"))?;
        log::info!(
            "touch: GT911 at 0x{:02x}, reports every {ms} ms, INT on GPIO 2 ({name})",
            gt.address
        );
        Ok(Touch {
            gt,
            int,
            edge,
            timer: EspTaskTimerService::new()?.timer_async()?,
        })
    }

    /// Reads the controller once, without waiting, and stamps a report with the time of the read.
    /// For reads between the chunks of a panel load.
    #[expect(dead_code, reason = "no caller reads between load chunks yet")]
    pub fn try_next(&self, i2c: &mut I2cDriver<'static>) -> Result<Option<Stamped>, TouchError> {
        read(&self.gt, i2c)
    }

    /// Waits up to `timeout` for the interrupt, then reads the report; `None` when nothing is
    /// ready. The wait is armed before the first read, so a report that is already pending is
    /// read at once and one that arrives during the read raises the next wait. A timeout reads
    /// once more, which catches an edge that came while no wait was armed.
    pub fn next(
        &mut self,
        i2c: &mut I2cDriver<'static>,
        timeout: Duration,
    ) -> Result<Option<Stamped>, TouchError> {
        let Touch {
            gt,
            int,
            edge,
            timer,
        } = self;
        block_on(async {
            let mut wait = pin!(int.wait_for(*edge));
            // Polling once arms the interrupt (an already-active level completes here).
            if let Poll::Ready(r) = poll_fn(|cx| Poll::Ready(wait.as_mut().poll(cx))).await {
                r?;
                return read(gt, i2c);
            }
            if let Some(report) = read(gt, i2c)? {
                return Ok(Some(report));
            }
            let mut limit = pin!(timer.after(timeout));
            poll_fn(|cx| {
                if let Poll::Ready(r) = wait.as_mut().poll(cx) {
                    return Poll::Ready(r);
                }
                limit.as_mut().poll(cx)
            })
            .await?;
            read(gt, i2c)
        })
    }
}

fn read(gt: &Gt911, i2c: &mut I2cDriver<'static>) -> Result<Option<Stamped>, TouchError> {
    match gt.poll(i2c).map_err(TouchError::I2c)? {
        Report::Nothing => Ok(None),
        report => Ok(Some((report, Instant::now()))),
    }
}

/// A report and when it was read.
pub type Stamped = (Report, Instant);

#[derive(Debug)]
pub enum TouchError {
    Esp(#[allow(dead_code)] EspError),
    I2c(#[allow(dead_code)] esp_idf_svc::hal::i2c::I2cError),
}

impl From<EspError> for TouchError {
    fn from(e: EspError) -> Self {
        TouchError::Esp(e)
    }
}
