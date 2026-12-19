//! The request to turn the radio off or on, and the wait the Wi-Fi thread makes on it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Whether the radio is wanted, with a wait that ends when that changes or when the caller says
/// the network has dropped (`nudge`). The Wi-Fi thread blocks in it with no timeout, so a request
/// wakes it at once and nothing wakes it otherwise.
pub struct Radio {
    wanted: AtomicBool,
    lock: Mutex<()>,
    changed: Condvar,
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
            lock: Mutex::new(()),
            changed: Condvar::new(),
        }
    }

    /// Whether the radio is wanted.
    pub fn wanted(&self) -> bool {
        self.wanted.load(Ordering::Acquire)
    }

    /// Asks for the radio off (`false`) or on (`true`) and wakes a waiter.
    pub fn set(&self, wanted: bool) {
        self.wanted.store(wanted, Ordering::Release);
        self.nudge();
    }

    /// Wakes a waiter to look again, as when the network's state has changed. Taking the lock
    /// first means a waiter between its check and its sleep cannot miss it.
    pub fn nudge(&self) {
        drop(self.lock.lock().unwrap_or_else(PoisonError::into_inner));
        self.changed.notify_all();
    }

    /// Blocks until the radio is not wanted or `up` is false, and says which. `up` runs on each
    /// wake and must change only before a `nudge`.
    pub fn wait_while_up(&self, up: impl Fn() -> bool) -> Woke {
        let mut guard = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if !self.wanted() {
                return Woke::Off;
            }
            if !up() {
                return Woke::Dropped;
            }
            guard = self
                .changed
                .wait(guard)
                .unwrap_or_else(PoisonError::into_inner);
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

    /// Blocks until the radio is wanted.
    pub fn wait_until_wanted(&self) {
        let mut guard = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
        while !self.wanted() {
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
            r.wait_until_wanted();
            tx.send(()).unwrap();
        });
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
        radio.set(true);
        assert!(rx.recv_timeout(Duration::from_secs(5)).is_ok());
        t.join().unwrap();
    }

    #[test]
    fn a_wait_with_the_radio_wanted_again_returns_at_once() {
        let radio = Radio::new();
        radio.set(false);
        radio.set(true);
        radio.wait_until_wanted();
        assert!(radio.wanted());
    }
}
