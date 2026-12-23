//! The Cook button's flow: a tap opens the picker from the cookbook held at once, or waits for the
//! add-on's cookbook, and a tap on a recipe does the same for the recipe page; an answer or a
//! silence settles the wait; the picker's own lists turn; and the loop knows when it next has
//! something to do.
//!
//! The rules are `cooking`'s, the pending asks are `actions`'s; this joins them with the
//! picker's place (its list and page), the recipe open and the failure row. It draws nothing
//! and decides only: each call says by a [`Reaction`] what the panel must do. Made at start;
//! nothing allocates.

use std::time::{Duration, Instant};

use localepack::Strings;
use protocol::cooking::{Cookbook, Day, RecipeId};
use protocol::{Act, Acted, TimeZone, UtcSeconds};

use crate::actions::{Actions, Ended};
use crate::cooking::{Arrival, Held, Settled, Tap, Target, Time, View};
use crate::cooking_frame::{Failure, Frame};
use crate::pages::{IDLE_CLOSE, PageKind, Pages};
use crate::picker::{self, Room, Row, Scope, View as Look};

/// What the panel does for a call, the most that any of its parts called for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Reaction {
    Nothing,
    /// What is on screen may differ: the pressed Cook button, the failure row, the list.
    Update,
    /// A cooking page opens (the picker, or the recipe from the picker or back): the whole
    /// screen is drawn.
    Open,
    /// The open page closes: the dashboard is drawn whole.
    Closed,
}

impl Reaction {
    /// `Update` when something changed, else nothing.
    pub fn of(changed: bool) -> Reaction {
        if changed {
            Reaction::Update
        } else {
            Reaction::Nothing
        }
    }
}

/// What the Cook button has in progress: the switch, the open picker and its place in it.
pub struct Cook {
    view: View,
    actions: Actions,
    pages: Pages,
    frame: Frame,
    scope: Scope,
    page: usize,
    /// Today's plan shows: the copy on screen is known current, or came by a fresh answer.
    plan: bool,
}

impl Cook {
    /// `first_seq` seeds the numbers of the asks, afresh each boot (see `Actions::new`).
    pub const fn new(first_seq: u16) -> Cook {
        Cook {
            view: View::new(),
            actions: Actions::new(first_seq),
            pages: Pages::new(IDLE_CLOSE),
            frame: Frame::new(),
            scope: Scope::Home,
            page: 0,
            plan: true,
        }
    }

    /// Whether a cooking page is open.
    pub fn open(&self) -> bool {
        self.page().is_some()
    }

    /// The cooking page that is open.
    pub fn page(&self) -> Option<PageKind> {
        self.pages.page().filter(|p| p.is_cooking())
    }

    /// Whether the picker is open.
    pub fn picker_open(&self) -> bool {
        self.pages.page() == Some(PageKind::Picker)
    }

    /// Whether a recipe is open.
    pub fn recipe_open(&self) -> bool {
        self.pages.page() == Some(PageKind::Recipe)
    }

    /// The recipe a page that closed by itself had open: Cook goes back to it.
    pub fn kept(&self) -> Option<RecipeId> {
        self.view.kept()
    }

    /// Whether the Cook button waits for its data and shows pressed.
    pub fn waiting(&self) -> bool {
        self.view.waiting().is_some()
    }

    /// The failure row.
    pub fn frame(&self) -> &Frame {
        &self.frame
    }

    /// A tap on the Cook button, with what the cookbook in memory is good for. A held cookbook
    /// opens the picker at once and asks quietly for a fresh one; otherwise the button waits.
    pub fn tap(&mut self, held: Held, at: Time) -> Reaction {
        let cleared = self.frame.clear();
        let tap = self
            .view
            .tap(Target::Picker, held, &mut self.actions, &mut self.pages, at);
        match tap {
            Tap::Opened(_) => {
                self.start(true);
                Reaction::Open
            }
            Tap::Waiting => Reaction::Update,
            Tap::Ignored => Reaction::of(cleared),
        }
    }

    /// A tap on a recipe (a row or a planned meal), or on Cook with a recipe kept, with what
    /// memory or the cache holds of it. A held recipe opens at once and asks quietly for a
    /// fresh one; otherwise the tap waits for it.
    pub fn tap_recipe(&mut self, id: RecipeId, held: Held, at: Time) -> Reaction {
        let cleared = self.frame.clear();
        let tap = self.view.tap(
            Target::Recipe(id),
            held,
            &mut self.actions,
            &mut self.pages,
            at,
        );
        match tap {
            Tap::Opened(_) => Reaction::Open,
            Tap::Waiting => Reaction::Update,
            Tap::Ignored => Reaction::of(cleared),
        }
    }

