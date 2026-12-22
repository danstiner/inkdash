//! Taps, answers, ticks and timeouts of the pending actions.

use std::sync::OnceLock;
use std::time::{Duration, Instant};

use protocol::cooking::RecipeId;
use protocol::{ActResult, Acted, Action};
use ui::actions::{Actions, End, Mark, PENDING_MAX, READ_WAIT, Refused, WRITE_WAIT};

fn at(s: u64) -> Instant {
    static BASE: OnceLock<Instant> = OnceLock::new();
    *BASE.get_or_init(Instant::now) + Duration::from_secs(s)
}

fn pause(id: u16) -> Action {
    Action::Pause { id }
}

fn answer(seq: u16, result: ActResult) -> Acted {
    Acted { seq, result }
}

/// A tap the link has already taken.
fn tap_sent(a: &mut Actions, action: Action, mark: Option<Mark>, now: Instant) -> u16 {
    let seq = a.tap(action, mark, now).unwrap();
    assert_eq!(a.take_unsent().unwrap().0.seq, seq);
    seq
}

#[test]
fn a_tap_is_queued_once_and_waits_for_its_answer() {
    let mut a = Actions::new(40);
    let seq = a.tap(pause(1), None, at(0)).unwrap();
    assert_eq!(seq, 40);
    assert!(a.is_pending(&pause(1)));
    assert!(!a.is_pending(&pause(2)));
    let act = a.take_unsent().unwrap().0;
    assert_eq!((act.seq, act.action), (seq, pause(1)));
    assert_eq!(a.take_unsent(), None);
    assert!(a.is_pending(&pause(1)));
}

#[test]
fn every_answer_ends_its_pending_and_only_done_keeps_the_mark() {
    let cases = [
        (ActResult::Done, true),
        (ActResult::NotAllowed, false),
        (ActResult::Unknown, false),
        (ActResult::Changed, false),
        (ActResult::Home, false),
        (ActResult::TimedOut, false),
        (ActResult::Unconfirmed, false),
        (ActResult::Other(9), false),
    ];
    for (result, keeps) in cases {
        let mut a = Actions::new(0);
        let mark = Mark(7);
        let seq = tap_sent(&mut a, pause(1), Some(mark), at(0));
        assert!(a.marked(mark), "{result:?}: shown at once");
        let ended = a.acted(answer(seq, result)).unwrap();
        assert_eq!(ended.action, pause(1));
        assert_eq!(ended.mark, Some(mark));
        assert_eq!(ended.end, End::Answered(result));
        assert_eq!(ended.keeps_mark(), keeps, "{result:?}");
        assert!(!a.marked(mark), "{result:?}: no longer shown as pending");
        assert!(!a.is_pending(&pause(1)));
        assert_eq!(a.expires_at(), None);
    }
}

#[test]
fn an_ended_pending_leaves_the_outbox_sent_or_not() {
    let mut a = Actions::new(0);
    let first = tap_sent(&mut a, pause(1), None, at(0));
    a.tap(pause(2), None, at(0)).unwrap();
    a.acted(answer(first, ActResult::Done)).unwrap();
    assert_eq!(a.take_unsent().unwrap().0.action, pause(2));
    assert_eq!(a.take_unsent(), None);

    a.tap(pause(3), None, at(1)).unwrap();
    assert!(a.tick(at(1) + WRITE_WAIT).is_some());
    assert!(a.tick(at(1) + WRITE_WAIT).is_some());
    assert_eq!(
        a.take_unsent(),
        None,
        "a timed-out tap is never written late"
    );
}

#[test]
fn a_late_unknown_or_repeated_answer_changes_nothing() {
    let mut a = Actions::new(0);
    let seq = tap_sent(&mut a, pause(1), Some(Mark(1)), at(0));
    assert_eq!(a.acted(answer(seq.wrapping_add(5), ActResult::Done)), None);
    assert!(a.is_pending(&pause(1)));
    assert!(a.marked(Mark(1)));

    let ended = a.tick(at(0) + WRITE_WAIT).unwrap();
    assert_eq!(ended.end, End::Silent);
    assert!(!ended.keeps_mark());
    assert_eq!(a.acted(answer(seq, ActResult::Done)), None, "late");

    let seq = tap_sent(&mut a, pause(1), None, at(30));
    assert!(a.acted(answer(seq, ActResult::Done)).is_some());
    assert_eq!(a.acted(answer(seq, ActResult::Done)), None, "repeated");
}

