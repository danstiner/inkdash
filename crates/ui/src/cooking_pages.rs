//! The cooking pages' part of [`Navigation`](crate::navigation::Navigation): the copy the open
//! page draws from, and the cookbook page's place in its list.

use localepack::Strings;
use protocol::cooking::Cookbook;
use protocol::{Read, RequestKind, ToDevice, decode};

use crate::cookbook_page::{self, Room};
use crate::cookbook_screen::{self, Shown};
use crate::cooking::{Page, View};
use crate::{App, cooking_frame};

pub struct CookingPages {
    pub view: View,
    /// The cookbook the page draws from, as the frame that came, in a buffer made at start.
    book: Vec<u8>,
    /// The cookbook page's page, counted from 0.
    page: usize,
    shown: Shown,
    room: Room,
}

impl CookingPages {
    /// `response_data_bytes` is the most bytes a cookbook's frame has.
    pub fn new(app: &App, response_data_bytes: usize) -> CookingPages {
        CookingPages {
            view: View::default(),
            book: Vec::with_capacity(response_data_bytes),
            page: 0,
            shown: Shown::new(app),
            room: cookbook_screen::room(app),
        }
    }

    /// A tap on the Cook button. Nothing is cached, so the page waits for its copy.
    pub fn tap(&mut self, request: impl FnOnce(RequestKind) -> bool) {
        self.view.tap(Page::Cookbook, None, request);
    }

    /// The request of `kind` ended. `take` swaps the frame that came last, if one came since
    /// the last take, with the buffer it is given.
    pub fn ended(&mut self, kind: RequestKind, take: impl FnOnce(&mut Vec<u8>) -> bool) {
        let book = &mut self.book;
        let waited = self.view.ended(kind, |page| match page {
            Page::Cookbook => take(book) && cookbook(book).is_some(),
            Page::Recipe(_) => false,
        });
        if waited {
            self.page = 0;
        }
    }

    /// The pager: a page on, or back.
    pub fn turn(&mut self, forward: bool, pack: Option<Strings<'_>>) {
        let Some(book) = cookbook(&self.book) else {
            return;
        };
        let view = cookbook_page::view(&book, pack, self.page, self.room);
        self.page = if forward {
            (view.page + 1).min(view.pages - 1)
        } else {
            view.page.saturating_sub(1)
        };
    }

    /// What a draw of the open page depends on, besides the minute.
    pub fn place(&self) -> (View, usize) {
        (self.view, self.page)
    }

    /// Gives `app` the frame's failure row and the cookbook page's list.
    pub fn show(&mut self, app: &App, pack: Option<Strings<'_>>) {
        cooking_frame::show(app, pack, &self.view);
        if let Some(book) = cookbook(&self.book) {
            let view = cookbook_page::view(&book, pack, self.page, self.room);
            self.shown.show(app, &view);
        }
    }
}

fn cookbook(frame: &[u8]) -> Option<Cookbook<'_>> {
    match decode::<ToDevice>(frame) {
        Ok(Read::Message(ToDevice::Cookbook(book))) => Some(book),
        _ => None,
    }
}
