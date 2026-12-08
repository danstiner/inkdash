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
    /// When the interrupt behind the last report fired.
    pub woke: Instant,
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
            woke: Instant::now(),
        })
    }

    /// Waits for the interrupt, then reads the report; `None` when `timeout` passes first.
    /// A timeout reads the controller once too, so a report whose edge came while the last
    /// one was being read is not lost.
    pub fn next(
        &mut self,
        i2c: &mut I2cDriver<'static>,
        timeout: Duration,
    ) -> Result<Option<Report>, TouchError> {
        let fired = block_on(async {
            let wait = self.int.wait_for(self.edge);
            let limit = self.timer.after(timeout);
            let (mut wait, mut limit) = (pin!(wait), pin!(limit));
            poll_fn(|cx| {
                if let Poll::Ready(r) = wait.as_mut().poll(cx) {
                    return Poll::Ready(r.map(|()| true));
                }
                limit.as_mut().poll(cx).map(|r| r.map(|()| false))
            })
            .await
        })?;
        if fired {
            self.woke = Instant::now();
        }
        match self.gt.poll(i2c).map_err(TouchError::I2c)? {
            Report::Nothing => Ok(None),
            report => Ok(Some(report)),
        }
    }
}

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
