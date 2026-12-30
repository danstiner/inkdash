//! The cooking pages' part of [`Navigation`](crate::navigation::Navigation): the copies the
//! open page draws from, the cookbook page's place in its list, and the recipe page's ticks,
//! pages and waiting chip.

use localepack::Strings;
use protocol::cooking::{Cookbook, Recipe};
use protocol::{ETag, PictureId, Read, RequestKind, ToDevice, decode};

use crate::cookbook_page::{self, Room, Row};
use crate::cookbook_screen::{self, Shown};
use crate::cooking::{Page, Source, View};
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
    /// What `book` and `recipe` hold, when it is a whole frame: the page it is a copy of, and
    /// its `etag`.
    held: [Option<(Page, ETag)>; 2],
    /// The photo the held recipe names.
    photo: Option<PictureId>,
}

/// A frame that is held, as it came, and its key in the caller's cache.
pub struct Held<'a> {
    pub key: u64,
    pub etag: ETag,
    pub frame: &'a [u8],
}

/// See [`CookingPages::place`].
pub type Place = (View, usize, recipe_page::Place, Option<ETag>);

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
            held: [None; 2],
            photo: None,
        }
    }

    /// A tap on the Cook button.
    pub fn tap(&mut self, source: &mut impl Source) {
        self.open(Page::Cookbook, source);
    }

    /// Opens `page` from the cached copy, or from the held one when `source` has none, or has
    /// it wait for one.
    fn open(&mut self, page: Page, source: &mut impl Source) {
        let i = index(page);
        source.load(page, [&mut self.book, &mut self.recipe][i]);
        self.name(i);
        self.view
            .tap(page, self.etag(page), |kind| source.request(kind));
        if self.view.shown == Some(page) {
            self.renew(page);
        }
    }

    /// The frames the pages hold, the cookbook's first, for the caller to cache.
    pub fn held(&self) -> impl Iterator<Item = Held<'_>> {
        let frames = [&self.book, &self.recipe];
        let named = self.held.iter().zip(frames);
        named.filter_map(|(held, frame)| {
            held.map(|(page, etag)| Held {
                key: page.key(),
                etag,
                frame,
            })
        })
    }

    /// Notes what the frame at `i` holds, after it changed.
    fn name(&mut self, i: usize) {
        let named = named([&self.book, &self.recipe][i]);
        self.held[i] = named.map(|(page, etag, _)| (page, etag));
        if i != index(Page::Cookbook) {
            self.photo = named.and_then(|(.., photo)| photo);
        }
    }

    /// The photo the open recipe names.
    pub fn photo(&self) -> Option<PictureId> {
        let [_, recipe] = self.held;
        let (held, _) = recipe?;
        (self.view.shown == Some(held))
            .then_some(self.photo)
            .flatten()
    }

    /// The `etag` of the held copy of `page`.
    fn etag(&self, page: Page) -> Option<ETag> {
        let (of, etag) = self.held[index(page)]?;
        (of == page).then_some(etag)
    }

    /// `page` is opened, or has a new copy: the cookbook page starts at its first page, and a
    /// recipe is measured again.
    fn renew(&mut self, page: Page) {
        match page {
            Page::Cookbook => self.page = 0,
            Page::Recipe(_) => self.unmeasured = true,
        }
    }

    /// A tap on the row at `row` of the cookbook page's page.
    pub fn pick(&mut self, row: usize, pack: Option<Strings<'_>>, source: &mut impl Source) {
        let picked = cookbook(&self.book).and_then(|book| {
            let view = cookbook_page::view(&book, pack, self.page, self.room);
            match view.rows().nth(row) {
                Some(Row::Recipe(entry)) => Some(entry.id),
                _ => None,
            }
        });
        if let Some(id) = picked {
            self.open(Page::Recipe(id), source);
        }
    }

    /// The request of `kind` ended. `take` swaps the frame that came for it, if one came, with
    /// the buffer it is given: the frame takes the place of the page's held copy, on the open
    /// page too. A timer's request lets its chip go.
    pub fn ended(&mut self, kind: RequestKind, take: impl FnOnce(&mut Vec<u8>) -> bool) {
        self.recipe_page.ended(kind);
        let Some(page) = Page::of(kind) else {
            return;
        };
        let i = index(page);
        if take([&mut self.book, &mut self.recipe][i]) {
            self.name(i);
            self.renew(page);
        }
        let held = self.etag(page).is_some();
        self.view.ended(kind, |_| held);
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

    /// A tap on a servings mark of the open recipe.
    pub fn serve(&mut self, more: bool) {
        if let Some(recipe) = recipe(&self.recipe) {
            self.recipe_page.serve(&recipe, more);
        }
    }

    /// A tap on the chip at `index` of the open recipe's method page.
    pub fn start(&mut self, index: usize, source: &mut impl Source) {
        if let Some(recipe) = recipe(&self.recipe) {
            self.recipe_page
                .start(&recipe, index, |kind| source.request(kind));
        }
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
        let etag = self.view.shown.and_then(|page| self.etag(page));
        (self.view, self.page, self.recipe_page.place(), etag)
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

/// Which of `book` and `recipe` holds `page`.
fn index(page: Page) -> usize {
    usize::from(page != Page::Cookbook)
}

/// The page `frame` is a copy of, its `etag`, and the photo a recipe names.
fn named(frame: &[u8]) -> Option<(Page, ETag, Option<PictureId>)> {
    match decode::<ToDevice>(frame) {
        Ok(Read::Message(ToDevice::Cookbook(book))) => Some((Page::Cookbook, book.etag, None)),
        Ok(Read::Message(ToDevice::Recipe(recipe))) => {
            Some((Page::Recipe(recipe.id), recipe.etag, recipe.photo))
        }
        _ => None,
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
