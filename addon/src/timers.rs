//! The add-on's own timers, which a recipe step's chip starts. They are kept in memory: a
//! restart of the add-on forgets them.

use protocol::cooking::{DURATION_MAX_S, DURATION_MIN_S};
use protocol::{RequestKind, RequestResult, TIMERS_MAX, Timer, TimerState, UtcSeconds};
use tokio::sync::watch;

/// How long a finished timer that nobody dismissed is kept.
const KEPT_S: i64 = 12 * 60 * 60;

struct Own {
    id: u16,
    /// The chip that started it. While it counts, that chip starts no other, so a tap made
    /// again after a lost response starts nothing.
    key: u32,
    name: String,
    state: TimerState,
}

impl Own {
    /// When it ends, or would if it ran on from `now`.
    fn ends(&self, now: UtcSeconds) -> i64 {
        match self.state {
            TimerState::Running { ends } => ends.0,
            TimerState::Paused { left_s } => now.0 + i64::from(left_s),
        }
    }
}

#[derive(Default)]
pub struct List {
    timers: Vec<Own>,
    last_id: u16,
    /// Counts the changes: a connection sends the state again when it differs from the one
    /// it last sent.
    pub version: u64,
}

impl List {
    /// The timers a state carries at `now`, the first to end first. A finished timer has
    /// ended, so it leads, the longest finished first.
    pub fn shown(&self, now: UtcSeconds) -> Vec<Timer<'_>> {
        let mut shown: Vec<&Own> = self.timers.iter().filter(|t| kept(t, now)).collect();
        shown.sort_by_key(|t| t.ends(now));
        let timers = shown.into_iter().map(|t| Timer {
            id: t.id,
            name: &t.name,
            state: t.state,
        });
        timers.collect()
    }
}

fn kept(timer: &Own, now: UtcSeconds) -> bool {
    timer.ends(now) + KEPT_S > now.0
}

/// The timers, shared by the requests that change them and the connections that send them.
#[derive(Clone)]
pub struct Timers(watch::Sender<List>);

impl Default for Timers {
    fn default() -> Self {
        Timers(watch::Sender::new(List::default()))
    }
}

impl Timers {
    pub fn subscribe(&self) -> watch::Receiver<List> {
        self.0.subscribe()
    }

