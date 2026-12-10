//! The I/O thread: the main task, pinned to core 0, owns the I2C bus. It reads the touch
//! controller on its interrupt and the temperature sensor on a schedule, and hands both to the
//! UI thread, which never touches the bus.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use esp_idf_svc::hal::cpu;
use esp_idf_svc::hal::gpio::AnyInputPin;
use esp_idf_svc::hal::i2c::I2cDriver;
use esp_idf_svc::sys;
use gt911::Gt911;

use crate::touch::{Stamped, Touch};

/// Above Wi-Fi's task at 23 (the highest FreeRTOS gives a task is 24). This task sleeps on the
/// touch interrupt and runs a few short I2C transfers when it wakes.
const PRIORITY: u32 = 24;
/// Reports waiting for the UI thread; the thread drops one that finds the queue full.
const QUEUE: usize = 128;
/// The sensor is read this often.
const EVERY: Duration = Duration::from_secs(60);
/// A reading that failed is tried again after this, twice.
const RETRY_AFTER: Duration = Duration::from_millis(50);
const RETRIES: u8 = 2;
/// The longest the thread waits for the interrupt, so a request from the UI is seen.
const ASK_EVERY: Duration = Duration::from_secs(1);
const ERROR_EVERY: Duration = Duration::from_secs(1);

/// What the I/O thread needs from the UI thread's bring-up: the bus and the touch controller.
pub struct Parts {
    pub i2c: I2cDriver<'static>,
    pub gt: Gt911,
    pub pin: AnyInputPin<'static>,
}

struct Shared {
    /// The latest reading and when it was taken.
    celsius: Mutex<Option<(f32, Instant)>>,
    asked: AtomicBool,
}

/// The UI thread's end: reports, and the latest temperature.
pub struct Io {
    reports: Receiver<Stamped>,
    shared: Arc<Shared>,
}

/// The I/O thread's end.
pub struct Worker {
    reports: SyncSender<Stamped>,
    shared: Arc<Shared>,
}

pub fn pair() -> (Io, Worker) {
    let (tx, rx) = sync_channel(QUEUE);
    let shared = Arc::new(Shared {
        celsius: Mutex::new(None),
        asked: AtomicBool::new(false),
    });
    (
        Io {
            reports: rx,
            shared: shared.clone(),
        },
        Worker {
            reports: tx,
            shared,
        },
    )
}

impl Io {
    /// Waits up to `timeout` for a report; `None` when there was none. The stamp is the time
    /// the I/O thread read it.
    pub fn next(&self, timeout: Duration) -> Option<Stamped> {
        match self.reports.recv_timeout(timeout) {
            Ok(report) => Some(report),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => {
                std::thread::sleep(timeout);
                None
            }
        }
    }

    /// The oldest report waiting, if any.
    pub fn try_next(&self) -> Option<Stamped> {
        self.reports.try_recv().ok()
    }

    /// The latest temperature reading and when it was taken, without waiting.
    pub fn celsius(&self) -> Option<(f32, Instant)> {
        *self
            .shared
            .celsius
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    /// Asks for a reading now; the thread takes it within a second.
    pub fn ask(&self) {
        self.shared.asked.store(true, Ordering::Relaxed);
    }
}

impl Worker {
    /// Runs on the main task: raises its priority and serves the bus for good. The task is
    /// pinned to core 0 by ESP-IDF's default, and the interrupt is installed from here, so its
    /// handler runs there.
    pub fn run(self, parts: Parts) -> ! {
        let Parts { mut i2c, gt, pin } = parts;
        // SAFETY: a null handle names the calling task, and the priority is below
        // configMAX_PRIORITIES (25).
        unsafe { sys::vTaskPrioritySet(std::ptr::null_mut(), PRIORITY) };
        // SAFETY: a null handle names the calling task.
        let priority = unsafe { sys::uxTaskPriorityGet(std::ptr::null_mut()) };
        log::info!("io: core {:?}, priority {priority}", cpu::core());
        let mut touch = match Touch::new(&mut i2c, pin, gt) {
            Ok(touch) => touch,
            Err(e) => {
                log::error!("touch: {e:?}");
                crate::idle();
            }
        };
        let mut sht = Sht::Idle(Instant::now() + EVERY);
        let mut last_error: Option<Instant> = None;
        loop {
            let wait = sht.deadline().saturating_duration_since(Instant::now());
            match touch.next(&mut i2c, wait.min(ASK_EVERY)) {
                Ok(Some(report)) => self.send(report),
                Ok(None) => {}
                Err(e) => {
                    if last_error.is_none_or(|t| t.elapsed() >= ERROR_EVERY) {
                        last_error = Some(Instant::now());
                        log::error!("touch: {e:?}");
                    }
                    // A failing bus returns at once; do not spin on it.
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
            sht = self.step(sht, &mut i2c);
        }
    }

    fn send(&self, report: Stamped) {
        #[cfg(feature = "taps")]
        crate::bench::log_report(&report);
        if self.reports.try_send(report).is_err() {
            log::warn!("touch: the UI thread is behind; a report dropped");
        }
    }

    /// Moves the sensor's reading on when its time has come.
    fn step(&self, sht: Sht, i2c: &mut I2cDriver<'static>) -> Sht {
        let now = Instant::now();
        let asked = self.shared.asked.swap(false, Ordering::Relaxed);
        let sht = match sht {
            Sht::Idle(at) if asked || now >= at => Sht::Start(now, 0),
            other => other,
        };
        if now < sht.deadline() {
            return sht;
        }
        let failed = |tries: u8, e: &dyn std::fmt::Debug| {
            if tries < RETRIES {
                log::warn!("temperature: retry {}: {e:?}", tries + 1);
                Sht::Start(now + RETRY_AFTER, tries + 1)
            } else {
                log::error!("temperature: {e:?}; keeping the last reading");
                Sht::Idle(now + EVERY)
            }
        };
        match sht {
            Sht::Idle(_) => sht,
            Sht::Start(_, tries) => match sht4x::start(i2c) {
                Ok(()) => Sht::Measuring(now, tries),
                Err(e) => failed(tries, &e),
            },
            // Touch was served while the sensor measured.
            Sht::Measuring(_, tries) => match sht4x::finish(i2c) {
                Ok(c) => {
                    *self
                        .shared
                        .celsius
                        .lock()
                        .unwrap_or_else(|e| e.into_inner()) = Some((c, now));
                    log::info!("temperature: {c:.1} C");
                    stack();
                    Sht::Idle(now + EVERY)
                }
                Err(e) => failed(tries, &e),
            },
        }
    }
}

/// Where the sensor is: waiting for its time, to be asked, or measuring. The `u8` counts the
/// retries made.
#[derive(Clone, Copy)]
enum Sht {
    Idle(Instant),
    Start(Instant, u8),
    Measuring(Instant, u8),
}

impl Sht {
    /// When the sensor next needs the bus.
    fn deadline(self) -> Instant {
        match self {
            Sht::Idle(at) | Sht::Start(at, _) => at,
            Sht::Measuring(since, _) => since + Duration::from_millis(sht4x::MEASURE_MS.into()),
        }
    }
}

/// Logs the most of the main task's stack used so far.
fn stack() {
    // SAFETY: a null handle asks for the calling task's own high-water mark.
    let free = unsafe { sys::uxTaskGetStackHighWaterMark(std::ptr::null_mut()) } as usize;
    let size = sys::CONFIG_ESP_MAIN_TASK_STACK_SIZE as usize;
    log::info!(
        "stack: io thread, {size} bytes, high-water {} bytes used, {free} free",
        size.saturating_sub(free)
    );
}