#[test]
fn an_answer_to_an_act_not_yet_sent_changes_nothing() {
    let mut a = Actions::new(0);
    let seq = a.tap(pause(1), Some(Mark(1)), at(0)).unwrap();
    assert_eq!(a.acted(answer(seq, ActResult::Done)), None);
    assert!(a.is_pending(&pause(1)));
    assert!(a.marked(Mark(1)));
    assert_eq!(a.take_unsent().unwrap().0.seq, seq);
    assert!(a.acted(answer(seq, ActResult::Done)).is_some());
}

#[test]
fn the_first_number_is_the_callers_so_an_old_answer_matches_nothing() {
    let mut before_restart = Actions::new(1000);
    let old = tap_sent(&mut before_restart, pause(1), None, at(0));

    let mut after = Actions::new(5000);
    let seq = tap_sent(&mut after, pause(1), None, at(0));
    assert_ne!(seq, old);
    assert_eq!(after.acted(answer(old, ActResult::Done)), None);
    assert!(after.is_pending(&pause(1)));
    assert!(after.acted(answer(seq, ActResult::Done)).is_some());
}

#[test]
fn a_write_times_out_at_twenty_seconds_and_a_read_at_forty() {
    let id = RecipeId([3; 16]);
    let reads = [
        Action::Cookbook { held: None },
        Action::Recipe { id, held: Some(4) },
        Action::Photo { id, rev: 1 },
    ];
    let writes = [
        pause(1),
        Action::Resume { id: 1 },
        Action::Dismiss { id: 1 },
        Action::StartTimer {
            key: 1,
            step: 0,
            seconds: 60,
        },
        Action::Unknown { kind: 77 },
    ];
    let step = Duration::from_secs(1);
    for (list, wait) in [(&reads[..], READ_WAIT), (&writes[..], WRITE_WAIT)] {
        for action in list {
            let mut a = Actions::new(0);
            a.tap(*action, None, at(0)).unwrap();
            assert_eq!(a.expires_at(), Some(at(0) + wait), "{action:?}");
            assert_eq!(a.tick(at(0) + wait - step), None, "{action:?}");
            let ended = a.tick(at(0) + wait).unwrap();
            assert_eq!((ended.action, ended.end), (*action, End::Silent));
            assert_eq!(a.tick(at(0) + wait), None);
            assert_eq!(a.expires_at(), None);
        }
    }
}

#[test]
fn a_tick_ends_the_earliest_first_whichever_slot_holds_it() {
    let mut a = Actions::new(0);
    // Slot order: late, early, middle.
    a.tap(pause(1), None, at(9)).unwrap();
    a.tap(pause(2), None, at(1)).unwrap();
    a.tap(pause(3), None, at(5)).unwrap();
    assert_eq!(a.expires_at(), Some(at(1) + WRITE_WAIT));
    let now = at(100);
    let order: Vec<Action> = std::iter::from_fn(|| a.tick(now))
        .map(|e| e.action)
        .collect();
    assert_eq!(order, [pause(2), pause(3), pause(1)]);
    assert_eq!(a.tick(now), None);
}

#[test]
fn the_oldest_unsent_tap_goes_out_first_even_from_a_reused_slot() {
    let mut a = Actions::new(0);
    let first = tap_sent(&mut a, pause(1), None, at(0)); // slot 0
    a.tap(pause(2), None, at(0)).unwrap(); // slot 1, unsent
    a.acted(answer(first, ActResult::Done)).unwrap(); // frees slot 0
    a.tap(Action::Resume { id: 3 }, None, at(1)).unwrap(); // reuses slot 0, newer
    assert_eq!(a.take_unsent().unwrap().0.action, pause(2));
    assert_eq!(a.take_unsent().unwrap().0.action, Action::Resume { id: 3 });
    assert_eq!(a.take_unsent(), None);
}

