//! The timers every state carries. A recipe step's chip starts one, and a mark pauses,
//! resumes or dismisses one.
//!
//! By default they are the add-on's own, kept in memory: a restart of the add-on forgets
//! them. With a timer list of Home Assistant's ([`Remote`]) they are that list's: a voice
//! satellite's timers, say. A request then does its action on the list first, and [`follow`]
//! replaces what is held with the list as Home Assistant has it.

use std::sync::Arc;
use std::time::Duration;

use jiff::Timestamp;
use protocol::cooking::{DURATION_MAX_S, DURATION_MIN_S};
use protocol::{
    RequestKind, RequestResult, ShortName, TIMER_NAME_MAX, TIMERS_MAX, Timer, TimerState,
    UtcSeconds,
};
use serde_json::{Value, json};
use tokio::sync::{Notify, watch};

use crate::ha::call::{CallError, Client};
use crate::ha::states::{EntityId, States};
use crate::text::{cut, display};

/// How long a finished timer that nobody dismissed is kept.
const KEPT_S: i64 = 12 * 60 * 60;

/// How long a finished timer of Home Assistant's list is shown: the list keeps every timer
/// that ever finished.
const LISTED_FINISHED_S: i64 = 10 * 60;

/// How often the list is read while it has timers. Its entity's state is the count of
/// running timers, so it does not change with time added by voice or a finished timer's
/// removal.
const REREAD: Duration = Duration::from_secs(30);

#[derive(Clone, PartialEq)]
struct LocalTimer {
    id: u16,
    /// The chip that started it. While it counts, that chip starts no other, so a tap made
    /// again after a lost response starts nothing.
    key: Option<u32>,
    /// Its id on Home Assistant's list; empty for one of the add-on's own.
    listed: String,
    name: String,
    state: TimerState,
}

impl LocalTimer {
    /// When it ends, or would if it ran on from `now`.
    fn ends(&self, now: UtcSeconds) -> i64 {
        match self.state {
            TimerState::Running { ends } => ends.0,
            TimerState::Paused { left_s } => now.0 + i64::from(left_s),
        }
    }
}

#[derive(Clone, Default)]
pub struct TimerList {
    timers: Vec<LocalTimer>,
    last_id: u16,
    /// Counts the changes: a connection sends the state again when it differs from the one
    /// it last sent.
    pub version: u64,
}

impl TimerList {
    /// The timers a state carries at `now`, the first to end first.
    pub fn shown(&self, now: UtcSeconds) -> Vec<Timer<'_>> {
        let mut shown: Vec<&LocalTimer> = self.timers.iter().filter(|t| kept(t, now)).collect();
        shown.sort_by_key(|t| t.ends(now));
        let timers = shown.into_iter().map(|t| Timer {
            id: t.id,
            name: &t.name,
            state: t.state,
        });
        timers.collect()
    }
}

fn kept(timer: &LocalTimer, now: UtcSeconds) -> bool {
    timer.ends(now) + KEPT_S > now.0
}

/// The name of a timer a recipe's step started: the step first, as a cut name loses its end.
fn step_name(step: u8, recipe: ShortName) -> String {
    match recipe.as_str() {
        "" => format!("Step {step}"),
        recipe => format!("Step {step} \u{b7} {recipe}"),
    }
}

