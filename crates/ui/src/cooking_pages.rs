//! The cooking pages' part of [`Navigation`](crate::navigation::Navigation): the copies the
//! open page draws from, the cookbook page's place in its list, and the recipe page's ticks
//! and pages.

use localepack::Strings;
use protocol::cooking::{Cookbook, Recipe};
use protocol::{Read, RequestKind, ToDevice, decode};

use crate::cookbook_page::{self, Room, Row};
use crate::cookbook_screen::{self, Shown};
use crate::cooking::{Page, View};
use crate::recipe::Ticks;
use crate::recipe_page::{self, Column};
use crate::{App, cooking_frame};

pub struct CookingPages {
    pub view: View,
    /// The cookbook the page draws from, as the frame that came, in a buffer made at start.
    book: Vec<u8>,
    /// The cookbook page's page, counted from 0.
    page: usize,
    shown: Shown,
    room: Room,
    /// The recipe the recipe page draws from, kept like `book`, and whether the page has yet
    /// to measure it.
    recipe: Vec<u8>,
    unmeasured: bool,
    recipe_page: recipe_page::Page,
}

/// See [`CookingPages::place`].
pub type Place = (View, usize, (Ticks, [usize; 2]));

impl CookingPages {
    /// `response_data_bytes` is the most bytes a cookbook's or a recipe's frame has.
    pub fn new(app: &App, response_data_bytes: usize) -> CookingPages {
        CookingPages {
            view: View::default(),
            book: Vec::with_capacity(response_data_bytes),
            page: 0,
            shown: Shown::new(app),
            room: cookbook_screen::room(app),
            recipe: Vec::with_capacity(response_data_bytes),
            unmeasured: false,
            recipe_page: recipe_page::Page::new(app),
        }
    }

    /// A tap on the Cook button. Nothing is cached, so the page waits for its copy.
    pub fn tap(&mut self, request: impl FnOnce(RequestKind) -> bool) {
        self.view.tap(Page::Cookbook, None, request);
    }

    /// A tap on the row at `row` of the cookbook page's page: its recipe waits for its copy.
    pub fn pick(
        &mut self,
        row: usize,
        pack: Option<Strings<'_>>,
        request: impl FnOnce(RequestKind) -> bool,
    ) {
        let Some(book) = cookbook(&self.book) else {
            return;
        };
        let view = cookbook_page::view(&book, pack, self.page, self.room);
        if let Some(Row::Recipe(entry)) = view.rows().nth(row) {
            self.view.tap(Page::Recipe(entry.id), None, request);
        }
    }

    /// The request of `kind` ended. `take` swaps the frame that came last, if one came since
    /// the last take, with the buffer it is given.
    pub fn ended(&mut self, kind: RequestKind, take: impl FnOnce(&mut Vec<u8>) -> bool) {
        let (book, kept) = (&mut self.book, &mut self.recipe);
        let waited = self.view.ended(kind, |page| match page {
            Page::Cookbook => take(book) && cookbook(book).is_some(),
            Page::Recipe(id) => take(kept) && recipe(kept).is_some_and(|recipe| recipe.id == id),
        });
        match self.view.shown {
            Some(Page::Cookbook) if waited => self.page = 0,
            Some(Page::Recipe(_)) if waited => self.unmeasured = true,
            _ => {}
        }
    }

    /// Up from a recipe: the cookbook page as it was left. False when no page is above the
    /// open one.
    pub fn up(&mut self) -> bool {
        let above = matches!(self.view.shown, Some(Page::Recipe(_)));
        if above {
            self.view.shown = Some(Page::Cookbook);
        }
        above
    }

    /// A tap on the ingredient at `index` of the open recipe.
    pub fn ticked(&mut self, index: usize) {
        self.recipe_page.tick(index);
    }

    /// A pager of the recipe page.
    pub fn turn_column(&mut self, column: Column, forward: bool) {
        self.recipe_page.turn(column, forward);
    }

    /// The cookbook page's pager: a page on, or back.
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
    pub fn place(&self) -> Place {
        (self.view, self.page, self.recipe_page.place())
    }

    /// Gives `app` the frame's failure row and the open page: the cookbook page's list, with
    /// the row that waits for its recipe pressed, or the recipe, measured at its first show.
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
        let Some(book) = cookbook(&self.book) else {
            return;
        };
        let view = cookbook_page::view(&book, pack, self.page, self.room);
        let pending = self.view.waiting.and_then(|page| {
            view.rows()
                .position(|row| matches!(row, Row::Recipe(entry) if Page::Recipe(entry.id) == page))
        });
        self.shown.show(app, &view, pending);
    }
}

fn cookbook(frame: &[u8]) -> Option<Cookbook<'_>> {
    match decode::<ToDevice>(frame) {
        Ok(Read::Message(ToDevice::Cookbook(book))) => Some(book),
        _ => None,
    }
}

fn recipe(frame: &[u8]) -> Option<Recipe<'_>> {
    match decode::<ToDevice>(frame) {
        Ok(Read::Message(ToDevice::Recipe(recipe))) => Some(recipe),
        _ => None,
    }
}