    /// Does what a timer request asks at `now` and gives its result; `None` for another kind.
    pub fn apply(&self, kind: RequestKind, now: UtcSeconds) -> Option<RequestResult> {
        use RequestResult::{Changed, Done, NotAllowed};
        use TimerState::{Paused, Running};
        let mut result = Some(Done);
        self.0.send_if_modified(|list| {
            let was = list.timers.len();
            list.timers.retain(|t| kept(t, now));
            let mut changed = list.timers.len() != was;
            let timers = &mut list.timers;
            match kind {
                RequestKind::StartTimer { key, step, seconds } => {
                    let counting = |t: &Own| t.key == key && t.ends(now) > now.0;
                    // A chip sent again after a lost response has its timer, in a full list too.
                    if timers.iter().any(counting) {
                    } else if !(DURATION_MIN_S..=DURATION_MAX_S).contains(&seconds)
                        || step == 0
                        || timers.len() >= TIMERS_MAX
                    {
                        result = Some(NotAllowed);
                    } else {
                        let free = |id: &u16| timers.iter().all(|t| t.id != *id);
                        let mut ids = (1..).map(|n| list.last_id.wrapping_add(n));
                        list.last_id = ids.find(free).expect("ids outnumber the timers");
                        timers.push(Own {
                            id: list.last_id,
                            key,
                            name: format!("Step {step}"),
                            state: Running {
                                ends: UtcSeconds(now.0 + i64::from(seconds)),
                            },
                        });
                        changed = true;
                    }
                }
                RequestKind::Pause { id } => match timers.iter_mut().find(|t| t.id == id) {
                    Some(timer) => match timer.state {
                        Running { ends } if ends.0 > now.0 => {
                            let left_s = u32::try_from(ends.0 - now.0).unwrap_or(u32::MAX);
                            timer.state = Paused { left_s };
                            changed = true;
                        }
                        // It has ended.
                        Running { .. } => result = Some(Changed),
                        Paused { .. } => {}
                    },
                    None => result = Some(Changed),
                },
                RequestKind::Resume { id } => match timers.iter_mut().find(|t| t.id == id) {
                    Some(timer) => {
                        if let Paused { left_s } = timer.state {
                            let ends = UtcSeconds(now.0 + i64::from(left_s));
                            timer.state = Running { ends };
                            changed = true;
                        }
                    }
                    None => result = Some(Changed),
                },
                RequestKind::Dismiss { id } => {
                    let was = timers.len();
                    timers.retain(|t| t.id != id);
                    changed |= timers.len() != was;
                }
                _ => result = None,
            }
            list.version += u64::from(changed);
            changed
        });
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use RequestKind::{Dismiss, Pause, Resume, StartTimer};
    use RequestResult::{Changed, Done, NotAllowed};

    fn start(key: u32, seconds: u32) -> RequestKind {
        let step = key as u8;
        StartTimer { key, step, seconds }
    }

    /// The ids and states shown at `now`.
    fn shown(timers: &Timers, now: i64) -> Vec<(u16, TimerState)> {
        let list = timers.subscribe();
        let list = list.borrow();
        let shown = list.shown(UtcSeconds(now));
        shown.iter().map(|t| (t.id, t.state)).collect()
    }

    fn running(ends: i64) -> TimerState {
        TimerState::Running {
            ends: UtcSeconds(ends),
        }
    }

    #[test]
    fn a_chip_starts_one_timer_until_it_ends() {
        let timers = Timers::default();
        let at = |now: i64, kind| timers.apply(kind, UtcSeconds(now));
        assert_eq!(at(100, start(3, 600)), Some(Done));
        // The same chip again, as after a lost response: no second timer.
        assert_eq!(at(101, start(3, 600)), Some(Done));
        assert_eq!(at(102, start(4, 60)), Some(Done));
        // The first to end leads.
        assert_eq!(shown(&timers, 103), [(2, running(162)), (1, running(700))]);
        // Once its timer has ended the chip starts another, and the finished one leads.
        assert_eq!(at(162, start(4, 60)), Some(Done));
        assert_eq!(
            shown(&timers, 163),
            [(2, running(162)), (3, running(222)), (1, running(700))]
        );
        assert_eq!(at(163, start(5, 0)), Some(NotAllowed));
        for key in 10..15 {
            assert_eq!(at(163, start(key, 60)), Some(Done));
        }
        assert_eq!(at(163, start(20, 60)), Some(NotAllowed), "a ninth timer");
        assert_eq!(
            at(163, start(14, 60)),
            Some(Done),
            "the eighth's chip again"
        );
        assert_eq!(at(163, RequestKind::Cookbook { etag: None }), None);
    }

    #[test]
    fn a_pause_keeps_the_time_left_and_a_dismissed_timer_goes() {
        let timers = Timers::default();
        let at = |now: i64, kind| timers.apply(kind, UtcSeconds(now));
        at(100, start(1, 600));
        at(100, start(2, 60));
        assert_eq!(at(130, Pause { id: 1 }), Some(Done));
        let paused = TimerState::Paused { left_s: 570 };
        // A paused timer sorts as if it ran on from now.
        assert_eq!(shown(&timers, 131), [(2, running(160)), (1, paused)]);
        assert_eq!(at(200, Pause { id: 1 }), Some(Done), "already paused");
        assert_eq!(at(200, Pause { id: 2 }), Some(Changed), "it has ended");
        assert_eq!(at(200, Pause { id: 9 }), Some(Changed), "no such timer");
        assert_eq!(at(1000, Resume { id: 1 }), Some(Done));
        assert_eq!(
            shown(&timers, 1000),
            [(2, running(160)), (1, running(1570))]
        );
        assert_eq!(at(1000, Dismiss { id: 2 }), Some(Done));
        assert_eq!(at(1000, Dismiss { id: 2 }), Some(Done), "already gone");
        assert_eq!(shown(&timers, 1000), [(1, running(1570))]);
        // A finished timer nobody dismissed goes after twelve hours.
        assert_eq!(shown(&timers, 1570 + KEPT_S - 1).len(), 1);
        assert_eq!(shown(&timers, 1570 + KEPT_S), []);
    }
}
