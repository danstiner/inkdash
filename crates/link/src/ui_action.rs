//! What the UI needs from the link for each frame: the sink feeds in the changes a frame made
//! and whether it ended the offline mark, and is told once, at the frame's `Heard`, what to do.

use crate::{Change, Status};

/// What the UI needs from the link: built up over a frame's changes, done at its end. It is
/// `Nothing` after each `Heard`, so nothing carries over from one frame to the next. Every
/// frame's changes are followed by `Heard`; a status from `Link::tick` is not part of a frame and
/// is done at once.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum UiAction {
    #[default]
    Nothing,
    /// The UI runs its poll: the clock or the offline mark changed.
    Poll,
    /// The link's latest state goes to the UI, which then polls.
    PostState,
}

impl UiAction {
    /// Takes a link update into what the frame owes so far, and returns what to do now: the
    /// whole frame's action at its `Heard`, at once for a lost link, otherwise `Nothing`. A
    /// state, a status that comes from the add-on speaking (online, or an update needed) and the
    /// time all wait for the frame's `Heard`. Only a state is a post; a status and the time are
    /// polls, since the clock is set to the time and the UI reads the clock and the mark when it
    /// polls.
    pub fn link_update(&mut self, change: Change) -> UiAction {
        match change {
            Change::Connected => *self = UiAction::Nothing,
            Change::Time
            | Change::Acted(_)
            | Change::Bulk
            | Change::BulkRefused
            | Change::Status(Status::Online | Status::UpdateNeeded) => {
                *self = (*self).max(UiAction::Poll);
            }
            Change::State => *self = UiAction::PostState,
            Change::Status(Status::Lost | Status::NeverHeard) => {
                *self = (*self).max(UiAction::Poll);
                return std::mem::take(self);
            }
            Change::Heard => return std::mem::take(self),
        }
        UiAction::Nothing
    }

    /// Adds taking the offline mark off the panel to what the UI does: at least a poll, since
    /// the UI reads the mark when it polls.
    pub fn clear_offline(&mut self) {
        *self = (*self).max(UiAction::Poll);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the frame's changes, then its `Heard`, ask for. `cleared` is the offline mark ending
    /// at the `Heard`.
    fn frame(action: &mut UiAction, changes: &[Change], cleared: bool) -> Vec<UiAction> {
        let mut actions: Vec<UiAction> = changes.iter().map(|c| action.link_update(*c)).collect();
        if cleared {
            action.clear_offline();
        }
        actions.push(action.link_update(Change::Heard));
        actions
    }

    fn only_at_the_end(actions: &[UiAction], end: UiAction) {
        let (last, before) = actions.split_last().unwrap();
        assert!(
            before.iter().all(|a| *a == UiAction::Nothing),
            "{actions:?}"
        );
        assert_eq!(*last, end, "{actions:?}");
    }

    #[test]
    fn the_time_polls_once_at_the_end() {
        let mut action = UiAction::Nothing;
        only_at_the_end(&frame(&mut action, &[Change::Time], false), UiAction::Poll);
    }

    #[test]
    fn a_first_state_posts_the_state_once() {
        let mut action = UiAction::Nothing;
        let changes = [Change::Time, Change::Status(Status::Online), Change::State];
        only_at_the_end(&frame(&mut action, &changes, false), UiAction::PostState);
    }

    #[test]
    fn a_status_alone_polls_without_a_post() {
        let mut action = UiAction::Nothing;
        let online = [Change::Status(Status::Online)];
        only_at_the_end(&frame(&mut action, &online, false), UiAction::Poll);
    }

    #[test]
    fn posting_the_state_covers_a_poll() {
        let mut action = UiAction::Nothing;
        let changes = [Change::Time, Change::State];
        only_at_the_end(&frame(&mut action, &changes, false), UiAction::PostState);
    }

    #[test]
    fn a_heartbeat_with_the_mark_on_polls_once() {
        let mut action = UiAction::Nothing;
        let actions = frame(&mut action, &[Change::Time], true);
        only_at_the_end(&actions, UiAction::Poll);
    }

    #[test]
    fn contact_alone_polls_only_to_end_the_mark() {
        let mut action = UiAction::Nothing;
        only_at_the_end(&frame(&mut action, &[], false), UiAction::Nothing);
        only_at_the_end(&frame(&mut action, &[], true), UiAction::Poll);
    }

    #[test]
    fn a_status_of_update_needed_polls_at_the_end() {
        let mut action = UiAction::Nothing;
        let changes = [Change::Status(Status::UpdateNeeded)];
        only_at_the_end(&frame(&mut action, &changes, false), UiAction::Poll);
    }

    #[test]
    fn lost_from_a_tick_polls_at_once() {
        let mut action = UiAction::Nothing;
        assert_eq!(
            action.link_update(Change::Status(Status::Lost)),
            UiAction::Poll
        );
    }

    #[test]
    fn nothing_carries_over_to_the_next_frame() {
        let mut action = UiAction::Nothing;
        only_at_the_end(
            &frame(&mut action, &[Change::State], true),
            UiAction::PostState,
        );
        only_at_the_end(&frame(&mut action, &[], false), UiAction::Nothing);
        only_at_the_end(&frame(&mut action, &[Change::Time], false), UiAction::Poll);
        only_at_the_end(&frame(&mut action, &[], false), UiAction::Nothing);
    }

    #[test]
    fn a_new_connection_starts_empty() {
        let mut action = UiAction::Nothing;
        action.link_update(Change::Time);
        action.link_update(Change::State);
        assert_eq!(action.link_update(Change::Connected), UiAction::Nothing);
        only_at_the_end(&frame(&mut action, &[], false), UiAction::Nothing);
    }
}