impl TimerList {
    /// Does what a timer request asks at `now` and gives its result; `None` for another kind.
    /// A timer it starts is `listed` under that id on Home Assistant's list.
    fn change(
        &mut self,
        request: RequestKind,
        now: UtcSeconds,
        listed: String,
    ) -> Option<RequestResult> {
        use RequestResult::{Changed, Done, NotAllowed};
        use TimerState::{Paused, Running};
        let was = self.timers.clone();
        let timers = &mut self.timers;
        timers.retain(|t| kept(t, now));
        let mut result = Done;
        match request {
            RequestKind::StartTimer {
                key,
                step,
                seconds,
                recipe,
            } => {
                let counting = |t: &LocalTimer| t.key == Some(key) && t.ends(now) > now.0;
                // Before the checks: in a full list too.
                if timers.iter().any(counting) {
                } else if !(DURATION_MIN_S..=DURATION_MAX_S).contains(&seconds)
                    || step == 0
                    || timers.len() >= TIMERS_MAX
                {
                    result = NotAllowed;
                } else {
                    self.last_id = self.last_id.wrapping_add(1);
                    let ends = now + i64::from(seconds);
                    timers.push(LocalTimer {
                        id: self.last_id,
                        key: Some(key),
                        listed,
                        name: cut(&step_name(step, recipe), TIMER_NAME_MAX),
                        state: Running { ends },
                    });
                }
            }
            RequestKind::Pause { id } => match timers.iter_mut().find(|t| t.id == id) {
                Some(timer) => match timer.state {
                    Running { ends } if ends > now => {
                        let left_s = (ends.0 - now.0) as u32;
                        timer.state = Paused { left_s };
                    }
                    Running { .. } => result = Changed,
                    Paused { .. } => {}
                },
                None => result = Changed,
            },
            RequestKind::Resume { id } => match timers.iter_mut().find(|t| t.id == id) {
                Some(timer) => {
                    if let Paused { left_s } = timer.state {
                        let ends = now + i64::from(left_s);
                        timer.state = Running { ends };
                    }
                }
                None => result = Changed,
            },
            RequestKind::Dismiss { id } => timers.retain(|t| t.id != id),
            _ => return None,
        }
        self.version += u64::from(self.timers != was);
        Some(result)
    }
}

/// Does what a timer request asks of `timers` at `now` and gives its result; `None` for
/// another kind.
pub fn apply(
    timers: &watch::Sender<TimerList>,
    request: RequestKind,
    now: UtcSeconds,
) -> Option<RequestResult> {
    let mut result = None;
    timers.send_if_modified(|list| {
        let version = list.version;
        result = list.change(request, now, String::new());
        list.version != version
    });
    result
}

/// Home Assistant's timer list that the timers are.
#[derive(Clone)]
pub struct Remote {
    pub client: Client,
    pub entity: EntityId,
    /// Notified when the list is to be read again.
    pub reread: Arc<Notify>,
}

/// As [`apply`], for timers that are `remote`'s: what the request would change is first done
/// on Home Assistant's list, within `within`, and only then here. A request that would change
/// nothing, or is refused here, asks nothing of Home Assistant.
pub async fn apply_on(
    timers: &watch::Sender<TimerList>,
    remote: &Remote,
    request: RequestKind,
    now: UtcSeconds,
    within: Duration,
) -> Option<RequestResult> {
    let was = timers.borrow().clone();
    let mut tried = was.clone();
    let result = tried.change(request, now, String::new())?;
    if result != RequestResult::Done || tried.version == was.version {
        return Some(result);
    }
    let Remote { client, entity, .. } = remote;
    let on = |id: u16| was.timers.iter().find(|t| t.id == id);
    let act = async |action: &str, timer: Option<&LocalTimer>| {
        // One of the add-on's own, from before the list was set: nothing to do there.
        let Some(listed) = timer.map(|t| &t.listed).filter(|l| !l.is_empty()) else {
            return Ok(String::new());
        };
        let data = json!({ "entity_id": entity, "timer_id": listed });
        let done = client.perform("timer_list", action, data, within).await;
        done.map(|()| String::new())
    };
    let done = match request {
        RequestKind::StartTimer {
            step,
            seconds,
            recipe,
            ..
        } => {
            let duration = json!({ "seconds": seconds });
            let name = step_name(step, recipe);
            let data = json!({ "entity_id": entity, "duration": duration, "name": name });
            let created = client.call_service("timer_list", "create_timer", data, within);
            created.await.and_then(|response| {
                let id = &response[entity.as_str()]["timer_id"];
                listed_id(id).ok_or(CallError::Odd)
            })
        }
        RequestKind::Pause { id } => act("pause_timer", on(id)).await,
        RequestKind::Resume { id } => act("unpause_timer", on(id)).await,
        // A finished timer is no longer one to cancel.
        RequestKind::Dismiss { id } => match on(id) {
            Some(timer) if timer.ends(now) <= now.0 => act("remove_timer", Some(timer)).await,
            timer => act("cancel_timer", timer).await,
        },
        _ => return None,
    };
    Some(match done {
        Ok(listed) => {
            timers.send_modify(|list| {
                list.change(request, now, listed);
            });
            remote.reread.notify_one();
            RequestResult::Done
        }
        Err(CallError::Refused(code)) => {
            log::warn!("timers: Home Assistant refused {request:?}: {code}");
            RequestResult::Home
        }
        Err(CallError::Odd) => {
            log::warn!("timers: Home Assistant's answer to {request:?} has no timer id");
            RequestResult::Home
        }
        Err(_) => RequestResult::Unconfirmed,
    })
}

