//! The I/O thread: the main task, pinned to core 0, owns the I2C bus. It reads the touch
//! controller on its interrupt, and the temperature sensor and the battery on schedules, and hands
//! them to the UI thread, which never touches the bus.

use std::future::{Future, poll_fn};
use std::pin::{Pin, pin};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use battery::{Battery, Mark, MarkState};
use embedded_hal::i2c::I2c;
use esp_idf_svc::hal::cpu;
use esp_idf_svc::hal::gpio::AnyInputPin;
use esp_idf_svc::hal::i2c::{I2cDriver, I2cError};
use esp_idf_svc::hal::task::asynch::Notification;
use esp_idf_svc::hal::task::block_on;
use esp_idf_svc::sys::{self, EspError};
use esp_idf_svc::timer::{EspAsyncTimer, EspTaskTimerService};
use gt911::Gt911;
use link::{NOTE_EVERY, Note, Streak};
use render::{Mailbox, Queue};
use sht4x::schedule::{Schedule, Step};

use crate::gauge::{self, Monitor};
use crate::live::{RESPONSE_DATA_BYTES, Update};
use crate::touch::{Stamped, Stats, Touch};

/// Above Wi-Fi's 23: a late touch is felt, and Wi-Fi tolerates a few milliseconds. The task
/// sleeps on the touch interrupt, when there is one, and runs a few short I2C transfers per wake.
const PRIORITY: u32 = 24;
const _: () = assert!(PRIORITY < sys::configMAX_PRIORITIES);
/// 128 holds 1.28 s of reports at one per 10 ms; past that the oldest are dropped and counted.
pub const QUEUE: usize = 128;
const ERROR_EVERY: Duration = Duration::from_secs(1);

/// State shared between the UI and I/O threads.
struct Shared {
    /// The latest reading and when it was taken.
    celsius: Mutex<Option<(f32, Instant)>>,
    /// The latest battery reading, none before the first.
    battery: Mutex<Option<Battery>>,
    /// What the battery mark shows of the latest reading (`Mark::pack`). The I/O thread wakes the
    /// UI loop only when this changes, not at each reading.
    mark: AtomicU8,
    /// Whether the battery is low (`battery::low`), so the empty-battery screen shows.
    low_battery: AtomicBool,
    asked: AtomicBool,
    /// Wakes the thread when the UI asks, so it sleeps until the touch interrupt (when there is
    /// one) or its next deadline.
    wake: Notification,
    /// Touch reports, oldest first.
    reports: Queue<Stamped>,
    /// What the link thread last posted, for the UI loop.
    mail: Mailbox<Update>,
    /// The cookbook or recipe the link heard last, as its frame's bytes, for the UI loop to take
    /// when its request ends.
    response_data: Mailbox<Vec<u8>>,
    /// Whether the dashboard says the add-on is out of reach. Beside the mailbox because a post
    /// must carry a whole `Update`, which the watcher has not got.
    offline: AtomicBool,
    /// Whether an update is being fetched or installed, which the tray says with an icon.
    updating: AtomicBool,
    /// Whether the link thread is about to restart the device for an update: the UI loop shows
    /// the update pop-up.
    restarting: AtomicBool,
    /// Whether the UI says the device is in use: an update waits.
    in_use: AtomicBool,
    stats: Stats,
}

