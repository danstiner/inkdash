//! Which cooking page shows. The device's alone, never sent.
//!
//! Every switch starts with a tap. A page whose data is held opens at once and asks quietly
//! for a fresh copy, which the next open shows. Otherwise the tap waits, the control pressed,
//! and the page opens when its data arrives. When the request ends without it the control
//! lets go, and the failure row names the page until the next tap or page. One switch waits
//! at a time, and a copy for a switch that ended changes nothing but the cache.
//!
//! The caller keeps the cache. It tells of every request that ends, and of a close: also
//! when another page takes the screen, or a switch still waiting would open over it.

use std::time::Instant;

use protocol::RequestKind;
use protocol::cooking::RecipeId;

use crate::requests::{Ended, Requests};

/// A cooking page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Picker,
    Recipe(RecipeId),
}

impl Page {
    /// The read that fetches it, unless the device holds this `etag`.
    fn read(self, held: Option<u32>) -> RequestKind {
        match self {
            Page::Picker => RequestKind::Cookbook { held },
            Page::Recipe(id) => RequestKind::Recipe { id, held },
        }
    }

    fn of(kind: &RequestKind) -> Option<Page> {
        match *kind {
            RequestKind::Cookbook { .. } => Some(Page::Picker),
            RequestKind::Recipe { id, .. } => Some(Page::Recipe(id)),
            _ => None,
        }
    }
}

/// What a tap did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tap {
    /// The page is open, from the cache.
    Opened,
    /// The control stays pressed until the data arrives or the request ends.
    Waiting,
    /// Another switch is waiting, or no request can be made: the tap does nothing.
    Ignored,
}

/// The rules' state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct View {
    /// The page a tap is waiting to open: its control shows pressed.
    pub waiting: Option<Page>,
    /// The cooking page that is open.
    pub shown: Option<Page>,
    /// The page whose switch ended without its data: the failure row names it.
    pub failed: Option<Page>,
}

impl View {
    /// A tap on a control that opens `page`, with the `etag` of the copy the cache holds.
    pub fn tap(
        &mut self,
        page: Page,
        held: Option<u32>,
        requests: &mut Requests,
        now: Instant,
    ) -> Tap {
        self.failed = None;
        if self.waiting.is_some() {
            return Tap::Ignored;
        }
        let asked = requests.ask(page.read(held), now);
        if held.is_some() {
            self.shown = Some(page);
            Tap::Opened
        } else if asked {
            self.waiting = Some(page);
            Tap::Waiting
        } else {
            Tap::Ignored
        }
    }

    /// A copy of `page` arrived, for the cache. Says whether the waiting switch opened on it.
    pub fn arrived(&mut self, page: Page) -> bool {
        if self.waiting != Some(page) {
            return false;
        }
        self.waiting = None;
        self.shown = Some(page);
        true
    }

    /// A request ended. Says whether it was the waiting switch's: the control lets go and the
    /// failure row names its page. A late one changes nothing.
    ///
    /// The add-on sends a copy before the answer to its request: pass the copy to
    /// [`arrived`](Self::arrived) first, or the answer lets go of a page about to open.
    pub fn ended(&mut self, ended: Ended) -> bool {
        let ours = self.waiting.is_some() && self.waiting == Page::of(&ended.kind);
        if ours {
            self.failed = self.waiting.take();
        }
        ours
    }

    /// Close, or another page takes the screen: the cooking page and a waiting switch end.
    pub fn close(&mut self) {
        *self = View::default();
    }
}
