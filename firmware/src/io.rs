//! The I/O thread: the main task, pinned to core 0, owns the I2C bus. It reads the touch
//! controller on its interrupt and the temperature sensor on a schedule, and hands both to the
//! UI thread, which never touches the bus.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use esp_idf_svc::hal::cpu;
use esp_idf_svc::hal::gpio::AnyInputPin;
use esp_idf_svc::hal::i2c::I2cDriver;
use esp_idf_svc::hal::task::asynch::Notification;
use esp_idf_svc::sys;
use gt911::Gt911;

use crate::touch::{Stamped, Stats, Touch};

/// Above Wi-Fi's 23: a late touch is felt, and Wi-Fi tolerates a few milliseconds. The task
/// sleeps on the touch interrupt and runs a few short I2C transfers per wake.
const PRIORITY: u32 = 24;
const _: () = assert!(PRIORITY < sys::configMAX_PRIORITIES);
/// The GT911 reports every 10 ms.
const REPORT_MS: usize = 10;
/// The longest the UI thread goes without taking reports: a cold whole-screen draw (1.56 s in
/// the bench) and its 0.44 s load, rounded up.
const LONGEST_BUSY_MS: usize = 2_000;
/// That many reports (200) rounded up to a power of two. A report that finds the queue full is
/// dropped, the newest; a dropped tail doesn't split a touch, for the gestures' clock is the
/// time listened, not the stamps.
pub const QUEUE: usize = (LONGEST_BUSY_MS / REPORT_MS).next_power_of_two();
/// The sensor is read this often.
const EVERY: Duration = Duration::from_secs(60);
/// A reading that failed is tried again after this.
const RETRY_AFTER: Duration = Duration::from_millis(50);
const RETRIES: u8 = 2;
const ERROR_EVERY: Duration = Duration::from_secs(1);

/// What the UI thread's bring-up hands the I/O thread.
pub struct Parts {
    pub i2c: I2cDriver<'static>,
    pub gt: Gt911,
    pub pin: AnyInputPin<'static>,
}

/// State shared between the UI and I/O threads.
struct Shared {
    /// The latest reading and when it was taken.
    celsius: Mutex<Option<(f32, Instant)>>,
    asked: AtomicBool,
    /// Wakes the thread when the UI asks, so it sleeps until the edge or its next deadline.
    wake: Notification,
    /// Reports in the queue, and the most there have been, for the taps run.
    queued: AtomicUsize,
    deepest: AtomicUsize,
    dropped_total: AtomicU32,
    stats: Stats,
}

/// The UI thread's end of the report queue and the shared state: it takes reports and asks for
/// readings.
pub struct Io {
    reports: Receiver<Stamped>,
    shared: Arc<Shared>,
}

/// The I/O thread's end of the report queue and the shared state: it sends reports and readings.
pub struct Worker {
    reports: SyncSender<Stamped>,
    shared: Arc<Shared>,
    warned: Option<Instant>,
}

pub fn pair() -> (Io, Worker) {
    let (tx, rx) = sync_channel(QUEUE);
    let shared = Arc::new(Shared {
        celsius: Mutex::new(None),
        asked: AtomicBool::new(false),
        wake: Notification::new(),
        queued: AtomicUsize::new(0),
        deepest: AtomicUsize::new(0),
        dropped_total: AtomicU32::new(0),
        stats: Stats::default(),
    });
    (
        Io {
            reports: rx,
            shared: shared.clone(),
        },
        Worker {
            reports: tx,
            shared,
            warned: None,
        },
    )
}

impl Io {
    /// Waits up to `timeout` for a report.
    pub fn next(&self, timeout: Duration) -> Option<Stamped> {
        match self.reports.recv_timeout(timeout) {
            Ok(report) => {
                self.shared.queued.fetch_sub(1, Ordering::Relaxed);
                Some(report)
            }
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => {
                std::thread::sleep(timeout);
                None
            }
        }
    }

    /// The oldest report waiting, if any.
    pub fn try_next(&self) -> Option<Stamped> {
        let report = self.reports.try_recv().ok()?;
        self.shared.queued.fetch_sub(1, Ordering::Relaxed);
        Some(report)
    }