    /// The next ask for the link, with when it may no longer be written. Call after a tap or
    /// an end until it gives none.
    pub fn outgoing(&mut self) -> Option<(Act, Instant)> {
        self.actions.take_unsent()
    }

    /// The add-on's answer to an ask.
    pub fn acted(&mut self, acted: Acted, at: Time) -> Reaction {
        match self.actions.acted(acted) {
            Some(ended) => self.settle(ended, at),
            None => Reaction::Nothing,
        }
    }

    /// Ends the asks whose time is up.
    pub fn expire(&mut self, at: Time) -> Reaction {
        let mut reaction = Reaction::Nothing;
        while let Some(ended) = self.actions.tick(at.steady) {
            reaction = reaction.max(self.settle(ended, at));
        }
        reaction
    }

    /// A cookbook of this `rev` arrived. The page draws it only as this says, and [`fate`] says
    /// what the caller does with it.
    pub fn cookbook(&mut self, rev: u32, up: Duration) -> Reaction {
        match self.view.arrived(Target::Picker, rev, &mut self.pages, up) {
            Arrival::Opened(_) => {
                self.frame.clear();
                self.start(true);
                Reaction::Open
            }
            // A copy that just arrived is current.
            Arrival::Redraw => {
                self.plan = true;
                Reaction::Update
            }
            Arrival::Stored => {
                // Held back for a page that is not the picker, it shows with its plan when the
                // picker comes back.
                self.plan |= !self.picker_open();
                Reaction::Nothing
            }
        }
    }

    /// A recipe of this `id` and `rev` arrived. The page draws it only as this says, and
    /// [`fate`] says what the caller does with it.
    pub fn recipe(&mut self, id: RecipeId, rev: u32, up: Duration) -> Reaction {
        match self
            .view
            .arrived(Target::Recipe(id), rev, &mut self.pages, up)
        {
            Arrival::Opened(_) => {
                self.frame.clear();
                Reaction::Open
            }
            Arrival::Redraw => Reaction::Update,
            Arrival::Stored => Reaction::Nothing,
        }
    }

    /// Back from the recipe to the picker, which is drawn from a cookbook of this `rev`.
    pub fn back_to_picker(&mut self, rev: Option<u32>, up: Duration) -> Reaction {
        if !self.recipe_open() {
            return Reaction::Nothing;
        }
        self.frame.clear();
        self.view.back(rev, &mut self.pages, up);
        Reaction::Open
    }

    /// A touch: the open page is not idle.
    pub fn touched(&mut self, up: Duration) {
        self.pages.touched(up);
    }

    /// Close: back to the dashboard.
    pub fn close(&mut self) -> Reaction {
        let was = self.open();
        let waiting = self.waiting();
        self.view.close(&mut self.pages);
        let cleared = self.frame.clear() || waiting;
        if was {
            Reaction::Closed
        } else {
            Reaction::of(cleared)
        }
    }

    /// Closes the page that has been idle for its hour.
    pub fn idle(&mut self, up: Duration) -> Reaction {
        if self.view.tick(&mut self.pages, up) {
            self.frame.clear();
            Reaction::Closed
        } else {
            Reaction::Nothing
        }
    }

    /// A state with no Cook button: the page closes, and a wait for data ends.
    pub fn button_lost(&mut self) -> Reaction {
        let was = self.open();
        let waiting = self.waiting();
        self.view.widget_lost(&mut self.pages);
        let cleared = self.frame.clear();
        if was {
            Reaction::Closed
        } else {
            Reaction::of(waiting || cleared)
        }
    }

