//! The recipe page's items: what `screens/recipe.slint` shows of the open recipe, as
//! [`recipe::Pages`](crate::recipe::Pages) breaks its two columns, with its ticks, the page
//! each column is on, and the chip whose timer is requested.

use std::rc::Rc;

use localepack::Strings;
use protocol::cooking::{DURATIONS_MAX, Ingredient, Recipe, RecipeId, Step};
use protocol::{RequestKind, ShortName};
use slint::{ComponentHandle, Model, VecModel};

use crate::recipe::{
    self, CHIP, CHIP_GAP, CHIP_PAD, CHIP_ROOM, INGREDIENT_ITEMS, Pages, STEP_ITEMS, StepRow, Ticks,
    chip_places, chip_rows,
};
use crate::strings::{Key, text};
use crate::timers::length;
use crate::{App, ChipItem, IngredientItem, ItemKind, Recipe as Say, StepItem};

const CHIP_ITEMS: usize = STEP_ITEMS * DURATIONS_MAX;

/// See [`Page::place`].
pub type Place = (Ticks, [usize; 2], Option<u32>, i16);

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
    /// How many more than the recipe makes the marks ask for, or fewer, and what the
    /// ingredients were measured at.
    more: i16,
    measured: i16,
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
            more: 0,
            measured: 0,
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

    /// Measures `recipe` through the app's probes and breaks it into pages. The ticks, the
    /// columns' pages and the servings stay for the copy that was open last; another starts
    /// with none, from its first pages, as the recipe makes it.
    pub fn open(&mut self, app: &App, recipe: &Recipe<'_>, pack: Option<Strings<'_>>) {
        let held = Some((recipe.id, recipe.etag));
        if self.held != held {
            (self.held, self.ticks, self.on, self.more) = (held, Ticks::NONE, [0; 2], 0);
        }
        let scale = self.scale(recipe);
        self.pages.open(
            recipe,
            |i| ingredient_height(app, i, scale),
            |s| step_height(app, s, pack),
        );
        self.measured = self.more;
    }

    /// The ticks, the page each column is on, the chip that waits and the servings: what a
    /// draw depends on.
    pub fn place(&self) -> Place {
        (self.ticks, self.on, self.starting, self.more)
    }

    /// A tap on a servings mark: one more, or one fewer while that leaves one, or what the
    /// recipe makes when that is less.
    pub fn serve(&mut self, recipe: &Recipe<'_>, more: bool) {
        let asked = self.more.saturating_add(if more { 1 } else { -1 });
        if scales(recipe) && self.may_make(recipe, asked) {
            self.more = asked;
        }
    }

    fn may_make(&self, recipe: &Recipe<'_>, more: i16) -> bool {
        more >= 0 || recipe.yields + f32::from(more) >= 1.0
    }

    /// What the amounts are multiplied by.
    fn scale(&self, recipe: &Recipe<'_>) -> f32 {
        if recipe.yields > 0.0 {
            (recipe.yields + f32::from(self.more)) / recipe.yields
        } else {
            1.0
        }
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
            recipe: ShortName::cut(recipe.name),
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
    /// set only where it differs, so a tick redraws one row and a turn one column. Servings
    /// the marks changed since the ingredients were measured have them measured again, alone.
    pub fn show(&mut self, app: &App, recipe: &Recipe<'_>, pack: Option<Strings<'_>>) {
        let scale = self.scale(recipe);
        if self.measured != self.more {
            self.measured = self.more;
            let height = |i: &Ingredient<'_>| ingredient_height(app, i, scale);
            self.pages.fit_ingredients(recipe, height);
            self.on[0] = self.on[0].min(self.pages.ingredients.pages() - 1);
        }
        let say = app.global::<Say>();
        say.set_title(recipe.name.into());
        let (mut servings, mut written) = (String::new(), String::new());
        let (made, marks) = (recipe.yields + f32::from(self.more), scales(recipe));
        write_line(recipe, made, marks, pack, &mut servings, &mut written);
        say.set_servings(servings.as_str().into());
        say.set_can_fewer(marks && self.may_make(recipe, self.more - 1));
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
                recipe::write_quantity(&row.ingredient, scale, &mut written);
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

/// Whether the marks can scale `recipe`: it says how many it makes, and an ingredient has an
/// amount. Mealie's unparsed lines have none: their amounts are in their text.
fn scales(recipe: &Recipe<'_>) -> bool {
    recipe.yields > 0.0 && recipe.ingredients.iter().any(|i| i.amount > 0.0)
}

/// Writes the line under the title for `made` of what the recipe makes: `4 servings`, or the
/// count before the recipe's own text, or that text alone when it does not say how many; then
/// the times. With `marks` what it makes is `servings`, apart from the `rest`.
fn write_line(
    recipe: &Recipe<'_>,
    made: f32,
    marks: bool,
    pack: Option<Strings<'_>>,
    servings: &mut String,
    rest: &mut String,
) {
    let of = recipe.yield_text;
    let servings = if marks { servings } else { &mut *rest };
    if made > 0.0 {
        let one = (made - 1.0).abs() < 1e-3;
        let key = if one {
            Key::PackCookServing
        } else {
            Key::PackCookServings
        };
        let (before, after) = match of {
            "" => text(pack, key).split_once("{}").unwrap_or_default(),
            of => ("", of),
        };
        servings.push_str(before);
        recipe::write_count(made, servings);
        if !of.is_empty() {
            servings.push(' ');
        }
        servings.push_str(after);
    } else {
        rest.push_str(of);
    }
    if !(rest.is_empty() || recipe.times.is_empty()) {
        rest.push_str(" \u{b7} ");
    }
    rest.push_str(recipe.times);
}

fn ingredient_height(app: &App, i: &Ingredient<'_>, scale: f32) -> u32 {
    let lines = if i.heading {
        app.ingredient_heading_lines(i.text)
    } else {
        let mut quantity = String::new();
        recipe::write_quantity(i, scale, &mut quantity);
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
        let line = |yields, yield_text, times, made, marks| {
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
                photo: None,
            };
            let (mut servings, mut rest) = (String::new(), String::new());
            write_line(&recipe, made, marks, None, &mut servings, &mut rest);
            (servings, rest)
        };
        let is = |servings: &str, rest: &str| (servings.to_string(), rest.to_string());
        assert_eq!(line(4.0, "", "1 h", 4.0, true), is("4 servings", "1 h"));
        assert_eq!(line(4.0, "", "", 1.0, true), is("1 serving", ""));
        let loaves = is("1\u{202f}\u{bd} loaves", "");
        assert_eq!(line(1.0, "loaves", "", 1.5, true), loaves);
        // With no marks the line is one text: a recipe with no amounts, or no count.
        let whole = is("", "4 servings \u{b7} 1 h");
        assert_eq!(line(4.0, "", "1 h", 4.0, false), whole);
        let pot = is("", "a big pot \u{b7} 1 h");
        assert_eq!(line(0.0, "a big pot", "1 h", 0.0, false), pot);
    }
}
