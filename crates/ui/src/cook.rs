//! The cooking pages' part of [`Navigation`](crate::navigation::Navigation): the requests that
//! wait, the copy the open page draws from, the picker's place in its lists and the recipe
//! page's ticks and pages.

use std::time::Instant;

use localepack::Strings;
use protocol::cooking::{Cookbook, Recipe};
use protocol::{Read, Request, Response, ToDevice, decode};

use crate::cooking::{Page, Tap, View};
use crate::picker::{self, Room, Row, Scope};
use crate::picker_screen::{self, Shown};
use crate::recipe::Ticks;
use crate::recipe_page::{self, Column};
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
    /// The recipe the recipe page draws from, kept like `book`, and whether the page has yet
    /// to measure it.
    recipe: Vec<u8>,
    unmeasured: bool,
    recipe_page: recipe_page::Page,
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
            recipe: Vec::with_capacity(bulk),
            unmeasured: false,
            recipe_page: recipe_page::Page::new(app),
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
        let (page, kept) = match decode::<ToDevice>(frame) {
            Ok(Read::Message(ToDevice::Cookbook(_))) => (Page::Picker, &mut self.book),
            Ok(Read::Message(ToDevice::Recipe(recipe))) => {
                (Page::Recipe(recipe.id), &mut self.recipe)
            }
            _ => return false,
        };
        if !self.view.arrived(page) {
            return false;
        }
        kept.clear();
        kept.extend_from_slice(frame);
        match page {
            Page::Picker => self.home(),
            Page::Recipe(_) => self.unmeasured = true,
        }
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
    /// list, and a recipe its page, by the rules. `read` copies the cached frame of a page, if
    /// there is one, into the empty buffer.
    pub fn pick(
        &mut self,
        row: usize,
        pack: Option<Strings<'_>>,
        at: Instant,
        read: impl FnOnce(Page, &mut Vec<u8>),
    ) {
        let scope = match self.look(pack).and_then(|view| view.rows().nth(row)) {
            Some(Row::Category { index, .. }) => Scope::Category(index),
            Some(Row::All { .. }) => Scope::All,
            Some(Row::Recipe(entry)) => {
                let id = entry.id;
                let page = Page::Recipe(id);
                self.recipe.clear();
                read(page, &mut self.recipe);
                // The whole id: the cache finds a recipe by a part of it.
                let held = recipe(&self.recipe).filter(|r| r.id == id);
                let held = held.map(|r| r.etag);
                self.unmeasured = true;
                self.view.tap(page, held, &mut self.requests, at);
                return;
            }
            _ => return,
        };
        (self.scope, self.page) = (scope, 0);
    }

    /// Back: from a recipe to the picker as it was left, and in the picker to its first list.
    pub fn back(&mut self) {
        match self.view.shown {
            Some(Page::Recipe(_)) => self.view.shown = Some(Page::Picker),
            _ => self.home(),
        }
    }

    /// A tap on the ingredient at `index` of the open recipe.
    pub fn ticked(&mut self, index: usize) {
        self.recipe_page.tick(index);
    }

    /// A pager of the recipe page.
    pub fn turn_column(&mut self, column: Column, forward: bool) {
        self.recipe_page.turn(column, forward);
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
    pub fn place(&self) -> Place {
        (self.view, self.scope, self.page, self.recipe_page.place())
    }

    /// Gives `app` the frame's failure row and the open page: the picker's list, or the
    /// recipe, measured at its first show.
    pub fn show(&mut self, app: &App, pack: Option<Strings<'_>>) {
        cooking_frame::show(app, pack, &self.view);
        if let Some(Page::Recipe(_)) = self.view.shown {
            let Some(recipe) = recipe(&self.recipe) else {
                return;
            };
            if std::mem::take(&mut self.unmeasured) {
                self.recipe_page.open(app, &recipe, pack);
            }
            self.recipe_page.show(app, &recipe, pack);
            return;
        }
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

/// See [`Cook::place`].
pub type Place = (View, Scope, usize, (Ticks, [usize; 2]));

fn recipe(frame: &[u8]) -> Option<Recipe<'_>> {
    match decode::<ToDevice>(frame) {
        Ok(Read::Message(ToDevice::Recipe(recipe))) => Some(recipe),
        _ => None,
    }
}

fn cookbook(frame: &[u8]) -> Option<Cookbook<'_>> {
    match decode::<ToDevice>(frame) {
        Ok(Read::Message(ToDevice::Cookbook(book))) => Some(book),
        _ => None,
    }
}