    /// The latest reading and when it was taken.
    pub fn celsius(&self) -> Option<(f32, Instant)> {
        *self
            .shared
            .celsius
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    /// Asks for a reading now, which the thread takes at once unless the sensor has just failed.
    pub fn ask(&self) {
        self.shared.asked.store(true, Ordering::Relaxed);
        self.shared.wake.notify_lsb();
    }

    /// For the taps run: the most reports that waited at once, the reports dropped, the longest
    /// time from a wake to the end of its read in microseconds, and the cores that read.
    #[cfg(feature = "taps")]
    pub fn stats(&self) -> (usize, u32, u32, u8) {
        let s = &self.shared;
        (
            s.deepest.load(Ordering::Relaxed),
            s.dropped_total.load(Ordering::Relaxed),
            s.stats.longest_us.load(Ordering::Relaxed),
            s.stats.cores.load(Ordering::Relaxed),
        )
    }
}

impl Worker {
    /// Runs on the main task, which ESP-IDF pins to core 0 (`CONFIG_ESP_MAIN_TASK_AFFINITY`):
    /// the touch interrupt is installed from here, so its handler runs there.
    pub fn run(mut self, parts: Parts) -> ! {
        let Parts { mut i2c, gt, pin } = parts;
        // SAFETY: a null handle names the calling task, and the priority is below
        // configMAX_PRIORITIES (asserted above).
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
        let shared = self.shared.clone();
        // The first reading is taken now, so the UI has one before the first minute is out.
        let mut sht = Sht::Start(Instant::now(), 0);
        let mut last_error: Option<Instant> = None;
        loop {
            let wait = sht.deadline().saturating_duration_since(Instant::now());
            match touch.next(&mut i2c, wait, &shared.wake, &shared.stats) {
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

    fn send(&mut self, report: Stamped) {
        let s = &self.shared;
        let depth = s.queued.fetch_add(1, Ordering::Relaxed) + 1;
        s.deepest.fetch_max(depth, Ordering::Relaxed);
        if self.reports.try_send(report).is_err() {
            s.queued.fetch_sub(1, Ordering::Relaxed);
            s.dropped_total.fetch_add(1, Ordering::Relaxed);
            if self.warned.is_none_or(|t| t.elapsed() >= ERROR_EVERY) {
                self.warned = Some(Instant::now());
                let n = s.dropped_total.load(Ordering::Relaxed);
                log::warn!("touch: the UI thread is behind; {n} reports dropped so far");
            }
        }
    }

    /// Moves the sensor's reading on when its time has come.
    fn step(&self, sht: Sht, i2c: &mut I2cDriver<'static>) -> Sht {
        let now = Instant::now();
        let asked = self.shared.asked.swap(false, Ordering::Relaxed);
        let sht = match sht {
            // A sensor that has just failed is not asked again before its next turn.
            Sht::Idle(at, failed) if (asked && !failed) || now >= at => Sht::Start(now, 0),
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
                Sht::Idle(now + EVERY, true)
            }
        };
        match sht {
            Sht::Idle(..) => sht,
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
                    #[cfg(feature = "bench")]
                    stack();
                    Sht::Idle(now + EVERY, false)
                }
                Err(e) => failed(tries, &e),
            },
        }
    }
}

/// Where the sensor is: waiting for its time (and whether its last reading failed), about to
/// start, or measuring. The `u8` counts the retries made.
#[derive(Clone, Copy)]
enum Sht {
    Idle(Instant, bool),
    Start(Instant, u8),
    Measuring(Instant, u8),
}

impl Sht {
    /// When the sensor next needs the bus.
    fn deadline(self) -> Instant {
        match self {
            Sht::Idle(at, _) | Sht::Start(at, _) => at,
            Sht::Measuring(since, _) => since + Duration::from_millis(sht4x::MEASURE_MS.into()),
        }
    }
}

/// Logs the most of the main task's stack used so far.
#[cfg(feature = "bench")]
fn stack() {
    // SAFETY: a null handle asks for the calling task's own high-water mark.
    let free = unsafe { sys::uxTaskGetStackHighWaterMark(std::ptr::null_mut()) } as usize;
    let size = sys::CONFIG_ESP_MAIN_TASK_STACK_SIZE as usize;
    log::info!(
        "stack: io thread, {size} bytes, high-water {} bytes used, {free} free",
        size.saturating_sub(free)
    );
}