#[test]
fn a_wall_clock_step_changes_nothing() {
    // The waits take only steady instants: no wall time enters, so a step has nothing to move.
    // A tap at one instant ends by a later steady instant alone.
    let mut a = Actions::new(0);
    a.tap(pause(1), None, at(0)).unwrap();
    assert_eq!(a.tick(at(0)), None);
    assert_eq!(a.tick(at(19)), None);
    assert!(a.tick(at(20)).is_some());
}

#[test]
fn one_target_has_one_pending_action_until_it_ends() {
    let id = RecipeId([3; 16]);
    let other = RecipeId([4; 16]);
    let pairs = [
        (pause(1), Action::Resume { id: 1 }),
        (Action::Dismiss { id: 1 }, pause(1)),
        (
            Action::Recipe { id, held: None },
            Action::Recipe { id, held: Some(2) },
        ),
        (
            Action::Cookbook { held: None },
            Action::Cookbook { held: Some(1) },
        ),
        (Action::Photo { id, rev: 1 }, Action::Photo { id, rev: 2 }),
        (
            Action::StartTimer {
                key: 5,
                step: 0,
                seconds: 60,
            },
            Action::StartTimer {
                key: 5,
                step: 0,
                seconds: 60,
            },
        ),
    ];
    for (first, second) in pairs {
        let mut a = Actions::new(0);
        let seq = tap_sent(&mut a, first, None, at(0));
        assert!(a.is_pending(&second), "{second:?}");
        assert_eq!(
            a.tap(second, None, at(1)),
            Err(Refused::Pending),
            "{second:?}"
        );
        assert_eq!(
            a.expires_at(),
            Some(at(0) + a_wait(&first)),
            "time not restarted"
        );
        a.acted(answer(seq, ActResult::Home)).unwrap();
        assert!(a.tap(second, None, at(2)).is_ok(), "{second:?}");
    }

    // Other targets run side by side.
    let mut a = Actions::new(0);
    for action in [
        pause(1),
        pause(2),
        Action::Recipe { id, held: None },
        Action::Recipe {
            id: other,
            held: None,
        },
        Action::Photo { id, rev: 1 },
        Action::Cookbook { held: None },
    ] {
        a.tap(action, None, at(0)).unwrap();
    }
}

fn a_wait(action: &Action) -> Duration {
    match action {
        Action::Cookbook { .. } | Action::Recipe { .. } | Action::Photo { .. } => READ_WAIT,
        _ => WRITE_WAIT,
    }
}

#[test]
fn the_cap_refuses_a_ninth_loudly_and_a_freed_place_is_reused() {
    let mut a = Actions::new(0);
    let mut seqs = Vec::new();
    for id in 0..PENDING_MAX as u16 {
        seqs.push(a.tap(pause(id), None, at(0)).unwrap());
    }
    assert_eq!(a.tap(pause(99), None, at(0)), Err(Refused::Full));
    assert!(!a.is_pending(&pause(99)));
    for _ in 0..PENDING_MAX {
        assert!(a.take_unsent().is_some());
    }
    assert_eq!(a.take_unsent(), None, "the refused tap queued nothing");
    a.acted(answer(seqs[3], ActResult::Done)).unwrap();
    assert!(a.tap(pause(99), None, at(0)).is_ok());
}

#[test]
fn numbers_wrap_and_skip_those_still_pending() {
    let mut a = Actions::new(u16::MAX);
    let held = tap_sent(&mut a, pause(0), None, at(0));
    assert_eq!(held, u16::MAX);
    for n in 0..70_000u32 {
        let seq = tap_sent(&mut a, pause(1), None, at(0));
        assert_ne!(seq, held, "round {n}");
        a.acted(answer(seq, ActResult::Done)).unwrap();
    }
    assert!(a.is_pending(&pause(0)));
}