    /// What the picker says now, for the cookbook held (if any) at `now`. Without the plan when
    /// the copy shown is one the add-on did not confirm; the page falls back to the first list
    /// when its category is no longer in the cookbook.
    pub fn look<'a>(
        &mut self,
        book: Option<&Cookbook<'a>>,
        zone: &TimeZone,
        now: UtcSeconds,
        pack: Option<Strings<'a>>,
    ) -> Option<Look<'a>> {
        let none: &[Day<'a>] = &[];
        let book = book.map(|b| {
            if self.plan {
                *b
            } else {
                Cookbook {
                    planned: none.into(),
                    ..*b
                }
            }
        });
        let look = picker::view(
            book.as_ref(),
            zone,
            now,
            pack,
            self.scope,
            self.page,
            Room::E1003,
        );
        if look.is_none() && self.scope != Scope::Home {
            self.start(self.plan);
            return picker::view(
                book.as_ref(),
                zone,
                now,
                pack,
                self.scope,
                self.page,
                Room::E1003,
            );
        }
        look
    }

    /// Back from a list to the first. The failure row goes with a change of list.
    pub fn go_back(&mut self) -> Reaction {
        let moved = self.scope != Scope::Home;
        self.scope = Scope::Home;
        self.page = 0;
        self.moved(moved)
    }

    /// The pager: a page on from `look`, or back.
    pub fn turn(&mut self, look: &Look<'_>, forward: bool) -> Reaction {
        let page = if forward {
            (look.page + 1).min(look.pages - 1)
        } else {
            look.page.saturating_sub(1)
        };
        let moved = page != look.page;
        self.page = page;
        self.moved(moved)
    }

    /// A tap on a row of the list that opens `scope`, from [`list_of`].
    pub fn open_list(&mut self, scope: Scope) -> Reaction {
        self.scope = scope;
        self.page = 0;
        self.moved(true)
    }

    /// A tap on a row that opens nothing (a "+N more" note): only the failure row goes.
    pub fn no_list(&mut self) -> Reaction {
        self.moved(false)
    }

    /// A tap on the recipe page: the failure row goes, and the page is drawn if it changed or
    /// the row did.
    pub fn tapped(&mut self, changed: bool) -> Reaction {
        self.moved(changed)
    }

    /// A tap on the page: the failure row goes, and the list is drawn if it changed or the row did.
    fn moved(&mut self, moved: bool) -> Reaction {
        let cleared = self.frame.clear();
        Reaction::of(moved || cleared)
    }

    /// What the loop may wait for, as of `at`: the page's own `change` from the caller, its close,
    /// the asks' time limit, and whether the cache has a sector to write.
    pub fn waits(&self, change: Option<Duration>, at: Time, write: bool) -> Waits {
        Waits {
            change,
            close: self
                .pages
                .closes_at()
                .map(|closes| closes.saturating_sub(at.up)),
            expiry: self
                .actions
                .expires_at()
                .map(|ends| ends.saturating_duration_since(at.steady)),
            write,
        }
    }

    fn start(&mut self, plan: bool) {
        self.scope = Scope::Home;
        self.page = 0;
        self.plan = plan;
    }

    fn settle(&mut self, ended: Ended, at: Time) -> Reaction {
        let open = self.open();
        let settled = self
            .view
            .ended(ended, &mut self.actions, &mut self.pages, at);
        // A failure shows only for what is still asked: the switch that ended with nothing to
        // show, a stale copy the ask failed to refresh, or the page still open. A late refusal,
        // or the first ask's during a new one, raises nothing.
        let failure = match settled {
            Settled::LetGo => Some(Failure::of(&ended.action)),
            Settled::Opened { .. } => Failure::raised(&ended, false),
            Settled::Nothing if open => Failure::raised(&ended, false),
            Settled::Nothing => None,
        };
        let raised = failure.is_some_and(|f| self.frame.raise(f));
        match settled {
            Settled::Opened { kind, plan } => {
                if failure.is_none() {
                    self.frame.clear();
                }
                if kind == PageKind::Picker {
                    self.start(plan);
                }
                Reaction::Open
            }
            Settled::LetGo => Reaction::Update,
            Settled::Nothing => Reaction::of(raised),
        }
    }
}

/// The list a row opens: a category or all recipes; none for a recipe or a "+N more" note.
pub fn list_of(row: &Row<'_>) -> Option<Scope> {
    match *row {
        Row::Category { index, .. } => Some(Scope::Category(index)),
        Row::All { .. } => Some(Scope::All),
        Row::Recipe(_) | Row::More(_) => None,
    }
}

/// What a tap on a row opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opens {
    List(Scope),
    Recipe(RecipeId),
}

/// What a row opens: a list, a recipe, or nothing for a "+N more" note.
pub fn opens(row: &Row<'_>) -> Option<Opens> {
    match *row {
        Row::Recipe(entry) => Some(Opens::Recipe(entry.id)),
        _ => list_of(row).map(Opens::List),
    }
}

