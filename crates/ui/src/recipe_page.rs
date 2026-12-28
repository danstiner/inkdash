//! The recipe page's items: what `screens/recipe.slint` shows of the open recipe, as
//! [`recipe::Pages`](crate::recipe::Pages) breaks its two columns, with its ticks, the page
//! each column is on, and the chip whose timer is requested.

use std::rc::Rc;

use localepack::Strings;
use protocol::RequestKind;
use protocol::cooking::{DURATIONS_MAX, Ingredient, Recipe, RecipeId, Step};
use slint::{ComponentHandle, Model, VecModel};

use crate::recipe::{
    self, CHIP, CHIP_GAP, CHIP_PAD, CHIP_ROOM, INGREDIENT_ITEMS, Pages, STEP_ITEMS, StepRow, Ticks,
    chip_places, chip_rows,
};
use crate::strings::{Key, text};
use crate::timers::length;
use crate::{App, ChipItem, IngredientItem, ItemKind, Recipe as Say, StepItem};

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
    /// The key of the chip whose timer request has yet to end. The chip shows pressed.
    starting: Option<u32>,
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
            starting: None,
            held: None,
            ingredients: blank(INGREDIENT_ITEMS),
            steps: blank(STEP_ITEMS),
            chips: Rc::new(VecModel::from(Vec::with_capacity(CHIP_ITEMS))),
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

    /// The ticks, the page each column is on and the chip that waits: what a draw depends on.
    pub fn place(&self) -> (Ticks, [usize; 2], Option<u32>) {
        (self.ticks, self.on, self.starting)
    }

    /// A tap on the chip at `index` of the method page's chips: requests its timer, and the
    /// chip waits if `request` could make the request.
    pub fn start(
        &mut self,
        recipe: &Recipe<'_>,
        index: usize,
        request: impl FnOnce(RequestKind) -> bool,
    ) {
        let rows = self.pages.steps_on(recipe, self.on[1]);
        let mut chips = rows.flat_map(|row| {
            let seconds = row.durations.iter().enumerate();
            seconds.map(move |(nth, seconds)| (row.index, nth, seconds))
        });
        let Some((step, nth, seconds)) = chips.nth(index) else {
            return;
        };
        let key = chip_key(recipe.id, step, nth);
        // The step's number as the page shows it: a part that continues has its step's.
        let numbered = recipe.steps.iter().take(step + 1);
        let number = numbered.filter(|s| !s.heading && !s.continues).count() as u8;
        let kind = RequestKind::StartTimer {
            key,
            step: number,
            seconds,
        };
        if request(kind) {
            self.starting = Some(key);
        }
    }

    /// The request of `kind` ended: its chip no longer waits.
    pub fn ended(&mut self, kind: RequestKind) {
        if let RequestKind::StartTimer { key, .. } = kind
            && self.starting == Some(key)
        {
            self.starting = None;
        }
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
    /// set only where it differs, so a tick redraws one row and a turn one column.
    pub fn show(&self, app: &App, recipe: &Recipe<'_>, pack: Option<Strings<'_>>) {
        let say = app.global::<Say>();
        say.set_title(recipe.name.into());
        let mut written = String::new();
        write_meta(recipe, pack, &mut written);
        say.set_meta(written.as_str().into());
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
            ingredients.map(|row| {
                written.clear();
                recipe::write_quantity(&row.ingredient, &mut written);
                IngredientItem {
                    kind: kind(row.heading),
                    row: row.index as i32,
                    y: row.y as f32,
                    height: row.height as f32,
                    ticked: row.ticked,
                    quantity: written.as_str().into(),
                    text: row.text.into(),
                }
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
        let starting = |row: &StepRow<'_>| {
            let key = self.starting?;
            (0..DURATIONS_MAX).find(|&nth| chip_key(recipe.id, row.index, nth) == key)
        };
        fit(
            &self.chips,
            steps().flat_map(|row| chips(app, &row, pack, starting(&row))),
        );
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

/// Gives `model` the `items` and no rows after them, in the room it has.
fn fit<T: Clone + PartialEq + 'static>(model: &VecModel<T>, items: impl Iterator<Item = T>) {
    let mut rows = 0;
    for item in items {
        if rows == model.row_count() {
            model.push(item);
        } else if model.row_data(rows).as_ref() != Some(&item) {
            model.set_row_data(rows, item);
        }
        rows += 1;
    }
    while model.row_count() > rows {
        model.remove(rows);
    }
}

/// Writes the line under the title: what the recipe makes, then its times.
fn write_meta(recipe: &Recipe<'_>, pack: Option<Strings<'_>>, out: &mut String) {
    if recipe.yields > 0.0 {
        let one = (recipe.yields - 1.0).abs() < 1e-3;
        let (before, after) = match (recipe.yield_text, one) {
            ("", true) => text(pack, Key::PackCookServing).split_once("{}"),
            ("", false) => text(pack, Key::PackCookServings).split_once("{}"),
            (made, _) => Some(("", made)),
        }
        .unwrap_or_default();
        out.push_str(before);
        recipe::write_count(recipe.yields, out);
        if !recipe.yield_text.is_empty() {
            out.push(' ');
        }
        out.push_str(after);
    } else {
        out.push_str(recipe.yield_text);
    }
    if !(out.is_empty() || recipe.times.is_empty()) {
        out.push_str(" \u{b7} ");
    }
    out.push_str(recipe.times);
}

fn ingredient_height(app: &App, i: &Ingredient<'_>) -> u32 {
    let lines = if i.heading {
        app.ingredient_heading_lines(i.text)
    } else {
        let mut quantity = String::new();
        recipe::write_quantity(i, &mut quantity);
        app.ingredient_lines(&quantity, i.text)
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

/// A chip's words, its time, and its width: the words' and the padding at both
/// ends, to a whole 4 px, and no wider than the room chips wrap in (the page elides it).
fn chip(app: &App, seconds: u32, pack: Option<Strings<'_>>) -> (String, u32) {
    let words = length(seconds, pack).to_string();
    let width = (app.chip_text_width(&words).ceil() as u32 + 2 * CHIP_PAD)
        .next_multiple_of(4)
        .min(CHIP_ROOM);
    (words, width)
}

/// Names a chip to the add-on, the same at every tap, so a chip whose timer counts starts no
/// second one.
fn chip_key(id: RecipeId, step: usize, nth: usize) -> u32 {
    let mut hash = crc32fast::Hasher::new();
    hash.update(&id.0);
    hash.update(&[step as u8, nth as u8]);
    hash.finalize()
}

/// The chips of a step, which end it. The one at `starting` shows pressed.
fn chips(
    app: &App,
    row: &StepRow<'_>,
    pack: Option<Strings<'_>>,
    starting: Option<usize>,
) -> impl Iterator<Item = ChipItem> + use<> {
    let mut items: [ChipItem; DURATIONS_MAX] = Default::default();
    let mut widths = [0; DURATIONS_MAX];
    let mut shown = 0;
    for (item, seconds) in items.iter_mut().zip(row.durations.iter()) {
        let (words, width) = chip(app, seconds, pack);
        (item.text, item.width) = (words.into(), width as f32);
        widths[shown] = width;
        shown += 1;
    }
    let widths = &widths[..shown];
    let top = row.y + row.height + CHIP_GAP - chip_rows(widths) * (CHIP + CHIP_GAP);
    for (nth, (item, (x, line))) in items.iter_mut().zip(chip_places(widths)).enumerate() {
        item.on = starting == Some(nth);
        item.x = x as f32;
        item.y = (top + line * (CHIP + CHIP_GAP)) as f32;
    }
    items.into_iter().take(shown)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_under_the_title_is_what_the_recipe_makes_then_its_times() {
        let line = |yields, yield_text, times| {
            let recipe = Recipe {
                id: RecipeId([1; 16]),
                etag: 1,
                name: "",
                yields,
                yield_text,
                times,
                ingredients: [].as_slice().into(),
                steps: [].as_slice().into(),
                more: 0,
            };
            let mut out = String::new();
            write_meta(&recipe, None, &mut out);
            out
        };
        assert_eq!(line(4.0, "", "1 h"), "4 servings \u{b7} 1 h");
        assert_eq!(line(1.0, "", ""), "1 serving");
        assert_eq!(line(1.5, "loaves", ""), "1\u{202f}\u{bd} loaves");
        // A yield with no count is shown as it came.
        assert_eq!(line(0.0, "a big pot", "1 h"), "a big pot \u{b7} 1 h");
        assert_eq!(line(0.0, "", "1 h"), "1 h");
    }
}
