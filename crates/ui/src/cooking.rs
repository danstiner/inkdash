//! Which cooking page is open: the cookbook or one recipe.
//!
//! A tap on a cached page opens it at once and requests a fresh copy for the next open. A tap
//! on a page that is not cached waits, its control pressed, until the copy arrives or the
//! request ends. When it ends without a copy the failure row names the page until the next
//! tap or page. One page waits at a time.
//!
//! The caller owns the cache and passes on each copy that arrives and each request that ends.

use std::time::Instant;

use protocol::cooking::RecipeId;
use protocol::{ETag, RequestKind};

use crate::requests::{Ended, Requests};

/// A cooking page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Cookbook,
    Recipe(RecipeId),
}

impl Page {
    /// The request for the page. `etag` is the cached copy's.
    fn request(self, etag: Option<ETag>) -> RequestKind {
        match self {
            Page::Cookbook => RequestKind::Cookbook { etag },
            Page::Recipe(id) => RequestKind::Recipe { id, etag },
        }
    }

    fn of(kind: &RequestKind) -> Option<Page> {
        match *kind {
            RequestKind::Cookbook { .. } => Some(Page::Cookbook),
            RequestKind::Recipe { id, .. } => Some(Page::Recipe(id)),
            _ => None,
        }
    }
}

#[derive(Default)]
pub struct View {
    /// The page a tap waits to open. Its control shows pressed.
    pub waiting: Option<Page>,
    /// The open page.
    pub shown: Option<Page>,
    /// The page whose wait ended without a copy. The failure row names it.
    pub failed: Option<Page>,
}

impl View {
    /// A tap on the control that opens `page`. `etag` is the cached copy's, or `None` when the
    /// page is not cached. Does nothing while another page waits.
    pub fn tap(&mut self, page: Page, etag: Option<ETag>, requests: &mut Requests, now: Instant) {
        self.failed = None;
        if self.waiting.is_some() {
            return;
        }
        let requested = requests.request(page.request(etag), now);
        if etag.is_some() {
            self.shown = Some(page);
        } else if requested {
            self.waiting = Some(page);
        }
    }

    /// A copy of `page` arrived. True if it was the waiting page, which is now open.
    pub fn arrived(&mut self, page: Page) -> bool {
        if self.waiting != Some(page) {
            return false;
        }
        self.waiting = None;
        self.shown = Some(page);
        true
    }

    /// A request ended. True if it was the waiting page's, which has now failed.
    ///
    /// The add-on sends a copy before the response to its request. Call
    /// [`arrived`](Self::arrived) for the copy first, or the response ends the wait for a page
    /// that is about to open.
    pub fn ended(&mut self, ended: Ended) -> bool {
        let ours = self.waiting.is_some() && self.waiting == Page::of(&ended.kind);
        if ours {
            self.failed = self.waiting.take();
        }
        ours
    }

    /// Closes the open page and ends any wait.
    pub fn close(&mut self) {
        *self = View::default();
    }
}
