//! What the UI is owed for each frame: the sink feeds in the changes a frame made and the
//! facts the device learns, and is told once, at the frame's `Heard`, whether to wake the UI.

use crate::{Change, Status};

/// How the UI must be woken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Due {
    /// Not at all.
    Nothing,
    /// With no new data: the UI only has to run.
    Wake,
    /// With the link's latest state and status.
    Post,
}

/// What a frame owes the UI so far. It is empty after each `Heard`, so nothing carries over from
/// one frame to the next. Every frame's changes are followed by `Heard`; a status from `Link::tick`
/// is not part of a frame and is due at once.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Owed {
    wake: bool,
    post: bool,
}

impl Owed {
    pub const fn new() -> Owed {
        Owed {
            wake: false,
            post: false,
        }
    }

    /// The frame's time needs the UI awake.
    pub fn wake(&mut self) {
        self.wake = true;
    }

    /// Takes a change. `cleared` says the offline mark was on and the sink ended it for this
    /// change, which the UI learns only from a post. Gives what is due now: a state, a status
    /// that comes from the add-on speaking (online, or an update needed) and the time all wait
    /// for the frame's `Heard`; a lost link is due at once.
    pub fn change(&mut self, change: Change, cleared: bool) -> Due {
        self.post |= cleared;
        match change {
            Change::Connected => *self = Owed::new(),
            Change::Time => {}
            Change::State | Change::Status(Status::Online | Status::UpdateNeeded) => {
                self.post = true;
            }
            Change::Status(Status::Lost | Status::NeverHeard) => {
                self.post = true;
                return self.take();
            }
            Change::Heard => return self.take(),
        }
        Due::Nothing
    }

    fn take(&mut self) -> Due {
        let due = if self.post {
            Due::Post
        } else if self.wake {
            Due::Wake
        } else {
            Due::Nothing
        };
        *self = Owed::new();
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The due answers to a frame's changes, then its `Heard`, with `cleared` on the `Heard`.
    fn frame(owed: &mut Owed, changes: &[Change], cleared: bool) -> Vec<Due> {
        let mut dues: Vec<Due> = changes.iter().map(|c| owed.change(*c, false)).collect();
        dues.push(owed.change(Change::Heard, cleared));
        dues
    }

    fn only_at_the_end(dues: &[Due], end: Due) {
        let (last, before) = dues.split_last().unwrap();
        assert!(before.iter().all(|d| *d == Due::Nothing), "{dues:?}");
        assert_eq!(*last, end, "{dues:?}");
    }

    #[test]
    fn time_with_no_step_wakes_nothing() {
        let mut owed = Owed::new();
        only_at_the_end(&frame(&mut owed, &[Change::Time], false), Due::Nothing);
    }

    #[test]
    fn time_with_a_step_wakes_once_at_the_end() {
        let mut owed = Owed::new();
        owed.wake();
        only_at_the_end(&frame(&mut owed, &[Change::Time], false), Due::Wake);
    }

    #[test]
    fn a_first_state_posts_once() {
        let mut owed = Owed::new();
        let changes = [Change::Time, Change::Status(Status::Online), Change::State];
        only_at_the_end(&frame(&mut owed, &changes, false), Due::Post);
    }

    #[test]
    fn a_post_covers_a_wake() {
        let mut owed = Owed::new();
        owed.wake();
        let changes = [Change::Time, Change::State];
        only_at_the_end(&frame(&mut owed, &changes, false), Due::Post);
    }

    #[test]
    fn a_heartbeat_with_the_mark_on_posts_once() {
        let mut owed = Owed::new();
        owed.wake();
        let dues = frame(&mut owed, &[Change::Time], true);
        only_at_the_end(&dues, Due::Post);
    }

    #[test]
    fn contact_alone_posts_only_to_end_the_mark() {
        let mut owed = Owed::new();
        only_at_the_end(&frame(&mut owed, &[], false), Due::Nothing);
        only_at_the_end(&frame(&mut owed, &[], true), Due::Post);
    }

    #[test]
    fn a_status_of_update_needed_posts_at_the_end() {
        let mut owed = Owed::new();
        let changes = [Change::Status(Status::UpdateNeeded)];
        only_at_the_end(&frame(&mut owed, &changes, false), Due::Post);
    }

    #[test]
    fn lost_from_a_tick_posts_at_once() {
        let mut owed = Owed::new();
        assert_eq!(owed.change(Change::Status(Status::Lost), false), Due::Post);
    }

    #[test]
    fn nothing_carries_over_to_the_next_frame() {
        let mut owed = Owed::new();
        owed.wake();
        // A frame with the mark on takes the wake along with its post.
        only_at_the_end(&frame(&mut owed, &[Change::Time], true), Due::Post);
        only_at_the_end(&frame(&mut owed, &[Change::Time], false), Due::Nothing);
        owed.wake();
        only_at_the_end(&frame(&mut owed, &[Change::Time], false), Due::Wake);
        only_at_the_end(&frame(&mut owed, &[Change::Time], false), Due::Nothing);
    }

    #[test]
    fn a_new_connection_starts_empty() {
        let mut owed = Owed::new();
        owed.wake();
        owed.change(Change::State, false);
        assert_eq!(owed.change(Change::Connected, false), Due::Nothing);
        only_at_the_end(&frame(&mut owed, &[], false), Due::Nothing);
    }
}
