//! The GT911 read on its interrupt line instead of on a timer.

use std::future::{Future, poll_fn};
use std::pin::pin;
#[cfg(feature = "taps")]
use std::sync::atomic::{AtomicU32, Ordering};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use esp_idf_svc::hal::gpio::{AnyInputPin, Input, InterruptType, Pin, PinDriver, Pull};
use esp_idf_svc::hal::i2c::I2cDriver;
use esp_idf_svc::hal::task::asynch::Notification;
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
    /// Reads the controller's INT mode, logs it, and listens on `pin` for that edge.
    pub fn new(
        i2c: &mut I2cDriver<'static>,
        pin: AnyInputPin<'static>,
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
        let number = pin.pin();
        let int = PinDriver::input(pin, pull)?;
        log::info!(
            "GT911 ready at 0x{:02x}, INT on GPIO {number} ({name})",
            gt.address
        );
        Ok(Touch {
            gt,
            int,
            edge,
            timer: EspTaskTimerService::new()?.timer_async()?,
        })
    }

    /// Waits up to `timeout` for the interrupt or a `wake`, then reads the report; `None` when
    /// nothing is ready. The wait is armed before the first read, so a report that is already
    /// pending is read at once and one that arrives during the read raises the next wait. A
    /// timeout reads once more, which catches an edge that came while no wait was armed. A report
    /// is stamped as the task wakes, before the transfers.
    pub fn next(
        &mut self,
        i2c: &mut I2cDriver<'static>,
        timeout: Duration,
        wake: &Notification,
        stats: &Stats,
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
                return read(gt, i2c, stats);
            }
            if let Some(report) = read(gt, i2c, stats)? {
                return Ok(Some(report));
            }
            let mut limit = pin!(timer.after(timeout));
            poll_fn(|cx| {
                if let Poll::Ready(r) = wait.as_mut().poll(cx) {
                    return Poll::Ready(r);
                }
                poll_wake_or_limit(cx, wake, limit.as_mut())
            })
            .await?;
            read(gt, i2c, stats)
        })
    }
}

/// The wait for a board without a touch controller: a timeout or a `wake`, with no bus read.
pub struct Pause {
    timer: EspAsyncTimer,
}

impl Pause {
    pub fn new() -> Result<Self, EspError> {
        Ok(Pause {
            timer: EspTaskTimerService::new()?.timer_async()?,
        })
    }

    /// Waits up to `timeout`, or until a `wake`.
    pub fn wait(&mut self, timeout: Duration, wake: &Notification) {
        let mut limit = pin!(self.timer.after(timeout));
        let _ = block_on(poll_fn(|cx| poll_wake_or_limit(cx, wake, limit.as_mut())));
    }
}

/// Ready when the `wake` fires or the timeout `limit` ends, whichever is first. Both waits end
/// through this one poll.
fn poll_wake_or_limit(
    cx: &mut Context<'_>,
    wake: &Notification,
    limit: std::pin::Pin<&mut impl Future<Output = Result<(), EspError>>>,
) -> Poll<Result<(), EspError>> {
    if wake.poll_wait(cx).is_ready() {
        return Poll::Ready(Ok(()));
    }
    limit.poll(cx)
}

/// For the taps run: the longest time from a wake to the end of its read.
#[derive(Default)]
pub struct Stats {
    #[cfg(feature = "taps")]
    pub longest_us: AtomicU32,
}

fn read(
    gt: &Gt911,
    i2c: &mut I2cDriver<'static>,
    stats: &Stats,
) -> Result<Option<Stamped>, TouchError> {
    let at = Instant::now();
    let report = gt.poll(i2c).map_err(TouchError::I2c)?;
    #[cfg(feature = "taps")]
    {
        let us = at.elapsed().as_micros().min(u128::from(u32::MAX)) as u32;
        stats.longest_us.fetch_max(us, Ordering::Relaxed);
    }
    #[cfg(not(feature = "taps"))]
    let _ = stats;
    match report {
        Report::Nothing => Ok(None),
        report => Ok(Some((report, at))),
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
