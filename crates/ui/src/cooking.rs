//! Which cooking page shows. The device's alone, never sent.
//!
//! Every switch starts with a tap. A page whose data is held opens at once and asks quietly
//! for a fresh copy. Otherwise the tap waits, the control pressed, and the page opens when
//! its data arrives. When the ask ends without it the control lets go, and the failure row
//! names the page until the next touch or page, or until its data comes after all. One switch
//! waits at a time. An answer for a switch that ended changes nothing but the cache, and a
//! fresh copy of the open page is drawn only if no touch has come since it opened.
//!
//! The caller keeps the cache, the control's pressed look and the open page's idle time. It
//! tells of every touch and every ask that ends, and of a close: also when another page
//! takes the screen, or a switch still waiting would open over it.

use std::time::Instant;

use protocol::Action;
use protocol::cooking::RecipeId;

use crate::actions::{Actions, Ended, Refused};

/// The rules' state.
#[derive(Default)]
pub struct View {
    /// The page a tap is waiting to open.
    switch: Option<Page>,
    shown: Option<Shown>,
    /// The recipe a page that closed by itself had open, for Cook to reopen.
    kept: Option<RecipeId>,
    /// The page whose switch ended without its data: the failure row names it.
    failed: Option<Page>,
}

impl View {
    /// Where Cook goes: the recipe a page closed by itself on, else the picker.
    pub fn cook(&self) -> Page {
        self.kept.map_or(Page::Picker, Page::Recipe)
    }

    /// The page a switch is waiting to open: its control shows pressed.
    pub fn waiting(&self) -> Option<Page> {
        self.switch
    }

    /// The page the failure row names.
    pub fn failed(&self) -> Option<Page> {
        self.failed
    }

    /// The cooking page that is open.
    pub fn shown(&self) -> Option<Page> {
        self.shown.map(|s| s.page)
    }

    /// A tap on a control that opens `page`, with the `rev` of the copy the cache holds.
    pub fn tap(
        &mut self,
        page: Page,
        held: Option<u32>,
        actions: &mut Actions,
        now: Instant,
    ) -> Tap {
        self.failed = None;
        if self.switch.is_some() {
            return Tap::Ignored;
        }
        // An ask already pending for the page serves this tap too.
        let asked = actions.tap(page.ask(held), now);
        if let Some(rev) = held {
            self.open(page, rev);
            return Tap::Opened;
        }
        if asked == Err(Refused::Full) {
            return Tap::Ignored;
        }
        self.switch = Some(page);
        Tap::Waiting
    }

    /// A copy of `page` of this `rev` arrived.
    pub fn arrived(&mut self, page: Page, rev: u32) -> Arrival {
        if self.switch == Some(page) {
            self.open(page, rev);
            return Arrival::Opened;
        }
        if self.failed == Some(page) {
            self.failed = None;
        }
        match &mut self.shown {
            Some(shown) if shown.page == page && !shown.touched && shown.rev != rev => {
                shown.rev = rev;
                Arrival::Redraw
            }
            _ => Arrival::Stored,
        }
    }

    /// An ask ended. Says whether it was the waiting switch's: the control lets go and the
    /// failure row shows. A late one changes nothing.
    ///
    /// The add-on sends a copy before the answer to its ask: pass the copy to
    /// [`arrived`](Self::arrived) first, or the answer lets go of a page about to open.
    pub fn ended(&mut self, ended: Ended) -> bool {
        if self.switch.is_none() || self.switch != Page::of(&ended.action) {
            return false;
        }
        self.failed = self.switch.take();
        // Or Cook would ask for the same recipe at every tap.
        self.kept = None;
        true
    }

    /// A touch anywhere on the panel.
    pub fn touched(&mut self) {
        self.failed = None;
        if let Some(shown) = &mut self.shown {
            shown.touched = true;
        }
    }

    /// Close, or another page takes the screen: the cooking page and a waiting switch end.
    pub fn close(&mut self) {
        self.switch = None;
        self.shown = None;
        self.failed = None;
    }

    /// The open page closed by itself: a recipe it had open is kept for Cook.
    pub fn idled(&mut self) {
        if let Some(Shown {
            page: Page::Recipe(id),
            ..
        }) = self.shown
        {
            self.kept = Some(id);
        }
        self.close();
    }

    fn open(&mut self, page: Page, rev: u32) {
        self.switch = None;
        self.shown = Some(Shown {
            page,
            rev,
            touched: false,
        });
        self.kept = None;
    }
}

/// A cooking page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Picker,
    Recipe(RecipeId),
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
    /// No page changes.
    Stored,
}

/// The page on screen and the `rev` it was drawn from.
#[derive(Clone, Copy)]
struct Shown {
    page: Page,
    rev: u32,
    /// A touch has come since it opened.
    touched: bool,
}

impl Page {
    /// The read that fetches it, unless the device holds `rev`.
    fn ask(self, held: Option<u32>) -> Action {
        match self {
            Page::Picker => Action::Cookbook { held },
            Page::Recipe(id) => Action::Recipe { id, held },
        }
    }

    fn of(action: &Action) -> Option<Page> {
        match *action {
            Action::Cookbook { .. } => Some(Page::Picker),
            Action::Recipe { id, .. } => Some(Page::Recipe(id)),
            _ => None,
        }
    }
}
