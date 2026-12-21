//! Taps, answers, ticks and timeouts of the pending actions.

use protocol::cooking::RecipeId;
use protocol::{ActResult, Acted, Action, UtcSeconds};
use ui::actions::{Actions, End, Mark, PENDING_MAX, READ_WAIT_S, Refused, WRITE_WAIT_S};

const T0: UtcSeconds = UtcSeconds(1_800_000_000);

fn at(s: i64) -> UtcSeconds {
    UtcSeconds(T0.0 + s)
}

fn pause(id: u16) -> Action {
    Action::Pause { id }
}

fn answer(seq: u16, result: ActResult) -> Acted {
    Acted { seq, result }
}

#[test]
fn a_tap_is_queued_once_and_waits_for_its_answer() {
    let mut a = Actions::new();
    let seq = a.tap(pause(1), None, T0).unwrap();
    assert!(a.is_pending(&pause(1)));
    assert!(!a.is_pending(&pause(2)));
    let act = a.take_unsent().unwrap();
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
        let mut a = Actions::new();
        let mark = Mark(7);
        let seq = a.tap(pause(1), Some(mark), T0).unwrap();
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
    let mut a = Actions::new();
    let first = a.tap(pause(1), None, T0).unwrap();
    a.tap(pause(2), None, T0).unwrap();
    a.acted(answer(first, ActResult::Done)).unwrap();
    assert_eq!(a.take_unsent().unwrap().action, pause(2));
    assert_eq!(a.take_unsent(), None);

    a.tap(pause(3), None, at(1)).unwrap();
    assert!(a.tick(at(1 + WRITE_WAIT_S)).is_some());
    assert!(a.tick(at(WRITE_WAIT_S)).is_some());
    assert_eq!(
        a.take_unsent(),
        None,
        "a timed-out tap is never written late"
    );
}

#[test]
fn a_late_unknown_or_repeated_answer_changes_nothing() {
    let mut a = Actions::new();
    let seq = a.tap(pause(1), Some(Mark(1)), T0).unwrap();
    assert_eq!(a.acted(answer(seq.wrapping_add(5), ActResult::Done)), None);
    assert!(a.is_pending(&pause(1)));
    assert!(a.marked(Mark(1)));

    let ended = a.tick(at(WRITE_WAIT_S)).unwrap();
    assert_eq!(ended.end, End::Silent);
    assert!(!ended.keeps_mark());
    assert_eq!(a.acted(answer(seq, ActResult::Done)), None, "late");

    let seq = a.tap(pause(1), None, at(30)).unwrap();
    assert!(a.acted(answer(seq, ActResult::Done)).is_some());
    assert_eq!(a.acted(answer(seq, ActResult::Done)), None, "repeated");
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
    for (actions, wait) in [(&reads[..], READ_WAIT_S), (&writes[..], WRITE_WAIT_S)] {
        for action in actions {
            let mut a = Actions::new();
            a.tap(*action, None, T0).unwrap();
            assert_eq!(a.expires_at(), Some(at(wait)), "{action:?}");
            assert_eq!(a.tick(at(wait - 1)), None, "{action:?}");
            let ended = a.tick(at(wait)).unwrap();
            assert_eq!((ended.action, ended.end), (*action, End::Silent));
            assert_eq!(a.tick(at(wait)), None);
            assert_eq!(a.expires_at(), None);
        }
    }
}

#[test]
fn expiry_is_the_earliest_and_a_tick_ends_one_at_a_time() {
    let mut a = Actions::new();
    a.tap(Action::Cookbook { held: None }, None, T0).unwrap();
    a.tap(pause(1), None, at(5)).unwrap();
    a.tap(pause(2), None, at(6)).unwrap();
    assert_eq!(a.expires_at(), Some(at(5 + WRITE_WAIT_S)));
    let now = at(100);
    assert!(a.tick(now).is_some());
    assert!(a.tick(now).is_some());
    assert!(a.tick(now).is_some());
    assert_eq!(a.tick(now), None);
}

#[test]
fn the_same_action_twice_is_refused_until_it_ends() {
    let mut a = Actions::new();
    let seq = a.tap(pause(1), None, T0).unwrap();
    assert_eq!(a.tap(pause(1), None, at(1)), Err(Refused::Pending));
    assert_eq!(a.expires_at(), Some(at(WRITE_WAIT_S)), "time not restarted");
    a.acted(answer(seq, ActResult::Home)).unwrap();
    assert!(a.tap(pause(1), None, at(2)).is_ok());
}

#[test]
fn the_cap_refuses_a_ninth_loudly_and_a_freed_place_is_reused() {
    let mut a = Actions::new();
    let mut seqs = Vec::new();
    for id in 0..PENDING_MAX as u16 {
        seqs.push(a.tap(pause(id), None, T0).unwrap());
    }
    assert_eq!(a.tap(pause(99), None, T0), Err(Refused::Full));
    assert!(!a.is_pending(&pause(99)));
    for _ in 0..PENDING_MAX {
        assert!(a.take_unsent().is_some());
    }
    assert_eq!(a.take_unsent(), None, "the refused tap queued nothing");
    a.acted(answer(seqs[3], ActResult::Done)).unwrap();
    assert!(a.tap(pause(99), None, T0).is_ok());
}

#[test]
fn numbers_wrap_and_skip_those_still_pending() {
    let mut a = Actions::new();
    let held = a.tap(pause(0), None, T0).unwrap();
    for n in 0..70_000u32 {
        let seq = a.tap(pause(1), None, T0).unwrap();
        assert_ne!(seq, held, "round {n}");
        a.acted(answer(seq, ActResult::Done)).unwrap();
    }
    assert!(a.is_pending(&pause(0)));
}
