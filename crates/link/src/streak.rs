use std::fmt;
use std::time::{Duration, Instant};

/// How often a failure that goes on is summarised.
pub const NOTE_EVERY: Duration = Duration::from_secs(10 * 60);

/// Logs a failure that may repeat for days without filling the log: the first failure, then
/// at most one summary per interval, then one line when it recovers.
///
/// It holds a few integers and allocates nothing. The caller picks the level at its own call
/// site:
///
/// ```ignore
/// match streak.failed(Instant::now()) {
///     Some(Note::First) => log::warn!("touch: {e:?}"),
///     Some(still) => log::warn!("touch: still failing, {still}"),
///     None => {}
/// }
/// if let Some(times) = streak.recovered() {
///     log::info!("touch: recovered after {times} failures");
/// }
/// ```
pub struct Streak {
    every: Duration,
    /// When the last line was written, while the streak runs.
    lined: Option<Instant>,
    /// Failures since that line.
    since: u32,
    total: u32,
}

/// What a failure asks the caller to log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Note {
    /// The streak's first failure: log it in full.
    First,
    /// The failures since the last line.
    Still { times: u32, over: Duration },
}

impl fmt::Display for Note {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Note::First => f.write_str("the first time"),
            Note::Still { times, over } => write!(
                f,
                "{times} times in the last {} min",
                over.as_secs().div_ceil(60)
            ),
        }
    }
}

impl Streak {
    pub const fn new(every: Duration) -> Self {
        Self {
            every,
            lined: None,
            since: 0,
            total: 0,
        }
    }

    /// A failure at `now`; `Some` when a line is due.
    pub fn failed(&mut self, now: Instant) -> Option<Note> {
        self.total = self.total.saturating_add(1);
        let Some(at) = self.lined else {
            self.lined = Some(now);
            return Some(Note::First);
        };
        self.since = self.since.saturating_add(1);
        let over = now.saturating_duration_since(at);
        if over < self.every {
            return None;
        }
        let times = std::mem::take(&mut self.since);
        self.lined = Some(now);
        Some(Note::Still { times, over })
    }

    /// The thing worked: the failures in the streak, if one was running.
    pub fn recovered(&mut self) -> Option<u32> {
        self.lined.take()?;
        self.since = 0;
        Some(std::mem::take(&mut self.total))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EVERY: Duration = NOTE_EVERY;

    #[test]
    fn it_logs_the_first_failure_then_one_summary_per_interval() {
        let start = Instant::now();
        let mut streak = Streak::new(EVERY);
        assert_eq!(streak.failed(start), Some(Note::First));
        for s in 1..600 {
            assert_eq!(streak.failed(start + Duration::from_secs(s)), None);
        }
        let note = streak.failed(start + EVERY).unwrap();
        assert_eq!(
            note,
            Note::Still {
                times: 600,
                over: EVERY
            }
        );
        assert_eq!(note.to_string(), "600 times in the last 10 min");
        assert_eq!(streak.failed(start + EVERY + Duration::from_secs(1)), None);
    }

    #[test]
    fn it_reports_the_recovery_once_and_starts_over() {
        let start = Instant::now();
        let mut streak = Streak::new(EVERY);
        assert_eq!(streak.recovered(), None);
        streak.failed(start);
        streak.failed(start);
        assert_eq!(streak.recovered(), Some(2));
        assert_eq!(streak.recovered(), None);
        assert_eq!(streak.failed(start), Some(Note::First));
    }
}
