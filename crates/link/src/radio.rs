//! The request to turn the radio off or on, the state the Wi-Fi thread keeps beside it, and the
//! waits the Wi-Fi and link threads make on them.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Whether the radio is wanted, with a wait that ends when that changes or when the caller says
/// the network has dropped (`nudge`). The Wi-Fi thread blocks in it with no timeout, so a request
/// wakes it at once and nothing wakes it otherwise.
///
/// It also holds what the Wi-Fi thread is doing. The thread counts as running from the moment it
/// leaves `start_when_wanted` until its guard is dropped, and as joined while the station has
/// the network. The link thread waits for joined (`wait_until_joined`) instead of trying
/// a connection that cannot work.
pub struct Radio {
    wanted: AtomicBool,
    running: AtomicBool,
    joined: AtomicBool,
    /// Counts the changes made and the nudges, so a waiter can tell that one landed while it was
    /// away from the lock.
    lock: Mutex<u32>,
    changed: Condvar,
}

/// The Wi-Fi thread's hold on the radio: it is running until this is dropped, which also ends
/// joined.
pub struct Running<'a>(&'a Radio);

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.joined.store(false, Ordering::Release);
        self.0.running.store(false, Ordering::Release);
        self.0.nudge();
    }
}

/// Why `Radio::wait_while_up` returned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Woke {
    /// The radio is no longer wanted.
    Off,
    /// The caller's check says the network is gone.
    Dropped,
}

impl Radio {
    /// A request for the radio on.
    pub const fn new() -> Radio {
        Radio {
            wanted: AtomicBool::new(true),
            running: AtomicBool::new(false),
            joined: AtomicBool::new(false),
            lock: Mutex::new(0),
            changed: Condvar::new(),
        }
    }

    /// Whether the radio is wanted.
    pub fn wanted(&self) -> bool {
        self.wanted.load(Ordering::Acquire)
    }

    /// Whether the radio is off for good: not wanted, and the Wi-Fi thread neither running nor
    /// starting. Once a caller has asked for it off, true means it stays off until asked on.
    pub fn is_off(&self) -> bool {
        !self.wanted() && !self.running.load(Ordering::Acquire)
    }

    /// Whether the Wi-Fi thread is running and the station has not the network: a join or a
    /// start is under way, and a request for the radio off takes effect when that attempt ends.
    pub fn joining(&self) -> bool {
        self.running.load(Ordering::Acquire) && !self.joined.load(Ordering::Acquire)
    }

    /// Asks for the radio off (`false`) or on (`true`) and wakes a waiter. The store is made
    /// under the lock that `start_when_wanted` checks and marks running under, so a start is
    /// either already marked running when this returns or sees the request.
    pub fn set(&self, wanted: bool) {
        {
            let mut generation = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
            *generation = generation.wrapping_add(1);
            self.wanted.store(wanted, Ordering::Release);
        }
        self.changed.notify_all();
    }

    /// Says whether the station has the network, and wakes the waiters. Only while running.
    pub fn set_joined(&self, joined: bool) {
        self.joined.store(joined, Ordering::Release);
        self.nudge();
    }

    /// Wakes a waiter to look again, as when the network's state has changed. The count it
    /// raises under the lock means a waiter between its check and its sleep cannot miss it.
    pub fn nudge(&self) {
        {
            let mut generation = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
            *generation = generation.wrapping_add(1);
        }
        self.changed.notify_all();
    }

    /// Blocks until the radio is not wanted or `up` is false, and says which. `up` runs on each
    /// wake and must change only before a `nudge`. It runs with the lock released, so it may call
    /// into a driver whose own callbacks nudge; a nudge that lands while it runs makes the wait
    /// check again instead of sleeping.
    pub fn wait_while_up(&self, up: impl Fn() -> bool) -> Woke {
        loop {
            if !self.wanted() {
                return Woke::Off;
            }
            let seen = *self.lock.lock().unwrap_or_else(PoisonError::into_inner);
            if !up() {
                return Woke::Dropped;
            }
            let guard = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
            if *guard == seen && self.wanted() {
                drop(
                    self.changed
                        .wait(guard)
                        .unwrap_or_else(PoisonError::into_inner),
                );
            }
        }
    }

