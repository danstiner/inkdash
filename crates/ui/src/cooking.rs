//! Which cooking page is open: the cookbook or one recipe.
//!
//! A tap on a cached page opens it at once and requests a fresh copy for the next open. A tap
//! on a page that is not cached waits, its control pressed, until its request ends. The page
//! opens then if its copy came; if not, the failure row names the page until the next tap or
//! page. One page waits at a time.
//!
//! The caller owns the cache and makes the requests. It passes on each request that ends, and
//! says whether the page's copy came with it.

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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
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

    /// The request of `kind` ended. True if it was the waiting page's: the page is now open if
    /// `copy` says its copy is held, and has failed if not.
    ///
    /// `copy` is asked here, after the request ended, and not before: the add-on sends the copy
    /// before the response, so by now it has come if it ever will.
    pub fn ended(&mut self, kind: RequestKind, copy: impl FnOnce(Page) -> bool) -> bool {
        let Some(page) = self.waiting.filter(|page| page.request(None) == kind) else {
            return false;
        };
        self.waiting = None;
        if copy(page) {
            self.shown = Some(page);
        } else {
            self.failed = Some(page);
        }
        true
    }

    /// Closes the open page and ends any wait.
    pub fn close(&mut self) {
        *self = View::default();
    }
}
