//! The recipe page's items: what `screens/recipe.slint` shows of the open recipe, as
//! [`recipe::Pages`](crate::recipe::Pages) breaks its two columns, with its ticks and the page
//! each column is on.

use std::rc::Rc;

use localepack::Strings;
use protocol::cooking::{DURATIONS_MAX, Ingredient, Recipe, RecipeId, Step};
use slint::{ComponentHandle, Model, VecModel};

use crate::recipe::{
    self, CHIP, CHIP_GAP, CHIP_PAD, CHIP_ROOM, Pages, StepRow, Ticks, chip_places, chip_rows,
};
use crate::strings::{Key, text};
use crate::timers::countdown;
use crate::{App, ChipItem, IngredientItem, ItemKind, Recipe as Say, StepItem};

/// The most items a page holds: a column has 1132 px, and the least an item takes is a
/// heading's 56 (an ingredient's), or a heading's and the gap to the next (a step's).
const INGREDIENT_ITEMS: usize = 20;
const STEP_ITEMS: usize = 14;
const CHIP_ITEMS: usize = STEP_ITEMS * DURATIONS_MAX;

/// A column of the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
    Ingredients,
    Steps,
}

/// The open recipe's page, for one app.
pub struct Page {
    pages: Pages,
    ticks: Ticks,
    /// The page each column is on, from 0: the ingredients', then the steps'.
    on: [usize; 2],
    /// The recipe and the copy of it that the ticks and the pages belong to.
    held: Option<(RecipeId, u32)>,
    ingredients: Rc<VecModel<IngredientItem>>,
    steps: Rc<VecModel<StepItem>>,
    chips: Rc<VecModel<ChipItem>>,
}

impl Page {
    /// Gives `app` the page's items, as many as a page holds.
    pub fn new(app: &App) -> Page {
        fn blank<T: Clone + Default + 'static>(n: usize) -> Rc<VecModel<T>> {
            Rc::new(VecModel::from(vec![T::default(); n]))
        }
        let page = Page {
            pages: Pages::new(),
            ticks: Ticks::NONE,
            on: [0; 2],
            held: None,
            ingredients: blank(INGREDIENT_ITEMS),
            steps: blank(STEP_ITEMS),
            chips: blank(CHIP_ITEMS),
        };
        let say = app.global::<Say>();
        say.set_ingredients(page.ingredients.clone().into());
        say.set_steps(page.steps.clone().into());
        say.set_chips(page.chips.clone().into());
        page
    }

    /// Measures `recipe` through the app's probes and breaks it into pages. The ticks and the
    /// columns' pages stay for the copy that was open last; another starts with none, from
    /// its first pages.
    pub fn open(&mut self, app: &App, recipe: &Recipe<'_>, pack: Option<Strings<'_>>) {
        self.pages.open(
            recipe,
            |i| ingredient_height(app, i),
            |s| step_height(app, s, pack),
        );
        let held = Some((recipe.id, recipe.etag));
        if self.held != held {
            (self.held, self.ticks, self.on) = (held, Ticks::NONE, [0; 2]);
        }
    }

    /// The ticks and the page each column is on: what a draw depends on.
    pub fn place(&self) -> (Ticks, [usize; 2]) {
        (self.ticks, self.on)
    }

    /// A tap on the ingredient at `index` of the recipe: flips its tick.
    pub fn tick(&mut self, index: usize) {
        self.ticks = self.ticks.toggled(index);
    }

    /// A column's pager: a page on, or back.
    pub fn turn(&mut self, column: Column, forward: bool) {
        let (on, pages) = match column {
            Column::Ingredients => (&mut self.on[0], self.pages.ingredients.pages()),
            Column::Steps => (&mut self.on[1], self.pages.steps.pages()),
        };
        *on = if forward {
            (*on + 1).min(pages - 1)
        } else {
            on.saturating_sub(1)
        };
    }

    /// Gives `app` the pages the columns are on, of the `recipe` that was opened. An item is
    /// set only where it differs, so a tick redraws one box and a turn one column.
    pub fn show(&self, app: &App, recipe: &Recipe<'_>, pack: Option<Strings<'_>>) {
        let say = app.global::<Say>();
        say.set_title(recipe.name.into());
        say.set_meta(recipe.meta.into());
        say.set_ingredients_label(text(pack, Key::PackCookIngredients).into());
        say.set_method_label(text(pack, Key::PackCookMethod).into());
        let kind = |heading| {
            if heading {
                ItemKind::Heading
            } else {
                ItemKind::Item
            }
        };
        let ingredients = self.pages.ingredients_on(recipe, self.on[0], self.ticks);
        fill(
            &self.ingredients,
            ingredients.map(|row| IngredientItem {
                kind: kind(row.heading),
                row: row.index as i32,
                y: row.y as f32,
                height: row.height as f32,
                ticked: row.ticked,
                quantity: row.quantity.into(),
                text: row.text.into(),
            }),
        );
        let steps = || self.pages.steps_on(recipe, self.on[1]);
        fill(
            &self.steps,
            steps().map(|row| StepItem {
                kind: kind(row.heading),
                y: row.y as f32,
                height: row.height as f32,
                number: row.number.map(|n| n.to_string()).unwrap_or_default().into(),
                text: row.text.into(),
            }),
        );
        fill(&self.chips, steps().flat_map(|row| chips(app, &row, pack)));
        say.set_ingredients_page(self.on[0] as i32 + 1);
        say.set_ingredients_pages(self.pages.ingredients.pages() as i32);
        say.set_steps_page(self.on[1] as i32 + 1);
        say.set_steps_pages(self.pages.steps.pages() as i32);
    }
}

