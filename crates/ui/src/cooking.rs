//! Which cooking page is open: the cookbook or one recipe.
//!
//! A tap on a page whose copy is held opens it at once and requests a fresh copy, which takes
//! the held one's place when it comes. A tap on a page with no copy waits, its control
//! pressed, until its request ends. The page opens then if its copy came; if not, the failure
//! row names the page until the next tap or page. One page waits at a time.
//!
//! The caller holds the copies and makes the requests. It passes on each request that ends,
//! and says whether the page's copy came with it.

use protocol::cooking::RecipeId;
use protocol::{ETag, RequestKind};

/// A cooking page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Cookbook,
    Recipe(RecipeId),
}

impl Page {
    /// The page `kind` requests, if it requests one.
    pub fn of(kind: RequestKind) -> Option<Page> {
        match kind {
            RequestKind::Cookbook { .. } => Some(Page::Cookbook),
            RequestKind::Recipe { id, .. } => Some(Page::Recipe(id)),
            _ => None,
        }
    }

    /// The page's key in the caller's cache: 0 for the cookbook, and the first 8 bytes of a
    /// recipe's id. Two that share one take each other's slot and nothing worse, for a frame
    /// names what it is.
    pub fn key(self) -> u64 {
        match self {
            Page::Cookbook => 0,
            Page::Recipe(id) => (u128::from_be_bytes(id.0) >> 64) as u64,
        }
    }

    /// The request for the page. `etag` is the held copy's.
    fn request(self, etag: Option<ETag>) -> RequestKind {
        match self {
            Page::Cookbook => RequestKind::Cookbook { etag },
            Page::Recipe(id) => RequestKind::Recipe { id, etag },
        }
    }
}

/// Where a page's copy comes from: the caller's cache, and the add-on.
pub trait Source {
    /// Puts the cached frame of `page` in `into`. With none, `into` is as it was, or empty.
    fn load(&mut self, page: Page, into: &mut Vec<u8>);

    /// Makes a request of the add-on and says whether it could.
    fn request(&mut self, kind: RequestKind) -> bool;
}

/// What makes requests, with no cache.
impl<F: FnMut(RequestKind) -> bool> Source for F {
    fn load(&mut self, _: Page, _: &mut Vec<u8>) {}

    fn request(&mut self, kind: RequestKind) -> bool {
        self(kind)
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
    /// A tap on the control that opens `page`. `etag` is the held copy's, or `None` when none
    /// is held. `request` makes a request and says whether it could. Does nothing while
    /// another page waits.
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
