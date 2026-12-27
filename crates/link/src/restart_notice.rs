//! The link thread's ask for the update pop-up before it restarts the device, and the UI
//! thread's answer.

use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// How long the link thread waits for the pop-up before it restarts anyway: a UI thread that
/// is busy, or whose panel fails, must not hold an update's restart back.
pub const RESTART_NOTICE_LIMIT: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, PartialEq)]
enum State {
    Idle,
    Asked,
    Shown,
}

/// The link thread's ask for the update pop-up, and the UI thread's answer.
pub struct RestartNotice {
    state: Mutex<State>,
    answered: Condvar,
}

impl Default for RestartNotice {
    fn default() -> RestartNotice {
        RestartNotice::new()
    }
}

impl RestartNotice {
    pub const fn new() -> RestartNotice {
        RestartNotice {
            state: Mutex::new(State::Idle),
            answered: Condvar::new(),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Link thread: marks the ask. The caller wakes the UI loop, then calls `wait`.
    pub fn ask(&self) {
        let mut state = self.state();
        if *state == State::Idle {
            *state = State::Asked;
        }
    }

    /// UI thread: whether the link thread has asked. True from then on.
    pub fn asked(&self) -> bool {
        *self.state() != State::Idle
    }

    /// UI thread: the pop-up is on the panel.
    pub fn shown(&self) {
        *self.state() = State::Shown;
        self.answered.notify_all();
    }

    /// Link thread: waits until `shown`, at most `limit`. Whether it was shown.
    pub fn wait(&self, limit: Duration) -> bool {
        let (state, _) = self
            .answered
            .wait_timeout_while(self.state(), limit, |state| *state != State::Shown)
            .unwrap_or_else(PoisonError::into_inner);
        *state == State::Shown
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    #[test]
    fn the_wait_ends_at_its_limit_with_no_answer() {
        let notice = RestartNotice::new();
        notice.ask();
        let t = Instant::now();
        assert!(!notice.wait(Duration::from_millis(50)));
        assert!(t.elapsed() >= Duration::from_millis(50));
        assert!(t.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn an_answer_ends_the_wait() {
        let notice = RestartNotice::new();
        let t = Instant::now();
        std::thread::scope(|s| {
            s.spawn(|| {
                while !notice.asked() {
                    std::thread::yield_now();
                }
                notice.shown();
            });
            notice.ask();
            assert!(notice.wait(Duration::from_secs(10)));
        });
        assert!(t.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn an_ask_stays_and_an_early_answer_counts() {
        let notice = RestartNotice::new();
        assert!(!notice.asked());
        notice.ask();
        assert!(notice.asked());
        notice.shown();
        assert!(notice.asked());
        assert!(notice.wait(Duration::ZERO));
    }
}
