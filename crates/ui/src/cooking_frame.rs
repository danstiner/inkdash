//! What the cooking pages' frame and the Cook button say: the newest failure, the time and the
//! date, and whether the button waits.
//!
//! The failure row holds one failure, the newest. A reason raises it; silence only when what
//! was asked for is still missing. It goes at the next tap or when the page changes, never by
//! a clock of its own: the caller says so with `clear`. Nothing here allocates; Slint's texts
//! are set only when they differ, so a second look at the same words changes nothing.

use protocol::{ActResult, Action};
use slint::ComponentHandle;

use crate::actions::{End, Ended};
use crate::dashboard::ClockText;
use crate::strings::{Key, text};
use crate::{App, Cooking};

/// What failed, by the words the row says. The kind is the action's, not the add-on's reason:
/// the person can do nothing with the reason.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    Cookbook,
    Recipe,
    Timer,
    /// An action this build has no words for.
    NotDone,
}

impl Failure {
    /// The failure of `action` not happening.
    pub fn of(action: &Action) -> Failure {
        match action {
            Action::Cookbook { .. } => Failure::Cookbook,
            Action::Recipe { .. } | Action::Photo { .. } => Failure::Recipe,
            Action::StartTimer { .. }
            | Action::Pause { .. }
            | Action::Resume { .. }
            | Action::Dismiss { .. } => Failure::Timer,
            Action::Unknown { .. } => Failure::NotDone,
        }
    }

    /// The failure an ended action raises: a refusal or failure does, and silence does only when
    /// what was asked for is still `missing`. `Done` and `Changed` (what the action meant is no
    /// longer so, as a pause after the timer ended) raise nothing: nothing failed.
    pub fn raised(ended: &Ended, missing: bool) -> Option<Failure> {
        match ended.end {
            End::Answered(ActResult::Done | ActResult::Changed) => None,
            End::Answered(_) => Some(Failure::of(&ended.action)),
            End::Silent => missing.then(|| Failure::of(&ended.action)),
        }
    }

    fn key(self) -> Key {
        match self {
            Failure::Cookbook => Key::PackCookCookbookFailed,
            Failure::Recipe => Key::PackCookRecipeFailed,
            Failure::Timer => Key::PackCookTimerFailed,
            Failure::NotDone => Key::PackCookNotDone,
        }
    }
}

/// The frame's one failure.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Frame {
    failure: Option<Failure>,
}

impl Frame {
    pub const fn new() -> Self {
        Frame { failure: None }
    }

    pub const fn failure(&self) -> Option<Failure> {
        self.failure
    }

    /// Shows `failure` in place of any other; says whether the row changed.
    pub fn raise(&mut self, failure: Failure) -> bool {
        self.failure.replace(failure) != Some(failure)
    }

    /// Takes the row away, at the next tap or a page change; says whether one was showing.
    pub fn clear(&mut self) -> bool {
        self.failure.take().is_some()
    }

    /// The failure's words, in the pack's language or else English; none when there is none.
    pub fn words<'a>(&self, pack: Option<localepack::Strings<'a>>) -> &'a str {
        self.failure.map_or("", |f| text(pack, f.key()))
    }

    /// Gives the failure's words and whether the Cook button waits to the app; Slint redraws
    /// only what differs.
    pub fn apply(&self, app: &App, pack: Option<localepack::Strings<'_>>, waiting: bool) {
        let cooking = app.global::<Cooking>();
        let words = self.words(pack);
        if cooking.get_failure() != words {
            cooking.set_failure(words.into());
        }
        if cooking.get_pending() != waiting {
            cooking.set_pending(waiting);
        }
    }
}

/// Gives the frame's time and date: the clock's text, the minute it says. Slint redraws only a
/// text that changed, so a minute is the digits alone.
pub fn show_clock(app: &App, clock: &ClockText) {
    set_texts(
        app,
        [
            &clock.hours,
            &clock.separator,
            &clock.minutes,
            &clock.widest_hours,
            &clock.widest_minutes,
            &clock.weekday,
            &clock.date,
        ],
    );
}

/// The frame as the gallery shows it: a morning on a Thursday, and the cookbook failed.
pub fn show_sample(app: &App) {
    set_texts(app, ["9", ":", "41", "10", "08", "Thursday", "1 January"]);
    Frame {
        failure: Some(Failure::Cookbook),
    }
    .apply(app, None, false);
}