/// Gives `model` the `items`, and blanks after them to its end.
fn fill<T: Clone + Default + PartialEq + 'static>(
    model: &VecModel<T>,
    items: impl Iterator<Item = T>,
) {
    let mut items = items.fuse();
    for at in 0..model.row_count() {
        let item = items.next().unwrap_or_default();
        if model.row_data(at).as_ref() != Some(&item) {
            model.set_row_data(at, item);
        }
    }
}

fn ingredient_height(app: &App, i: &Ingredient<'_>) -> u32 {
    let lines = if i.heading {
        app.ingredient_heading_lines(i.text)
    } else {
        app.ingredient_lines(i.text)
            .max(app.quantity_lines(i.quantity))
    };
    recipe::ingredient_height(i.heading, lines)
}

fn step_height(app: &App, s: &Step<'_>, pack: Option<Strings<'_>>) -> u32 {
    if s.heading {
        return recipe::step_height(true, app.step_heading_lines(s.text), 0);
    }
    let mut widths = [0; DURATIONS_MAX];
    let mut chips = 0;
    for (width, seconds) in widths.iter_mut().zip(s.durations.iter()) {
        *width = chip(app, seconds, pack).1;
        chips += 1;
    }
    recipe::step_height(false, app.step_lines(s.text), chip_rows(&widths[..chips]))
}

/// A chip's words, a countdown of its time, and its width: the words' and the padding at both
/// ends, to a whole 4 px, and no wider than the room chips wrap in (the page elides it).
fn chip(app: &App, seconds: u32, pack: Option<Strings<'_>>) -> (String, u32) {
    let words = countdown(seconds.div_ceil(60), pack).to_string();
    let width = (app.chip_text_width(&words).ceil() as u32 + 2 * CHIP_PAD)
        .next_multiple_of(4)
        .min(CHIP_ROOM);
    (words, width)
}

/// The chips of a step, which end it.
fn chips(
    app: &App,
    row: &StepRow<'_>,
    pack: Option<Strings<'_>>,
) -> impl Iterator<Item = ChipItem> + use<> {
    let mut items: [ChipItem; DURATIONS_MAX] = Default::default();
    let mut widths = [0; DURATIONS_MAX];
    let mut shown = 0;
    for (item, seconds) in items.iter_mut().zip(row.durations.iter()) {
        let (words, width) = chip(app, seconds, pack);
        (item.text, item.width, item.shown) = (words.into(), width as f32, true);
        widths[shown] = width;
        shown += 1;
    }
    let widths = &widths[..shown];
    let top = row.y + row.height + CHIP_GAP - chip_rows(widths) * (CHIP + CHIP_GAP);
    for (item, (x, line)) in items.iter_mut().zip(chip_places(widths)) {
        item.x = x as f32;
        item.y = (top + line * (CHIP + CHIP_GAP)) as f32;
    }
    items.into_iter().take(shown)
}