/// A timer's id on the list, as text: Home Assistant writes a string.
fn listed_id(id: &Value) -> Option<String> {
    match id {
        Value::String(id) if !id.is_empty() => Some(id.clone()),
        Value::Number(id) => Some(id.to_string()),
        _ => None,
    }
}

/// Keeps `timers` as `remote`'s list has them, read with `timer_list.get_timers` at the start,
/// when the list's entity changes in `states`, when a request asks, and every [`REREAD`]
/// while there are timers. A read that fails leaves what is held. Ends when `states` does.
pub async fn follow(
    remote: Remote,
    mut states: watch::Receiver<States>,
    timers: watch::Sender<TimerList>,
    now: impl Fn() -> Timestamp,
) {
    let Remote {
        client,
        entity,
        reread,
    } = remote;
    let mut said = false;
    loop {
        let seen = states.borrow_and_update().get(&entity).cloned();
        let data = json!({ "entity_id": entity });
        let read = client.call_service("timer_list", "get_timers", data, REREAD);
        match read.await {
            Ok(response) => {
                log::debug!("timers: {entity} read: {response}");
                let now = UtcSeconds(now().as_second());
                let listed = listed(&response[entity.as_str()]["timers"], now);
                let count = listed.len();
                if timers.send_if_modified(|list| list.replace(listed)) {
                    log::info!("timers: {entity} has {count} to show");
                }
                said = false;
            }
            Err(e) if !std::mem::replace(&mut said, true) => {
                log::warn!("timers: the timer list {entity} could not be read: {e:?}");
            }
            Err(_) => {}
        }
        let waiting = !timers.borrow().timers.is_empty();
        loop {
            tokio::select! {
                changed = states.changed() => {
                    if changed.is_err() {
                        return;
                    }
                    if states.borrow_and_update().get(&entity) != seen.as_ref() {
                        break;
                    }
                }
                () = reread.notified() => break,
                () = tokio::time::sleep(REREAD), if waiting => break,
            }
        }
    }
}

/// A timer as Home Assistant's list has it.
struct Listed {
    id: String,
    name: String,
    state: TimerState,
}

/// The timers of a `get_timers` answer to show at `now`: the running and the paused ones, and
/// those finished within [`LISTED_FINISHED_S`]. At most [`TIMERS_MAX`], the first to end.
fn listed(timers: &Value, now: UtcSeconds) -> Vec<Listed> {
    let at = |time: &Value| {
        Some(UtcSeconds(
            time.as_str()?.parse::<Timestamp>().ok()?.as_second(),
        ))
    };
    let timer = |timer: &Value| {
        let state = match timer["status"].as_str()? {
            "active" => TimerState::Running {
                ends: at(&timer["finishes_at"])?,
            },
            "paused" => TimerState::Paused {
                left_s: timer["paused_remaining"].as_f64()?.max(0.0) as u32,
            },
            "finished" => {
                let ends = at(&timer["ended_at"])?;
                (now.0 - ends.0 < LISTED_FINISHED_S).then_some(TimerState::Running { ends })?
            }
            _ => return None,
        };
        let name = timer["name"].as_str().filter(|name| !name.is_empty());
        Some(Listed {
            id: listed_id(&timer["timer_id"])?,
            name: cut(&display(name.unwrap_or("Timer")), TIMER_NAME_MAX),
            state,
        })
    };
    let mut listed: Vec<Listed> = timers
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(timer)
        .collect();
    listed.sort_by_key(|t| match t.state {
        TimerState::Running { ends } => ends.0,
        TimerState::Paused { left_s } => now.0 + i64::from(left_s),
    });
    listed.truncate(TIMERS_MAX);
    listed
}

