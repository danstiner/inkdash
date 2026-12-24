//! Taps, answers and timeouts of the pending actions.

use std::sync::OnceLock;
use std::time::{Duration, Instant};

use protocol::cooking::RecipeId;
use protocol::{ActResult, Acted, Action};
use ui::actions::{Actions, End, Ended, PENDING_MAX, READ_WAIT, Refused, WRITE_WAIT};

fn at(s: u64) -> Instant {
    static BASE: OnceLock<Instant> = OnceLock::new();
    *BASE.get_or_init(Instant::now) + Duration::from_secs(s)
}

fn pause(id: u16) -> Action {
    Action::Pause { id }
}

/// A tap the link has taken: its number.
fn tap_sent(a: &mut Actions, action: Action, now: Instant) -> u16 {
    a.tap(action, now).unwrap();
    a.take_unsent().unwrap().seq
}

fn answer(a: &mut Actions, seq: u16, result: ActResult) -> Option<Ended> {
    a.acted(Acted { seq, result })
}

#[test]
fn a_tap_is_taken_once_and_ends_at_its_answer() {
    let mut a = Actions::default();
    a.tap(pause(1), at(0)).unwrap();
    let act = a.take_unsent().unwrap();
    assert_eq!(act.action, pause(1));
    assert_eq!(a.take_unsent(), None);

    assert_eq!(
        answer(&mut a, act.seq.wrapping_add(1), ActResult::Done),
        None
    );
    let ended = answer(&mut a, act.seq, ActResult::Changed).unwrap();
    let end = End::Answered(ActResult::Changed);
    assert_eq!((ended.action, ended.end), (pause(1), end));
    assert_eq!(
        answer(&mut a, act.seq, ActResult::Changed),
        None,
        "repeated"
    );
    assert_eq!(a.expires_at(), None);
}

#[test]
fn a_pending_that_timed_out_is_not_sent_and_takes_no_answer() {
    let mut a = Actions::default();
    a.tap(pause(1), at(0)).unwrap();
    a.tick(at(0) + WRITE_WAIT).unwrap();
    assert_eq!(a.take_unsent(), None);

    let seq = tap_sent(&mut a, pause(1), at(30));
    a.tick(at(30) + WRITE_WAIT).unwrap();
    assert_eq!(answer(&mut a, seq, ActResult::Done), None);
}

#[test]
fn a_write_times_out_at_twenty_seconds_and_a_read_at_forty() {
    let id = RecipeId([3; 16]);
    let reads = [
        Action::Cookbook { held: None },
        Action::Recipe { id, held: Some(4) },
        Action::Photo { id, held: Some(1) },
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
        Action::Unknown,
    ];
    let step = Duration::from_secs(1);
    for (list, wait) in [(&reads[..], READ_WAIT), (&writes[..], WRITE_WAIT)] {
        for action in list {
            let mut a = Actions::default();
            a.tap(*action, at(0)).unwrap();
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
fn one_target_has_one_pending_action_until_it_ends() {
    let id = RecipeId([3; 16]);
    let other = RecipeId([4; 16]);
    let chip = Action::StartTimer {
        key: 5,
        step: 0,
        seconds: 60,
    };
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
        (
            Action::Photo { id, held: Some(1) },
            Action::Photo { id, held: Some(2) },
        ),
        (chip, chip),
    ];
    for (first, second) in pairs {
        let mut a = Actions::default();
        let seq = tap_sent(&mut a, first, at(0));
        assert_eq!(a.tap(second, at(1)), Err(Refused::Pending), "{second:?}");
        answer(&mut a, seq, ActResult::Home).unwrap();
        assert_eq!(a.tap(second, at(2)), Ok(()), "{second:?}");
    }

    // Other targets wait side by side: a photo is not its recipe.
    let mut a = Actions::default();
    for action in [
        pause(1),
        pause(2),
        Action::Recipe { id, held: None },
        Action::Recipe {
            id: other,
            held: None,
        },
        Action::Photo { id, held: Some(1) },
        Action::Cookbook { held: None },
    ] {
        a.tap(action, at(0)).unwrap();
    }
}

#[test]
fn a_ninth_tap_is_refused_and_a_freed_place_is_reused() {
    let mut a = Actions::default();
    for id in 0..PENDING_MAX as u16 {
        a.tap(pause(id), at(0)).unwrap();
    }
    assert_eq!(a.tap(pause(99), at(0)), Err(Refused::Full));
    let seqs: Vec<u16> = std::iter::from_fn(|| a.take_unsent())
        .map(|act| act.seq)
        .collect();
    assert_eq!(seqs.len(), PENDING_MAX, "the refused tap is not sent");
    answer(&mut a, seqs[3], ActResult::Done).unwrap();
    assert_eq!(a.tap(pause(99), at(0)), Ok(()));
}