/// Sets the time's texts in the order of `Cooking`: hours, separator, minutes, the widest hours
/// and minutes, the weekday and the date; the ones that differ.
fn set_texts(app: &App, texts: [&str; 7]) {
    let cooking = app.global::<Cooking>();
    let [
        hours,
        separator,
        minutes,
        widest_hours,
        widest_minutes,
        weekday,
        date,
    ] = texts;
    macro_rules! set {
        ($get:ident, $set:ident, $text:expr) => {
            if cooking.$get() != $text {
                cooking.$set($text.into());
            }
        };
    }
    set!(get_hours, set_hours, hours);
    set!(get_separator, set_separator, separator);
    set!(get_minutes, set_minutes, minutes);
    set!(get_widest_hours, set_widest_hours, widest_hours);
    set!(get_widest_minutes, set_widest_minutes, widest_minutes);
    set!(get_weekday, set_weekday, weekday);
    set!(get_date, set_date, date);
}

#[cfg(test)]
mod tests {
    use protocol::cooking::RecipeId;

    use super::*;

    fn ended(action: Action, end: End) -> Ended {
        Ended {
            action,
            mark: None,
            end,
        }
    }

    const TIMER: Action = Action::Pause { id: 3 };

    #[test]
    fn each_kind_of_action_fails_in_its_own_words() {
        let kinds = [
            (Action::Cookbook { held: None }, Failure::Cookbook),
            (
                Action::Recipe {
                    id: RecipeId([7; 16]),
                    held: Some(1),
                },
                Failure::Recipe,
            ),
            (
                Action::Photo {
                    id: RecipeId([7; 16]),
                    rev: 1,
                },
                Failure::Recipe,
            ),
            (
                Action::StartTimer {
                    key: 1,
                    step: 0,
                    seconds: 60,
                },
                Failure::Timer,
            ),
            (Action::Pause { id: 1 }, Failure::Timer),
            (Action::Resume { id: 1 }, Failure::Timer),
            (Action::Dismiss { id: 1 }, Failure::Timer),
            (Action::Unknown { kind: 99 }, Failure::NotDone),
        ];
        let words: Vec<_> = kinds
            .iter()
            .map(|(a, f)| {
                assert_eq!(Failure::of(a), *f);
                Frame { failure: Some(*f) }.words(None)
            })
            .collect();
        assert_eq!(words[0], "Cookbook failed");
        assert_eq!(words[1], "Recipe failed");
        assert_eq!(words[3], "Timer failed");
        assert_eq!(words[7], "Not done");
    }

    #[test]
    fn a_failure_raises_a_row_changed_and_done_do_not_and_silence_only_when_what_was_asked_for_is_missing()
     {
        let answered = |r| ended(TIMER, End::Answered(r));
        for quiet in [ActResult::Done, ActResult::Changed] {
            assert_eq!(Failure::raised(&answered(quiet), true), None);
        }
        for result in [
            ActResult::NotAllowed,
            ActResult::Unknown,
            ActResult::Home,
            ActResult::TimedOut,
            ActResult::Unconfirmed,
            ActResult::Other(9),
        ] {
            assert_eq!(
                Failure::raised(&answered(result), false),
                Some(Failure::Timer)
            );
        }
        assert_eq!(Failure::raised(&ended(TIMER, End::Silent), false), None);
        assert_eq!(
            Failure::raised(&ended(TIMER, End::Silent), true),
            Some(Failure::Timer)
        );
    }

    #[test]
    fn the_newest_failure_replaces_the_one_showing_and_a_clear_takes_it_away() {
        let mut frame = Frame::new();
        assert!(!frame.clear());
        assert_eq!(frame.words(None), "");
        assert!(frame.raise(Failure::Cookbook));
        assert!(!frame.raise(Failure::Cookbook));
        assert!(frame.raise(Failure::Recipe));
        assert_eq!(frame.failure(), Some(Failure::Recipe));
        assert!(frame.clear());
        assert_eq!(frame.failure(), None);
    }

    #[test]
    fn a_pack_without_the_words_gives_english() {
        let frame = Frame {
            failure: Some(Failure::Timer),
        };
        let bytes = localepack::pack("xx", "test", &[], &[]).unwrap();
        let pack = localepack::parse(&bytes).unwrap();
        assert_eq!(frame.words(pack.strings()), "Timer failed");
    }
}