    /// Sleeps for `duration` unless the radio stops being wanted first, and says whether it is
    /// still wanted at the end. A request off ends the sleep at once.
    pub fn sleep_while_wanted(&self, duration: Duration) -> bool {
        let deadline = Instant::now() + duration;
        let mut guard = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if !self.wanted() {
                return false;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return true;
            }
            guard = self
                .changed
                .wait_timeout(guard, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    /// Blocks until the radio is wanted, then marks it running before it lets go of the lock, so
    /// `is_off` is false from the moment the wait ends. It calls `off` each time it finds the
    /// radio not wanted, before it sleeps and under the lock a request is made under, so no
    /// request off is waited out without the call.
    pub fn start_when_wanted(&self, off: impl Fn()) -> Running<'_> {
        let mut guard = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
        while !self.wanted() {
            off();
            guard = self
                .changed
                .wait(guard)
                .unwrap_or_else(PoisonError::into_inner);
        }
        self.running.store(true, Ordering::Release);
        Running(self)
    }

    /// Blocks until the radio is wanted and the station has the network. A link that waits here
    /// instead of failing a connect leaves the failures to the join that is under way.
    pub fn wait_until_joined(&self) {
        let mut guard = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
        while !(self.wanted() && self.joined.load(Ordering::Acquire)) {
            guard = self
                .changed
                .wait(guard)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

impl Default for Radio {
    fn default() -> Self {
        Radio::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::mpsc::channel;
    use std::time::Duration;

    #[test]
    fn it_is_joining_from_the_start_until_the_station_has_the_network() {
        let radio = Radio::new();
        assert!(!radio.joining());
        let running = radio.start_when_wanted(|| ());
        assert!(radio.joining());
        radio.set_joined(true);
        assert!(!radio.joining());
        radio.set_joined(false);
        assert!(radio.joining());
        drop(running);
        assert!(!radio.joining());
    }

    #[test]
    fn a_request_off_wakes_a_waiter_with_nothing_else_happening() {
        let radio = Arc::new(Radio::new());
        let (tx, rx) = channel();
        let r = radio.clone();
        let t = std::thread::spawn(move || tx.send(r.wait_while_up(|| true)).unwrap());
        // Nothing wakes it by itself.
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
        radio.set(false);
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)), Ok(Woke::Off));
        t.join().unwrap();
    }

    #[test]
    fn a_nudge_after_the_network_drops_wakes_a_waiter() {
        let radio = Arc::new(Radio::new());
        let up = Arc::new(AtomicBool::new(true));
        let (tx, rx) = channel();
        let (r, u) = (radio.clone(), up.clone());
        let t = std::thread::spawn(move || {
            tx.send(r.wait_while_up(|| u.load(Ordering::Acquire)))
                .unwrap()
        });
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
        up.store(false, Ordering::Release);
        radio.nudge();
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)), Ok(Woke::Dropped));
        t.join().unwrap();
    }

    #[test]
    fn a_nudge_that_lands_while_the_check_runs_is_not_missed() {
        let radio = Radio::new();
        let calls = std::cell::Cell::new(0);
        let woke = radio.wait_while_up(|| {
            calls.set(calls.get() + 1);
            if calls.get() == 1 {
                // The network drops and the callback nudges while the check is under way.
                radio.nudge();
                true
            } else {
                false
            }
        });
        assert_eq!(woke, Woke::Dropped);
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn off_wins_over_a_dropped_network() {
        let radio = Radio::new();
        radio.set(false);
        assert_eq!(radio.wait_while_up(|| false), Woke::Off);
    }

    #[test]
    fn a_request_off_ends_a_sleep_early() {
        let radio = Arc::new(Radio::new());
        let (tx, rx) = channel();
        let r = radio.clone();
        let t = std::thread::spawn(move || {
            tx.send(r.sleep_while_wanted(Duration::from_secs(60)))
                .unwrap()
        });
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
        radio.set(false);
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)), Ok(false));
        t.join().unwrap();
    }

    #[test]
    fn a_sleep_with_the_radio_wanted_runs_its_length() {
        let radio = Radio::new();
        let began = Instant::now();
        assert!(radio.sleep_while_wanted(Duration::from_millis(100)));
        assert!(began.elapsed() >= Duration::from_millis(100));
    }

    #[test]
    fn a_sleep_with_the_radio_off_returns_at_once() {
        let radio = Radio::new();
        radio.set(false);
        assert!(!radio.sleep_while_wanted(Duration::from_secs(60)));
    }

    #[test]
    fn a_request_on_wakes_the_wait_for_it() {
        let radio = Arc::new(Radio::new());
        radio.set(false);
        let (tx, rx) = channel();
        let r = radio.clone();
        let t = std::thread::spawn(move || {
            let _running = r.start_when_wanted(|| tx.send("off").unwrap());
            tx.send("wanted").unwrap();
        });
        // The caller hears that the radio is off as the wait begins, and nothing more.
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)), Ok("off"));
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
        radio.set(true);
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)), Ok("wanted"));
        t.join().unwrap();
    }

    #[test]
    fn a_wait_with_the_radio_wanted_again_returns_at_once() {
        let radio = Radio::new();
        radio.set(false);
        radio.set(true);
        let _running = radio.start_when_wanted(|| panic!("the radio is wanted"));
        assert!(radio.wanted());
    }

    #[test]
    fn the_radio_is_not_off_from_the_end_of_the_wait_until_the_guard_drops() {
        let radio = Radio::new();
        radio.set(false);
        assert!(radio.is_off());
        radio.set(true);
        let running = radio.start_when_wanted(|| ());
        // Asked off during the start: not off yet.
        radio.set(false);
        assert!(!radio.is_off());
        drop(running);
        assert!(radio.is_off());
    }

    #[test]
    fn a_radio_still_wanted_is_never_off() {
        let radio = Radio::new();
        assert!(!radio.is_off());
    }

    #[test]
    fn a_request_off_before_the_start_keeps_the_start_waiting() {
        let radio = Arc::new(Radio::new());
        radio.set(false);
        let r = radio.clone();
        let t = std::thread::spawn(move || {
            let _running = r.start_when_wanted(|| ());
        });
        std::thread::sleep(Duration::from_millis(200));
        assert!(radio.is_off());
        radio.set(true);
        t.join().unwrap();
    }

    #[test]
    fn the_link_waits_for_the_join_and_for_the_radio() {
        let radio = Arc::new(Radio::new());
        let _running = radio.start_when_wanted(|| ());
        let (tx, rx) = channel();
        let r = radio.clone();
        let t = std::thread::spawn(move || {
            r.wait_until_joined();
            tx.send(()).unwrap();
        });
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
        radio.set_joined(true);
        assert!(rx.recv_timeout(Duration::from_secs(5)).is_ok());
        t.join().unwrap();
        // Joined but not wanted: it waits again.
        radio.set(false);
        let r = radio.clone();
        let (tx, rx) = channel();
        let t = std::thread::spawn(move || {
            r.wait_until_joined();
            tx.send(()).unwrap();
        });
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
        radio.set(true);
        assert!(rx.recv_timeout(Duration::from_secs(5)).is_ok());
        t.join().unwrap();
    }

    #[test]
    fn dropping_the_guard_ends_joined() {
        let radio = Arc::new(Radio::new());
        let running = radio.start_when_wanted(|| ());
        radio.set_joined(true);
        drop(running);
        let (tx, rx) = channel();
        let r = radio.clone();
        let t = std::thread::spawn(move || {
            r.wait_until_joined();
            tx.send(()).unwrap();
        });
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
        let _again = radio.start_when_wanted(|| ());
        radio.set_joined(true);
        assert!(rx.recv_timeout(Duration::from_secs(5)).is_ok());
        t.join().unwrap();
    }
}
