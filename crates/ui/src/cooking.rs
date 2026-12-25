//! Which cooking page shows. The device's alone, never sent.
//!
//! Every switch starts with a tap. A page the cache holds a copy of opens at once, and a
//! quiet request fetches a fresh copy for the next open. Otherwise the tap waits, the control
//! pressed, and the page opens when its copy arrives, or the control lets go when the request
//! ends without one. One switch waits at a time, and a copy for a switch that ended changes
//! nothing but the cache.
//!
//! The caller keeps the cache and the control's pressed look. It passes on every request
//! that ends, and closes the view when another page takes the screen.

use std::time::Instant;

use protocol::RequestKind;
use protocol::cooking::{ETag, RecipeId};

use crate::requests::{Ended, Requests};

/// A cooking page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Picker,
    Recipe(RecipeId),
}

impl Page {
    /// The request that fetches it, unless the add-on's copy is the cached one.
    fn request(self, cached_etag: Option<ETag>) -> RequestKind {
        match self {
            Page::Picker => RequestKind::Cookbook { cached_etag },
            Page::Recipe(id) => RequestKind::Recipe { id, cached_etag },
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

/// The rules' state.
#[derive(Default)]
pub struct View {
    /// The page a tap is waiting to open: its control shows pressed.
    pub waiting: Option<Page>,
    /// The cooking page that is open.
    pub shown: Option<Page>,
}

impl View {
    /// A tap on a control that opens `page`. `cached_etag` is that of the copy the caller read
    /// from the cache, if there is one: the page opens on it at once. Without one the tap
    /// waits. It does nothing while another switch waits, or when no request can be made.
    pub fn tap(
        &mut self,
        page: Page,
        cached_etag: Option<ETag>,
        requests: &mut Requests,
        now: Instant,
    ) {
        if self.waiting.is_some() {
            return;
        }
        let requested = requests.request(page.request(cached_etag), now);
        if cached_etag.is_some() {
            self.shown = Some(page);
        } else if requested {
            self.waiting = Some(page);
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
    /// failure row shows. A late one changes nothing.
    ///
    /// The add-on sends a copy before the response to its request: pass the copy to
    /// [`arrived`](Self::arrived) first, or the response lets go of a page about to open.
    pub fn ended(&mut self, ended: Ended) -> bool {
        let ours = self.waiting.is_some() && self.waiting == Page::of(&ended.kind);
        if ours {
            self.waiting = None;
        }
        ours
    }

    /// Close, or another page takes the screen: the cooking page and a waiting switch end.
    pub fn close(&mut self) {
        *self = View::default();
    }
}