/// What becomes of a cookbook or a recipe that arrived, given what `Cook::cookbook` or
/// `Cook::recipe` said and whether its page is `open`. A touched page keeps its copy, so a
/// newer one waits for it to close; a resend of the copy held is dropped, and holds nothing up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fate {
    /// Nothing changes: the copy held has this `rev`, and nothing draws it again.
    Drop,
    /// It waits until the page closes.
    Wait,
    /// It replaces the copy held.
    Keep,
}

/// See [`Fate`]. `same_rev`: the copy held is the one that arrived, at its `rev`.
pub fn fate(reaction: Reaction, open: bool, same_rev: bool) -> Fate {
    match (reaction, open, same_rev) {
        (Reaction::Nothing, _, true) => Fate::Drop,
        (Reaction::Nothing, true, false) => Fate::Wait,
        _ => Fate::Keep,
    }
}

/// What the cookbook in memory is good for at a tap: a cookbook whose two days hold today opens the
/// picker as it is; an older one only asks again.
pub fn held(book: Option<&Cookbook<'_>>, zone: Option<&TimeZone>, now: Option<UtcSeconds>) -> Held {
    let Some(book) = book else {
        return Held::Nothing;
    };
    match zone.zip(now) {
        Some((zone, now)) if picker::covers_today(book, zone, now) => Held::Fresh(book.rev),
        _ => Held::Stale(book.rev),
    }
}

/// What the cache holds that memory lacks: a message a page could not show now went straight
/// to the cache, and a tap may wait for the cache's copy. Memory reads it back only when
/// nothing disturbs the page and the cache has nothing else to do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Newer {
    /// A cookbook newer than memory's.
    pub book: bool,
    /// A recipe newer than memory's, or another one.
    pub recipe: Option<RecipeId>,
    /// A recipe a tap waits for.
    pub want: Option<RecipeId>,
}

/// A copy to read back from the cache into memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reload {
    Cookbook,
    Recipe(RecipeId),
}

impl Newer {
    /// The next copy to read, with its flag taken. Nothing while `busy` (a write open, a
    /// message waiting for the cache, or memory newer than the cache's: it goes first, so
    /// that nothing in memory is lost), and nothing for a page that is open and showing the
    /// kind. `held` is the recipe in memory: a wanted one it already is is not read.
    pub fn next(
        &mut self,
        picker_open: bool,
        recipe_open: bool,
        held: Option<RecipeId>,
        busy: bool,
    ) -> Option<Reload> {
        if busy {
            return None;
        }
        if self.book && !picker_open {
            self.book = false;
            return Some(Reload::Cookbook);
        }
        if let Some(id) = self.recipe.filter(|_| !recipe_open) {
            self.recipe = None;
            return Some(Reload::Recipe(id));
        }
        let id = self.want.take()?;
        (!recipe_open && held != Some(id)).then_some(Reload::Recipe(id))
    }

    /// Whether `next` has something to give once the cache is not busy.
    pub fn due(&self, picker_open: bool, recipe_open: bool) -> bool {
        self.book && !picker_open || self.recipe.is_some() && !recipe_open || self.want.is_some()
    }
}

/// What the loop is waiting for, each as the time from now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Waits {
    /// The open page changes by itself: the minute in its frame, the plan's day.
    pub change: Option<Duration>,
    /// The open page closes for being idle.
    pub close: Option<Duration>,
    /// The first ask runs out of time.
    pub expiry: Option<Duration>,
    /// The cache has a sector to write.
    pub write: bool,
}

/// Why the loop wakes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Due {
    Write,
    Expiry,
    Close,
    Change,
}

impl Waits {
    /// The earliest reason and how long to it. A sector to write is due now. Of two at once, an
    /// ask ending goes first (it may open the page), then the close: a page about to close is
    /// not drawn again.
    pub fn soonest(self) -> Option<(Due, Duration)> {
        if self.write {
            return Some((Due::Write, Duration::ZERO));
        }
        [
            (Due::Expiry, self.expiry),
            (Due::Close, self.close),
            (Due::Change, self.change),
        ]
        .into_iter()
        .filter_map(|(due, wait)| Some((due, wait?)))
        .min_by_key(|&(_, wait)| wait)
    }
}
