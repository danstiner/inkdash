//! The cooking pages' part of [`Navigation`](crate::navigation::Navigation): the requests that
//! wait, the copy the open page draws from, and the picker's place in its lists.

use std::time::Instant;

use localepack::Strings;
use protocol::cooking::Cookbook;
use protocol::{Read, Request, Response, ToDevice, decode};

use crate::cooking::{Page, Tap, View};
use crate::picker::{self, Room, Row, Scope};
use crate::picker_screen::{self, Shown};
use crate::requests::Requests;
use crate::{App, cooking_frame};

pub struct Cook {
    pub view: View,
    requests: Requests,
    /// The cookbook the picker draws from, as the frame that came or was cached, in a buffer
    /// made at start. A copy that comes while the picker is open is not taken, so rows never
    /// move under a finger; the cache has it for the next open.
    book: Vec<u8>,
    scope: Scope,
    page: usize,
    shown: Shown,
    room: Room,
}

impl Cook {
    /// `bulk` is the most bytes a frame has.
    pub fn new(app: &App, bulk: usize) -> Cook {
        Cook {
            view: View::default(),
            requests: Requests::default(),
            book: Vec::with_capacity(bulk),
            scope: Scope::Home,
            page: 0,
            shown: Shown::new(app),
            room: picker_screen::room(app),
        }
    }

    /// A tap on the Cook button. `read` copies the cached cookbook's frame, if there is one,
    /// into the empty buffer.
    pub fn tap(&mut self, at: Instant, read: impl FnOnce(&mut Vec<u8>)) -> Tap {
        self.book.clear();
        read(&mut self.book);
        let held = cookbook(&self.book).map(|book| book.etag);
        self.home();
        self.view.tap(Page::Picker, held, &mut self.requests, at)
    }

    /// A bulk frame came. Says whether the waiting page opened on it.
    pub fn arrived(&mut self, frame: &[u8]) -> bool {
        if cookbook(frame).is_none() || !self.view.arrived(Page::Picker) {
            return false;
        }
        self.book.clear();
        self.book.extend_from_slice(frame);
        self.home();
        true
    }

    pub fn answered(&mut self, response: Response) {
        if let Some(ended) = self.requests.answered(response) {
            self.view.ended(ended);
        }
    }

    /// Ends the requests whose time is up at `at`.
    pub fn tick(&mut self, at: Instant) {
        while let Some(ended) = self.requests.tick(at) {
            self.view.ended(ended);
        }
    }

    pub fn take_unsent(&mut self) -> Option<Request> {
        self.requests.take_unsent()
    }

    pub fn expires_at(&self) -> Option<Instant> {
        self.requests.expires_at()
    }

    /// A tap on the row at `row` of the picker's page: a category or all recipes opens its
    /// list. A recipe opens with the recipe page.
    pub fn pick(&mut self, row: usize, pack: Option<Strings<'_>>) {
        let scope = match self.look(pack).and_then(|view| view.rows().nth(row)) {
            Some(Row::Category { index, .. }) => Scope::Category(index),
            Some(Row::All { .. }) => Scope::All,
            _ => return,
        };
        (self.scope, self.page) = (scope, 0);
    }

    /// The pager: a page on, or back.
    pub fn turn(&mut self, forward: bool, pack: Option<Strings<'_>>) {
        let Some((page, pages)) = self.look(pack).map(|view| (view.page, view.pages)) else {
            return;
        };
        self.page = if forward {
            (page + 1).min(pages.saturating_sub(1))
        } else {
            page.saturating_sub(1)
        };
    }

    /// Back to the first list.
    pub fn home(&mut self) {
        (self.scope, self.page) = (Scope::Home, 0);
    }

    /// What a draw of the open page depends on, besides the minute.
    pub fn place(&self) -> (View, Scope, usize) {
        (self.view, self.scope, self.page)
    }

    /// Gives `app` the frame's failure row and the picker's list.
    pub fn show(&mut self, app: &App, pack: Option<Strings<'_>>) {
        cooking_frame::show(app, pack, &self.view);
        let view = cookbook(&self.book)
            .and_then(|book| picker::view(&book, pack, self.scope, self.page, self.room));
        if let Some(view) = view {
            self.shown.show(app, &view);
        }
    }

    fn look<'a>(&'a self, pack: Option<Strings<'a>>) -> Option<picker::View<'a>> {
        picker::view(
            &cookbook(&self.book)?,
            pack,
            self.scope,
            self.page,
            self.room,
        )
    }
}

fn cookbook(frame: &[u8]) -> Option<Cookbook<'_>> {
    match decode::<ToDevice>(frame) {
        Ok(Read::Message(ToDevice::Cookbook(book))) => Some(book),
        _ => None,
    }
}
