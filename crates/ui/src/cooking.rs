//! Which cooking page is open: the cookbook or one recipe.
//!
//! A tap on a cached page opens it at once and requests a fresh copy for the next open. A tap
//! on a page that is not cached waits, its control pressed, until the copy arrives or the
//! request ends. When it ends without a copy the failure row names the page until the next
//! tap or page. One page waits at a time.
//!
//! The caller owns the cache and the pending requests. It makes each request, passes on each
//! copy that arrives, and says when the waiting page's request has ended.

use protocol::cooking::RecipeId;
use protocol::{ETag, RequestKind};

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
    /// page is not cached. `request` makes a request and says whether it could. Does nothing
    /// while another page waits.
    pub fn tap(
        &mut self,
        page: Page,
        etag: Option<ETag>,
        request: impl FnOnce(RequestKind) -> bool,
    ) {
        self.failed = None;
        if self.waiting.is_some() {
            return;
        }
        let requested = request(page.request(etag));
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

    /// The request the waiting page waits for, for the caller to ask whether it is pending.
    pub fn waits_for(&self) -> Option<RequestKind> {
        self.waiting.map(|page| page.request(None))
    }

    /// The request of [`waits_for`](Self::waits_for) is no longer pending. True if a page still
    /// waited, which has now failed.
    ///
    /// The add-on sends a copy before the response that ends its request, and the two can land
    /// between the caller's looks. Ask whether the request is pending first, then pass on a copy
    /// that arrived, then call this: the other order fails a page whose copy has come.
    pub fn ended(&mut self) -> bool {
        let Some(page) = self.waiting.take() else {
            return false;
        };
        self.failed = Some(page);
        true
    }

    /// Closes the open page and ends any wait.
    pub fn close(&mut self) {
        *self = View::default();
    }
}