impl Shared {
    fn latest_battery(&self) -> Option<Battery> {
        *self.battery.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The UI thread's end of the report queue and the shared state: it takes reports and asks for
/// readings.
pub struct Io {
    shared: Arc<Shared>,
}

/// A cloneable handle on the shared state, for the link and update threads: it wakes or posts to
/// the UI loop, sets the offline and updating marks, and reads the battery.
#[derive(Clone)]
pub struct Handle {
    shared: Arc<Shared>,
}

impl Handle {
    /// Wakes the UI loop with nothing new to show: it runs, and takes what it finds.
    pub fn wake(&self) {
        self.shared.reports.wake();
    }

    /// Fills the mailbox, replacing a post the UI has not taken, and wakes the UI loop. The
    /// wake takes no place in the report queue, so it never costs a touch report.
    pub fn post(&self, fill: impl FnOnce(&mut Update)) {
        self.shared.mail.post(fill);
        self.shared.reports.wake();
    }

    /// Keeps a cookbook's or a recipe's frame for the UI loop, in the place of one it has not
    /// taken. It wakes nothing: the response that follows the frame does.
    pub fn post_response_data(&self, frame: &[u8]) {
        self.shared.response_data.post(|held| {
            held.clear();
            // The buffers that pass through here were all made with this room.
            if frame.len() > RESPONSE_DATA_BYTES {
                log::warn!(
                    "dropped a frame of {} bytes: over {RESPONSE_DATA_BYTES}",
                    frame.len()
                );
                return;
            }
            held.extend_from_slice(frame);
        });
    }
}

impl Handle {
    /// The latest battery reading, or `None` before the first. Within a reading, the percent is
    /// `None` when the voltage could not be read, and the charger when it could not be read.
    pub fn battery(&self) -> Option<Battery> {
        self.shared.latest_battery()
    }

    pub fn plugged_in(&self) -> bool {
        link::plugged_in(self.battery())
    }

    /// Whether the device is in use, as the UI loop last said.
    pub fn in_use(&self) -> bool {
        self.shared.in_use.load(Ordering::Acquire)
    }

    /// Says whether the add-on is out of reach, and wakes the UI loop if that changed.
    pub fn set_offline(&self, offline: bool) {
        if self.shared.offline.swap(offline, Ordering::AcqRel) != offline {
            self.shared.reports.wake();
        }
    }

    /// Says whether an update is under way, and wakes the UI loop if that changed: the icon
    /// comes or goes as one small update.
    pub fn set_updating(&self, updating: bool) {
        if self.shared.updating.swap(updating, Ordering::AcqRel) != updating {
            self.shared.reports.wake();
        }
    }

    /// Says that a restart for an update comes next, and wakes the UI loop.
    pub fn set_restarting(&self) {
        self.shared.restarting.store(true, Ordering::Release);
        self.shared.reports.wake();
    }

    /// Ends the mark with no wake and says whether it was on. The caller posts after it, so the
    /// UI takes both at once.
    pub fn clear_offline(&self) -> bool {
        self.shared.offline.swap(false, Ordering::AcqRel)
    }
}

/// The I/O thread's end of the report queue and the shared state: it sends reports and readings.
pub struct Worker {
    shared: Arc<Shared>,
    warned: Option<Instant>,
    sensor: Streak,
}

pub fn pair() -> (Io, Worker) {
    let shared = Arc::new(Shared {
        celsius: Mutex::new(None),
        battery: Mutex::new(None),
        mark: AtomicU8::new(Mark::pack(None)),
        low_battery: AtomicBool::new(false),
        asked: AtomicBool::new(false),
        wake: Notification::new(),
        reports: Queue::new(QUEUE),
        mail: Mailbox::new(Update::new()),
        response_data: Mailbox::new(Vec::with_capacity(RESPONSE_DATA_BYTES)),
        offline: AtomicBool::new(false),
        updating: AtomicBool::new(false),
        restarting: AtomicBool::new(false),
        in_use: AtomicBool::new(false),
        stats: Stats::default(),
    });
    (
        Io {
            shared: shared.clone(),
        },
        Worker {
            shared,
            warned: None,
            sensor: Streak::new(NOTE_EVERY),
        },
    )
}

impl Io {
    /// A handle for the link and update threads.
    pub fn handle(&self) -> Handle {
        Handle {
            shared: self.shared.clone(),
        }
    }

    /// Swaps the link's last post for `into`, if there is one the UI has not taken.
    pub fn take_update(&self, into: &mut Update) -> bool {
        self.shared.mail.take(into)
    }

    /// Swaps the cookbook or recipe the link heard last for `into`, if one came since the last
    /// take. `into` was made with room for `RESPONSE_DATA_BYTES`.
    pub fn take_response_data(&self, into: &mut Vec<u8>) -> bool {
        self.shared.response_data.take(into)
    }

    /// Whether the add-on is out of reach, as the watcher last said.
    pub fn offline(&self) -> bool {
        self.shared.offline.load(Ordering::Acquire)
    }

    /// Whether an update is under way, as the link thread last said.
    pub fn updating(&self) -> bool {
        self.shared.updating.load(Ordering::Acquire)
    }

    /// Says whether the device is in use, so that an update's restart waits.
    pub fn set_in_use(&self, in_use: bool) {
        self.shared.in_use.store(in_use, Ordering::Release);
    }

    /// Whether the link thread is about to restart the device for an update.
    pub fn restarting(&self) -> bool {
        self.shared.restarting.load(Ordering::Acquire)
    }

    /// Waits up to `timeout` for a report or the link's wake, which ends the wait with `None`.
    pub fn next(&self, timeout: Duration) -> Option<Stamped> {
        self.shared.reports.pop_wait(timeout)
    }

    /// The oldest report waiting, if any.
    pub fn try_next(&self) -> Option<Stamped> {
        self.shared.reports.pop()
    }

    /// The latest reading and when it was taken.
    pub fn celsius(&self) -> Option<(f32, Instant)> {
        *self
            .shared
            .celsius
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    /// The latest battery reading, or `None` before the first. Within a reading, the percent is
    /// `None` when the voltage could not be read, and the charger when it could not be read.
    #[expect(dead_code, reason = "no screen reads the battery yet")]
    pub fn battery(&self) -> Option<Battery> {
        self.shared.latest_battery()
    }

    /// What the battery mark shows: none until the first reading, and while the percent is
    /// unknown.
    pub fn mark(&self) -> Option<Mark> {
        Mark::unpack(self.shared.mark.load(Ordering::Acquire))
    }

    /// Whether the battery is low and unplugged, so that the empty-battery screen shows.
    pub fn low_battery(&self) -> bool {
        self.shared.low_battery.load(Ordering::Acquire)
    }

    /// Asks for a reading now, which the thread takes at once unless the sensor has just
    /// failed: then the reading starts when its backoff ends.
    pub fn ask(&self) {
        self.shared.asked.store(true, Ordering::Relaxed);
        self.shared.wake.notify_lsb();
    }

    /// For the taps run: the most reports that waited at once, the reports dropped, the longest
    /// time from a wake to the end of its read in microseconds.
    #[cfg(feature = "taps")]
    pub fn stats(&self) -> (usize, u32, u32) {
        let s = &self.shared;
        let (dropped, deepest) = s.reports.stats();
        (deepest, dropped, s.stats.longest_us.load(Ordering::Relaxed))
    }
}

impl Worker {
    /// Runs on the main task, which ESP-IDF pins to core 0 (`CONFIG_ESP_MAIN_TASK_AFFINITY`):
    /// the touch interrupt is installed from here, so its handler runs there. Without a touch
    /// controller the thread still runs the sensor and battery schedules. If the controller is
    /// found but fails to start, touch stays off until a restart: there is no retry.
    pub fn run(
        mut self,
        mut i2c: I2cDriver<'static>,
        found: Result<(Gt911, AnyInputPin<'static>), gt911::Error<I2cError>>,
        mut battery: Monitor,
    ) -> ! {
        // SAFETY: a null handle names the calling task, and the priority is below
        // configMAX_PRIORITIES (asserted above).
        unsafe { sys::vTaskPrioritySet(std::ptr::null_mut(), PRIORITY) };
        // SAFETY: a null handle names the calling task.
        let priority = unsafe { sys::uxTaskPriorityGet(std::ptr::null_mut()) };
        log::info!("io thread on core {:?}, priority {priority}", cpu::core());
        // One timer serves every wait of this thread; without it the thread cannot keep its
        // schedule, so it idles.
        let mut timer = match EspTaskTimerService::new().and_then(|service| service.timer_async()) {
            Ok(timer) => timer,
            Err(e) => {
                log::error!("io thread timer: {e:?}");
                crate::idle();
            }
        };
        let mut touch = start_touch(&mut i2c, found);
        let shared = self.shared.clone();
        // The first reading is taken now, so the UI has one before the first minute is out.
        let epoch = Instant::now();
        let mut sht = Schedule::new(Duration::ZERO);
        let mut failing = Streak::new(NOTE_EVERY);
        let mut waiting = Streak::new(NOTE_EVERY);
        // The battery is read now too, after a check that the charger is the part we expect.
        battery.check_charger(&mut i2c);
        let mut battery_due = Duration::ZERO;
        let mut plug = link::PlugWatcher::default();
        // What the battery mark's rules keep between readings.
        let mut marks = MarkState::default();
        loop {
            let due = sht
                .deadline()
                .min(battery_due)
                .saturating_sub(epoch.elapsed());
            match &mut touch {
                Some(touch) => {
                    match touch.next(&mut i2c, &mut timer, due, &shared.wake, &shared.stats) {
                        Ok(report) => {
                            if let Some(n) = failing.recovered() {
                                log::info!("touch working again after {n} errors");
                            }
                            if let Some(report) = report {
                                self.send(report);
                            }
                        }
                        Err(e) => {
                            match failing.failed(Instant::now()) {
                                Some(Note::First) => log::error!("touch: {e:?}"),
                                Some(still) => log::error!("touch still failing, {still}"),
                                None => {}
                            }
                            // A failing bus returns at once; do not spin on it.
                            std::thread::sleep(Duration::from_millis(10));
                        }
                    }
                }
                None => wait(&mut timer, due, &shared.wake, &mut waiting),
            }
            let (next, sensor_turn) = self.step(sht, &mut i2c, epoch);
            sht = next;
            let now = epoch.elapsed();
            if now >= battery_due {
                let reading = battery.read(&mut i2c);
                self.keep(reading);
                self.watch_plug(&mut plug, &reading);
                self.show_battery(&mut marks, &reading);
                battery_due = now + gauge::EVERY;
            } else if sensor_turn {
                // The charger's status rides the start of the sensor's cycle, once a cycle.
                let last = (*shared.battery.lock().unwrap_or_else(|e| e.into_inner())).unwrap_or(
                    Battery {
                        percent: None,
                        charger: None,
                    },
                );
                let mut reading = battery.check(&mut i2c, last);
                // The kept percent may be from while charging, when the voltage reads high, or
                // missing after a failed read: then the voltage is read again. If that cannot
                // read the charger, its percent goes with the check's charger, which did.
                if marks.wants_fresh_read(&reading) {
                    let fresh = battery.read(&mut i2c);
                    reading = Battery {
                        charger: fresh.charger.or(reading.charger),
                        ..fresh
                    };
                }
                self.keep(reading);
                self.watch_plug(&mut plug, &reading);
                self.show_battery(&mut marks, &reading);
            }
        }
    }

    /// Keeps `reading` as the latest battery reading.
    fn keep(&self, reading: Battery) {
        *self
            .shared
            .battery
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(reading);
    }

    /// Hands whether the device is plugged in on after a reading. A change makes the link report
    /// again. Whether to start an offer it asks on every pass, from the latest reading.
    fn watch_plug(&self, plug: &mut link::PlugWatcher, reading: &Battery) {
        let changed = plug.changed(Some(*reading));
        if changed {
            crate::ota::facts_changed();
        }
    }

    /// Hands the UI the mark of `reading` and whether the battery is low, waking the loop only
    /// when either changed, not at each reading. `marks` is what the mark rules keep between
    /// readings: the level held through charging, apart from the mark shown.
    fn show_battery(&self, marks: &mut MarkState, reading: &Battery) {
        let packed = Mark::pack(marks.next(reading));
        let marked = self.shared.mark.swap(packed, Ordering::AcqRel) != packed;
        let was = self.shared.low_battery.load(Ordering::Acquire);
        let low = battery::low(was, reading);
        self.shared.low_battery.store(low, Ordering::Release);
        if marked || low != was {
            self.shared.reports.wake();
        }
    }

    fn send(&mut self, report: Stamped) {
        if let Some(n) = self.shared.reports.push(report)
            && self.warned.is_none_or(|t| t.elapsed() >= ERROR_EVERY)
        {
            self.warned = Some(Instant::now());
            log::warn!("touch: the UI thread is behind; {n} reports dropped so far");
        }
    }

    /// Moves the sensor's reading on when its time has come: at most one transaction. Also says
    /// whether this step began a new cycle: the schedule was idle or in a backoff and the step
    /// started a reading or failed to. A failed finish of a started reading does not count. Cycles are
    /// a minute apart, failures included.
    fn step<B: I2c>(&mut self, sht: Schedule, i2c: &mut B, epoch: Instant) -> (Schedule, bool) {
        let asked = self.shared.asked.swap(false, Ordering::Relaxed);
        let (next, did) = sht.step(i2c, epoch.elapsed(), asked);
        let sensor_turn = matches!(sht, Schedule::Idle(_) | Schedule::Backoff(_))
            && matches!(did, Step::Started | Step::Failed(_));
        match did {
            Step::Waiting | Step::Started => {}
            Step::Reading(c) => {
                *self
                    .shared
                    .celsius
                    .lock()
                    .unwrap_or_else(|e| e.into_inner()) = Some((c, Instant::now()));
                if let Some(n) = self.sensor.recovered() {
                    log::info!("temperature: reading again after {n} errors");
                }
                log::debug!("temperature: {c:.1} C");
                #[cfg(feature = "bench")]
                stack();
            }
            Step::Failed(e) => {
                // Handled: the last reading stands.
                match self.sensor.failed(Instant::now()) {
                    Some(Note::First) => {
                        log::warn!("temperature: {e:?}; keeping the last reading");
                    }
                    Some(still) => log::warn!("temperature: still failing, {still}"),
                    None => {}
                }
            }
        }
        (next, sensor_turn)
    }
}

/// Starts the touch controller, if one was found. A controller that fails to start is logged
/// and left off: touch then stays off until a restart.
fn start_touch(
    i2c: &mut I2cDriver<'static>,
    found: Result<(Gt911, AnyInputPin<'static>), gt911::Error<I2cError>>,
) -> Option<Touch> {
    let (gt, pin) = match found {
        Ok(found) => found,
        Err(gt911::Error::NotGt911(id)) => {
            log::error!(
                "touch: the controller's ID is {id:?}, not a GT911; the I/O thread runs without touch"
            );
            return None;
        }
        Err(e) => {
            log::info!("touch: no controller found ({e:?}); the I/O thread runs without touch");
            return None;
        }
    };
    match Touch::new(i2c, pin, gt) {
        Ok(touch) => Some(touch),
        Err(e) => {
            log::error!("touch: {e:?}; the I/O thread runs without touch");
            None
        }
    }
}

/// Waits up to `timeout` or until another thread's `wake`: the I/O thread's wait when it has no
/// touch interrupt to wait on. A timer that fails ends the wait at once, so the failure is noted
/// in `failing` and the thread sleeps a moment rather than spin.
fn wait(timer: &mut EspAsyncTimer, timeout: Duration, wake: &Notification, failing: &mut Streak) {
    let mut limit = pin!(timer.after(timeout));
    match block_on(poll_fn(|cx| poll_wake_or_limit(cx, wake, limit.as_mut()))) {
        Ok(()) => {
            if let Some(n) = failing.recovered() {
                log::info!("wait timer working again after {n} errors");
            }
        }
        Err(e) => {
            match failing.failed(Instant::now()) {
                Some(Note::First) => log::error!("wait timer: {e:?}"),
                Some(still) => log::error!("wait timer still failing, {still}"),
                None => {}
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

/// Ready when the `wake` fires or the timeout `limit` ends, whichever is first. Every wait of the
/// I/O thread ends through this one poll.
pub(crate) fn poll_wake_or_limit(
    cx: &mut Context<'_>,
    wake: &Notification,
    limit: Pin<&mut impl Future<Output = Result<(), EspError>>>,
) -> Poll<Result<(), EspError>> {
    if wake.poll_wait(cx).is_ready() {
        return Poll::Ready(Ok(()));
    }
    limit.poll(cx)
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
