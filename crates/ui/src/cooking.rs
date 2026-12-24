//! Which cooking page shows. The device's alone, never sent.
//!
//! Only a tap switches the page; no message does. A page whose data is held opens at once and
//! asks quietly for a fresh copy. Otherwise the tap waits, the control pressed, and the page
//! opens when its data arrives, or falls back as `ended` says. One switch waits at a time.
//! An answer for a switch that ended changes nothing but the cache, and a fresh copy of the
//! open page is drawn only if no touch has come since it opened.
//!
//! The caller keeps the cache, the control's pressed look, and the open page's touches and
//! idle time; this keeps the rules. Nothing allocates.

use std::time::Instant;

use protocol::cooking::RecipeId;
use protocol::{ActResult, Action};

use crate::actions::{Actions, End, Ended, Refused};

/// The rules' state.
#[derive(Default)]
pub struct View {
    switch: Option<Switch>,
    shown: Option<Shown>,
    /// The recipe a page that closed by itself had open, for Cook to reopen.
    kept: Option<RecipeId>,
}

impl View {
    /// Where Cook goes: the recipe a page closed by itself on, else the picker.
    pub fn cook(&self) -> Target {
        self.kept.map_or(Target::Picker, Target::Recipe)
    }

    /// The switch that is waiting: its control shows pressed.
    pub fn waiting(&self) -> Option<Target> {
        self.switch.map(|s| s.target)
    }

    /// The cooking page that is open.
    pub fn shown(&self) -> Option<Target> {
        self.shown.map(|s| s.target)
    }

    /// A tap on a control that opens `target`.
    pub fn tap(&mut self, target: Target, held: Held, actions: &mut Actions, now: Instant) -> Tap {
        if self.switch.is_some() {
            return Tap::Ignored;
        }
        let rev = match held {
            Held::Fresh(rev) => {
                // A refused ask only means one is already on its way.
                let _ = actions.tap(target.ask(Some(rev)), now);
                self.open(target, Some(rev));
                return Tap::Opened;
            }
            Held::Stale(rev) => Some(rev),
            Held::Nothing => None,
        };
        // An ask already pending was made with a copy the cache may have dropped since, so
        // its `Done` may bring nothing: the switch asks again once it ends.
        let reask = match actions.tap(target.ask(rev), now) {
            Ok(()) => false,
            Err(Refused::Pending) => true,
            Err(Refused::Full) => return Tap::Ignored,
        };
        self.switch = Some(Switch {
            target,
            stale: rev,
            reask,
        });
        Tap::Waiting
    }

    /// A copy of `target` of this `rev` arrived. `untouched` says no touch has come since the
    /// open page opened.
    pub fn arrived(&mut self, target: Target, rev: u32, untouched: bool) -> Arrival {
        if self.waiting() == Some(target) {
            self.open(target, Some(rev));
            return Arrival::Opened;
        }
        match &mut self.shown {
            Some(shown) if shown.target == target && untouched && shown.rev != Some(rev) => {
                shown.rev = Some(rev);
                Arrival::Redraw
            }
            _ => Arrival::Stored,
        }
    }

    /// An ask ended. Only the waiting switch's own ask settles anything: a late one changes
    /// nothing.
    pub fn ended(&mut self, ended: Ended, actions: &mut Actions, now: Instant) -> Settled {
        let Some(switch) = self.switch else {
            return Settled::Nothing;
        };
        if Target::of(&ended.action) != Some(switch.target) {
            return Settled::Nothing;
        }
        // The pending ask this one waited on has ended: ask with what is held now.
        if switch.reask && actions.tap(switch.target.ask(switch.stale), now).is_ok() {
            self.switch = Some(Switch {
                reask: false,
                ..switch
            });
            return Settled::Nothing;
        }
        self.switch = None;
        let Some(held) = switch.stale else {
            return Settled::LetGo;
        };
        // `Done` says the copy held is current, so it shows as it is; a failure shows it
        // without a plan.
        let plan = ended.end == End::Answered(ActResult::Done);
        self.open(switch.target, plan.then_some(held));
        Settled::Opened { plan }
    }

    /// Close, or another page takes the screen: the cooking page and a waiting switch end.
    pub fn close(&mut self) {
        self.switch = None;
        self.shown = None;
    }

    /// The open page closed by itself: its recipe is kept for Cook.
    pub fn idled(&mut self) {
        self.kept = match self.shown {
            Some(Shown {
                target: Target::Recipe(id),
                ..
            }) => Some(id),
            _ => None,
        };
        self.close();
    }

    fn open(&mut self, target: Target, rev: Option<u32>) {
        self.switch = None;
        self.shown = Some(Shown { target, rev });
        self.kept = None;
    }
}

/// A page a tap asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Picker,
    Recipe(RecipeId),
}

/// What the cache holds for a target when it is tapped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Held {
    Nothing,
    /// A copy of this `rev` that is not good to open on: a cookbook whose two days miss today.
    Stale(u32),
    /// A copy of this `rev` to open on. Any held recipe is.
    Fresh(u32),
}

/// What a tap did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tap {
    /// The page is open, from the cache.
    Opened,
    /// The control stays pressed until the data arrives or the ask ends.
    Waiting,
    /// Another switch is waiting, or no place is free for the ask: the tap does nothing.
    Ignored,
}

/// What a copy that arrived did to the panel. The caller stores it in the cache either way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrival {
    /// The waiting switch opened its page.
    Opened,
    /// The open, untouched page is drawn again from the copy.
    Redraw,
    /// Nothing on the panel changes.
    Stored,
}

/// What an ended ask did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Settled {
    Nothing,
    /// The page opened from the stale copy; `plan` says whether its plan shows (the add-on
    /// said the copy is current) or not (the ask failed or went unanswered).
    Opened {
        plan: bool,
    },
    /// The control lets go and the failure row shows.
    LetGo,
}

/// A switch waiting for data.
#[derive(Clone, Copy)]
struct Switch {
    target: Target,
    stale: Option<u32>,
    /// Waiting on an ask made earlier: ask again when it ends.
    reask: bool,
}

/// The page on screen and the `rev` it was drawn from; `None` when it has no plan.
#[derive(Clone, Copy)]
struct Shown {
    target: Target,
    rev: Option<u32>,
}

impl Target {
    /// The read that fetches it, unless the device holds `rev`.
    fn ask(self, held: Option<u32>) -> Action {
        match self {
            Target::Picker => Action::Cookbook { held },
            Target::Recipe(id) => Action::Recipe { id, held },
        }
    }

    fn of(action: &Action) -> Option<Target> {
        match *action {
            Action::Cookbook { .. } => Some(Target::Picker),
            Action::Recipe { id, .. } => Some(Target::Recipe(id)),
            _ => None,
        }
    }
}
