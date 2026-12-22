//! Which cooking page shows, and when it closes. The device's alone, never sent.
//!
//! Only a tap switches the page; no message does. A page whose data is held opens at once and
//! asks quietly for a fresh copy. Otherwise the tap waits, the control pressed, and the page
//! opens when its data arrives, or falls back as `ended` says. One switch waits at a time.
//! An answer for a switch that ended changes nothing but the cache, and a fresh copy of the
//! open page is drawn only if no touch has come since it opened.
//!
//! The caller keeps the cache and the control's pressed look; this keeps the rules. It is made
//! at start and nothing allocates.

use std::time::{Duration, Instant};

use protocol::Action;
use protocol::cooking::RecipeId;

use protocol::ActResult;

use crate::actions::{Actions, End, Ended, Refused};
use crate::pages::{PageKind, Pages};

/// The rules' state.
#[derive(Clone, Copy, Default)]
pub struct View {
    switch: Option<Switch>,
    shown: Option<Shown>,
    /// The recipe a page that closed by itself had open, for Cook to reopen.
    kept: Option<RecipeId>,
}

impl View {
    pub const fn new() -> Self {
        View {
            switch: None,
            shown: None,
            kept: None,
        }
    }

    /// Where Cook goes: the recipe a page closed by itself on, else the picker.
    pub fn cook(&self) -> Target {
        self.kept.map_or(Target::Picker, Target::Recipe)
    }

    /// The recipe a page that closed by itself had open.
    pub fn kept(&self) -> Option<RecipeId> {
        self.kept
    }

    /// Whether a switch is waiting: its control shows pressed.
    pub fn waiting(&self) -> Option<Target> {
        self.switch.map(|s| s.target)
    }

    /// A tap on a control that opens `target`.
    pub fn tap(
        &mut self,
        target: Target,
        held: Held,
        actions: &mut Actions,
        pages: &mut Pages,
        at: Time,
    ) -> Tap {
        if self.switch.is_some() {
            return Tap::Ignored;
        }
        let rev = match held {
            Held::Fresh(rev) => {
                // A refused ask only means one is already on its way.
                let _ = actions.tap(target.ask(Some(rev)), None, at.steady);
                return Tap::Opened(self.open(target, Some(rev), pages, at.up));
            }
            Held::Stale(rev) => Some(rev),
            Held::Nothing => None,
        };
        // An ask already pending was made with a copy the cache may have dropped since, so
        // its `Done` may bring nothing: the switch asks again once it ends.
        let reask = match actions.tap(target.ask(rev), None, at.steady) {
            Ok(_) => false,
            Err(Refused::Pending) => true,
            Err(Refused::Full) => return Tap::Ignored,
        };
        self.switch = Some(Switch {
            target,
            stale: rev,
            from: pages.page(),
            reask,
        });
        Tap::Waiting
    }

    /// A copy of `target` of this `rev` arrived.
    pub fn arrived(
        &mut self,
        target: Target,
        rev: u32,
        pages: &mut Pages,
        up: Duration,
    ) -> Arrival {
        if let Some(switch) = self.switch.filter(|s| s.target == target) {
            self.switch = None;
            if pages.page() != switch.from {
                return Arrival::Stored;
            }
            return Arrival::Opened(self.open(target, Some(rev), pages, up));
        }
        match &mut self.shown {
            Some(shown)
                if shown.target == target
                    && pages.page() == Some(target.kind())
                    && pages.untouched()
                    && shown.rev != Some(rev) =>
            {
                shown.rev = Some(rev);
                Arrival::Redraw
            }
            _ => Arrival::Stored,
        }
    }

    /// An ask ended. Only the waiting switch's own ask settles anything: a late one changes
    /// nothing.
    pub fn ended(
        &mut self,
        ended: Ended,
        actions: &mut Actions,
        pages: &mut Pages,
        at: Time,
    ) -> Settled {
        let Some(switch) = self.switch else {
            return Settled::Nothing;
        };
        if Target::of(&ended.action) != Some(switch.target) {
            return Settled::Nothing;
        }
        if pages.page() != switch.from {
            self.switch = None;
            return Settled::Nothing;
        }
        if switch.reask {
            // The pending ask this one waited on has ended: ask with what is held now.
            if actions
                .tap(switch.target.ask(switch.stale), None, at.steady)
                .is_ok()
            {
                self.switch = Some(Switch {
                    reask: false,
                    ..switch
                });
                return Settled::Nothing;
            }
        }
        self.switch = None;
        let Some(held) = switch.stale else {
            return Settled::LetGo;
        };
        // `Done` says the copy held is current, so it shows as it is; a failure shows it
        // without a plan.
        let plan = ended.end == End::Answered(ActResult::Done);
        let kind = self.open(switch.target, plan.then_some(held), pages, at.up);
        Settled::Opened { kind, plan }
    }

    /// Back from the recipe to the picker, drawn from a cookbook of this `rev`.
    pub fn back(&mut self, rev: Option<u32>, pages: &mut Pages, up: Duration) -> PageKind {
        self.switch = None;
        self.open(Target::Picker, rev, pages, up)
    }

    /// Close: back to the dashboard, ending the switch and the recipe.
    pub fn close(&mut self, pages: &mut Pages) {
        self.switch = None;
        self.shown = None;
        self.kept = None;
        pages.close();
    }

    /// Closes a page that idled out; says whether one did. Its recipe is kept for Cook.
    pub fn tick(&mut self, pages: &mut Pages, up: Duration) -> bool {
        let shown = self.shown.filter(|s| pages.page() == Some(s.target.kind()));
        if !pages.tick(up) {
            return false;
        }
        self.switch = None;
        self.shown = None;
        self.kept = match shown {
            Some(Shown {
                target: Target::Recipe(id),
                ..
            }) => Some(id),
            _ => None,
        };
        true
    }

    /// A state with no Cook widget: a cooking page closes, and a switch waiting ends.
    pub fn widget_lost(&mut self, pages: &mut Pages) {
        if pages.page().is_some_and(PageKind::is_cooking) {
            self.close(pages);
        } else {
            self.switch = None;
        }
    }

    fn open(
        &mut self,
        target: Target,
        rev: Option<u32>,
        pages: &mut Pages,
        up: Duration,
    ) -> PageKind {
        let kind = target.kind();
        pages.open(kind, up);
        self.shown = Some(Shown { target, rev });
        self.kept = None;
        kind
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

/// The two clocks a call reads: the steady one the actions wait on, and the time since boot
/// the pages' idle time counts on.
#[derive(Clone, Copy, Debug)]
pub struct Time {
    pub steady: Instant,
    pub up: Duration,
}

/// What a tap did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tap {
    /// The page is open, from the cache.
    Opened(PageKind),
    /// The control stays pressed until the data arrives or the ask ends.
    Waiting,
    /// Another switch is waiting, or no place is free for the ask: the tap does nothing.
    Ignored,
}

/// What a copy that arrived did to the panel. The caller stores it in the cache either way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrival {
    /// The waiting switch opened its page.
    Opened(PageKind),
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
        kind: PageKind,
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
    /// The page showing at the tap: the switch opens only if it still is.
    from: Option<PageKind>,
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
    fn kind(self) -> PageKind {
        match self {
            Target::Picker => PageKind::Picker,
            Target::Recipe(_) => PageKind::Recipe,
        }
    }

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