impl TimerList {
    /// Holds `listed` in place of what it held, and says whether that changed anything. A
    /// timer already held keeps its id and its chip.
    fn replace(&mut self, listed: Vec<Listed>) -> bool {
        let was = std::mem::take(&mut self.timers);
        for Listed { id, name, state } in listed {
            let held = was.iter().find(|t| t.listed == id);
            let key = held.and_then(|t| t.key);
            let id_here = held.map(|t| t.id).unwrap_or_else(|| {
                self.last_id = self.last_id.wrapping_add(1);
                self.last_id
            });
            self.timers.push(LocalTimer {
                id: id_here,
                key,
                listed: id,
                name,
                state,
            });
        }
        let changed = self.timers != was;
        self.version += u64::from(changed);
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use RequestKind::{Dismiss, Pause, Resume, StartTimer};
    use RequestResult::{Changed, Done, NotAllowed};

    fn start(key: u32, seconds: u32) -> RequestKind {
        let (step, recipe) = (key as u8, ShortName::cut(""));
        StartTimer {
            key,
            step,
            seconds,
            recipe,
        }
    }

    /// The ids and states shown at `now`.
    fn shown(timers: &watch::Sender<TimerList>, now: i64) -> Vec<(u16, TimerState)> {
        let list = timers.borrow();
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
        let timers = watch::Sender::default();
        let at = |now: i64, request| apply(&timers, request, UtcSeconds(now));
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
    }

    #[test]
    fn a_pause_keeps_the_time_left_and_a_dismissed_timer_goes() {
        let timers = watch::Sender::default();
        let at = |now: i64, request| apply(&timers, request, UtcSeconds(now));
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

    #[test]
    fn a_read_list_has_the_running_paused_and_just_finished_and_a_held_timer_keeps_its_id() {
        let now: Timestamp = "2027-01-15T08:00:00Z".parse().unwrap();
        let now = UtcSeconds(now.as_second());
        let answer = |a_ends: &str| {
            json!([
                {"timer_id": "a", "name": "Pasta", "status": "active", "finishes_at": a_ends},
                {"timer_id": "b", "name": null, "status": "paused", "paused_remaining": 90.5},
                {"timer_id": "c", "name": "Rice", "status": "finished",
                 "ended_at": "2027-01-15T07:55:00+00:00"},
                {"timer_id": "d", "name": "Old", "status": "finished",
                 "ended_at": "2027-01-15T07:40:00+00:00"},
                {"timer_id": "e", "name": "Gone", "status": "cancelled",
                 "ended_at": "2027-01-15T07:59:00+00:00"},
            ])
        };
        let mut list = TimerList::default();
        assert!(list.replace(listed(&answer("2027-01-15T08:10:00+00:00"), now)));
        let shown = |list: &TimerList| {
            let shown = list.shown(now);
            let shown = shown.iter().map(|t| (t.id, t.name.to_owned(), t.state));
            shown.collect::<Vec<_>>()
        };
        let paused = TimerState::Paused { left_s: 90 };
        assert_eq!(
            shown(&list),
            [
                (1, "Rice".to_owned(), running(now.0 - 300)),
                (2, "Timer".to_owned(), paused),
                (3, "Pasta".to_owned(), running(now.0 + 600)),
            ]
        );
        // Time added by voice: the same timer, and a change to send.
        let version = list.version;
        assert!(list.replace(listed(&answer("2027-01-15T08:15:00+00:00"), now)));
        assert_eq!(
            shown(&list)[2],
            (3, "Pasta".to_owned(), running(now.0 + 900))
        );
        assert_eq!(list.version, version + 1);
        assert!(!list.replace(listed(&answer("2027-01-15T08:15:00+00:00"), now)));
    }
}
