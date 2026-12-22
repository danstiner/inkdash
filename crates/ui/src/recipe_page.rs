//! The recipe page: what `screens/recipe.slint` shows of a recipe, and what a tap or a turn does
//! to it. It holds the open recipe's breaks, ticks and column pages, and keeps the page's items
//! in models made at start, so a second look sets nothing and a turn or a tick sets only the
//! items that differ.
//!
//! The recipe's text is measured once, by [`Page::open`], through the probes of the app.

use std::cell::RefCell;
use std::fmt::Write as _;
use std::rc::Rc;

use localepack::Strings;
use protocol::cooking::{
    DURATIONS_MAX, Durations, Ingredient, List, Recipe, RecipeId, STEPS_MAX, Step,
};
use slint::{ComponentHandle, Model, ModelRc, VecModel};

use crate::recipe::{
    CHIP, CHIP_GAP, CHIP_PAD, CHIP_ROOM, Layout, STEP_GAP, Ticks, chip_places, chip_rows,
};
use crate::strings::{Key, text};
use crate::timers::countdown;
use crate::{App, ChipItem, IngredientItem, ItemKind, Recipe as Say, StepItem};

/// The items a page holds at most: a column holds 1132 px, and the least an item takes is a
/// heading's 56 (an ingredient heading), or a heading and the gap to the next (a step's).
pub const INGREDIENT_ITEMS: usize = 20;
pub const STEP_ITEMS: usize = 14;
const CHIP_ITEMS: usize = 21;

/// A column of the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
    Ingredients,
    Steps,
}

/// The open recipe's page.
pub struct Page {
    layout: Layout,
    /// The width of each chip, in the order of the recipe's steps and their durations.
    widths: [u32; STEPS_MAX * DURATIONS_MAX],
    ticks: Ticks,
    /// The page each column shows, from 0.
    pages: [usize; 2],
    id: Option<RecipeId>,
    /// The `rev` of the copy open: a new one clears the ticks.
    rev: Option<u32>,
    /// Which words the chips were measured in (see [`patterns`]).
    patterns: u64,
    ingredients: Rc<VecModel<IngredientItem>>,
    steps: Rc<VecModel<StepItem>>,
    chips: Rc<VecModel<ChipItem>>,
    /// Where a number or a chip's words are written before they are compared with the item's.
    words: String,
}

impl Default for Page {
    fn default() -> Self {
        Self::new()
    }
}

impl Page {
    /// The page's models, made at their cap.
    pub fn new() -> Self {
        fn blank<T: Clone + Default + 'static>(n: usize) -> Rc<VecModel<T>> {
            Rc::new(VecModel::from(vec![T::default(); n]))
        }
        Page {
            layout: Layout::new(),
            widths: [0; STEPS_MAX * DURATIONS_MAX],
            ticks: Ticks::NONE,
            pages: [0; 2],
            id: None,
            rev: None,
            patterns: 0,
            ingredients: blank(INGREDIENT_ITEMS),
            steps: blank(STEP_ITEMS),
            chips: blank(CHIP_ITEMS),
            words: String::with_capacity(128),
        }
    }

    /// Lays out `recipe`: measures each item once through the app's probes. The ticks and the
    /// column pages stay when it is the same copy of the recipe that was open, so a page that
    /// closed by itself comes back as it was; a new `rev` clears the ticks, another recipe also
    /// starts from its first pages.
    pub fn open(&mut self, app: &App, recipe: &Recipe<'_>, pack: Option<Strings<'_>>) {
        let Page {
            layout,
            widths,
            words,
            ..
        } = self;
        let mut chip = 0;
        layout.open(
            recipe,
            |i| ingredient_lines(app, i),
            |s| {
                if s.heading {
                    app.step_heading_lines(s.text)
                } else {
                    app.step_lines(s.text)
                }
            },
            |seconds| {
                words.clear();
                let _ = write!(
                    words,
                    "{}",
                    countdown(i64::from(seconds.div_ceil(60)), pack)
                );
                let width = chip_width(app.chip_text_width(words));
                widths[chip] = width;
                chip += 1;
                width
            },
        );
        if layout.ingredients.too_tall + layout.steps.too_tall > 0 {
            log::warn!("a recipe has an item taller than its page: it is cut");
        }
        if self.id != Some(recipe.id) {
            self.pages = [0; 2];
        }
        if self.id != Some(recipe.id) || self.rev != Some(recipe.rev) {
            self.ticks = Ticks::NONE;
        }
        self.id = Some(recipe.id);
        self.rev = Some(recipe.rev);
        self.patterns = patterns(pack);
        for (page, column) in self
            .pages
            .iter_mut()
            .zip([self.layout.ingredients.pages(), self.layout.steps.pages()])
        {
            *page = (*page).min(column - 1);
        }
    }

    /// Close: the next recipe to open starts with no ticks and from its first pages.
    pub fn forget(&mut self) {
        self.id = None;
        self.rev = None;
    }

    /// A tap on ingredient row `row`: flips its tick; says whether the page changes.
    pub fn tick(&mut self, recipe: &Recipe<'_>, row: usize) -> bool {
        let ticks = self.layout.toggle_tick(recipe, self.ticks, row);
        std::mem::replace(&mut self.ticks, ticks) != ticks
    }

    /// A tap on a pager: a page on or back in one column, the other left as it is; says whether
    /// the page changed.
    pub fn turn(&mut self, column: Column, forward: bool) -> bool {
        let (page, pages) = match column {
            Column::Ingredients => (&mut self.pages[0], self.layout.ingredients.pages()),
            Column::Steps => (&mut self.pages[1], self.layout.steps.pages()),
        };
        let to = if forward {
            (*page + 1).min(pages - 1)
        } else {
            page.saturating_sub(1)
        };
        std::mem::replace(page, to) != to
    }

    /// The ticked rows.
    pub fn ticks(&self) -> Ticks {
        self.ticks
    }

    /// The page each column shows, from 0.
    pub fn pages(&self) -> (usize, usize) {
        (self.pages[0], self.pages[1])
    }

    /// Gives the app `recipe`, or an empty page for none; Slint redraws only what differs.
    pub fn apply(&mut self, app: &App, recipe: Option<&Recipe<'_>>, pack: Option<Strings<'_>>) {
        let say = app.global::<Say>();
        if let Some(recipe) = recipe
            && self.patterns != patterns(pack)
        {
            // The chips were measured in other words: measure them again.
            self.open(app, recipe, pack);
        }
        if !is_model(&say.get_ingredients(), &self.ingredients) {
            say.set_ingredients(ModelRc::from(self.ingredients.clone()));
            say.set_steps(ModelRc::from(self.steps.clone()));
            say.set_chips(ModelRc::from(self.chips.clone()));
        }
        let (title, meta) = recipe.map_or(("", ""), |r| (r.name, r.meta));
        set_text(&say.get_title(), title, |t| say.set_title(t.into()));
        set_text(&say.get_meta(), meta, |t| say.set_meta(t.into()));
        let labels = recipe.map(|_| {
            (
                text(pack, Key::PackCookIngredients),
                text(pack, Key::PackCookMethod),
            )
        });
        let (ingredients, method) = labels.unwrap_or_default();
        set_text(&say.get_ingredients_label(), ingredients, |t| {
            say.set_ingredients_label(t.into())
        });
        set_text(&say.get_method_label(), method, |t| {
            say.set_method_label(t.into())
        });
        let (on, (steps_on, chips_on)) = recipe.map_or((0, (0, 0)), |r| {
            (self.show_ingredients(r), self.show_steps(r, pack))
        });
        clear_from(&self.ingredients, on, |i| i.kind == ItemKind::None);
        clear_from(&self.steps, steps_on, |s| s.kind == ItemKind::None);
        clear_from(&self.chips, chips_on, |c| !c.shown);
        let paging = |pages: usize, page: usize| {
            if recipe.is_some() {
                (page as i32 + 1, pages as i32)
            } else {
                (1, 1)
            }
        };
        let (a, b) = (
            paging(self.layout.ingredients.pages(), self.pages[0]),
            paging(self.layout.steps.pages(), self.pages[1]),
        );
        set_if(say.get_ingredients_page(), a.0, |n| {
            say.set_ingredients_page(n)
        });
        set_if(say.get_ingredients_pages(), a.1, |n| {
            say.set_ingredients_pages(n)
        });
        set_if(say.get_steps_page(), b.0, |n| say.set_steps_page(n));
        set_if(say.get_steps_pages(), b.1, |n| say.set_steps_pages(n));
    }

    /// Writes the ingredients page into its model; how many items it has.
    fn show_ingredients(&self, recipe: &Recipe<'_>) -> usize {
        let page = self.pages[0];
        let rows = self.layout.ingredients_on(recipe, page, self.ticks);
        let mut y = 0;
        let mut count = 0;
        for (at, row) in rows.take(INGREDIENT_ITEMS).enumerate() {
            let height = self.layout.ingredients.height(row.row);
            let kind = if row.heading {
                ItemKind::Heading
            } else {
                ItemKind::Item
            };
            edit(&self.ingredients, at, |now| {
                put(&mut now.kind, kind)
                    | put(&mut now.row, row.row as i32)
                    | put(&mut now.y, y as f32)
                    | put(&mut now.height, height as f32)
                    | put(&mut now.ticked, row.ticked)
                    | put_text(&mut now.quantity, row.quantity)
                    | put_text(&mut now.text, row.text)
            });
            y += height;
            count = at + 1;
        }
        count
    }

    /// Writes the method page into its model and its chips into theirs; how many of each.
    fn show_steps(&mut self, recipe: &Recipe<'_>, pack: Option<Strings<'_>>) -> (usize, usize) {
        let page = self.pages[1];
        let mut chip = recipe
            .steps
            .iter()
            .take(self.layout.steps.page(page).start)
            .map(|s| s.durations.as_slice().len())
            .sum::<usize>();
        let (mut y, mut count, mut chips) = (0, 0, 0);
        for (at, step) in self
            .layout
            .steps_on(recipe, page)
            .take(STEP_ITEMS)
            .enumerate()
        {
            let height = self.layout.steps.height(step.index);
            self.words.clear();
            if let Some(n) = step.number {
                let _ = write!(self.words, "{n}");
            }
            let kind = if step.heading {
                ItemKind::Heading
            } else {
                ItemKind::Item
            };
            let number = self.words.as_str();
            edit(&self.steps, at, |now| {
                put(&mut now.kind, kind)
                    | put(&mut now.y, y as f32)
                    | put(&mut now.height, height as f32)
                    | put_text(&mut now.number, number)
                    | put_text(&mut now.text, step.text)
            });
            let secs = step.chips.as_slice();
            let widths = &self.widths[chip..chip + secs.len()];
            let top = y + height - chip_block(chip_rows(widths));
            for (k, (c, (x, row))) in secs.iter().zip(chip_places(widths)).enumerate() {
                let slot = chips + k;
                if slot >= CHIP_ITEMS {
                    break;
                }
                self.words.clear();
                let _ = write!(self.words, "{}", countdown(i64::from(c.minutes), pack));
                let words = self.words.as_str();
                let (cx, cy) = (x as f32, (top + row * (CHIP + CHIP_GAP)) as f32);
                let width = widths[k] as f32;
                edit(&self.chips, slot, |now| {
                    put(&mut now.shown, true)
                        | put(&mut now.x, cx)
                        | put(&mut now.y, cy)
                        | put(&mut now.width, width)
                        | put_text(&mut now.text, words)
                });
            }
            chips = (chips + secs.len()).min(CHIP_ITEMS);
            chip += secs.len();
            y += height + STEP_GAP;
            count = at + 1;
        }
        (count, chips)
    }
}

/// A chip's width: its text's, and the padding at both ends, to a whole 4 px, and no wider than
/// the room chips wrap in: the page elides the text of one that is.
fn chip_width(text: f32) -> u32 {
    (text.ceil() as u32 + 2 * CHIP_PAD)
        .next_multiple_of(4)
        .min(CHIP_ROOM)
}

/// The words a chip says its time in, as a number that differs when they do.
fn patterns(pack: Option<Strings<'_>>) -> u64 {
    let keys = [Key::PackTimerMin, Key::PackTimerHrMin, Key::PackTimerHr];
    keys.iter()
        .flat_map(|&k| text(pack, k).bytes().chain([0]))
        .fold(0xcbf2_9ce4_8422_2325, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
        })
}

/// Whether `shown` is `ours`: the very model, not one that looks like it.
fn is_model<T: 'static>(shown: &ModelRc<T>, ours: &Rc<VecModel<T>>) -> bool {
    shown
        .as_any()
        .downcast_ref::<VecModel<T>>()
        .is_some_and(|m| std::ptr::eq(m, Rc::as_ptr(ours)))
}

/// The height of `rows` rows of chips.
fn chip_block(rows: u32) -> u32 {
    match rows {
        0 => 0,
        n => n * CHIP + (n - 1) * CHIP_GAP,
    }
}

/// The lines an ingredient's two texts wrap to: the more of the two, and at least one.
fn ingredient_lines(app: &App, i: &Ingredient<'_>) -> u32 {
    if i.heading {
        app.ingredient_heading_lines(i.text)
    } else if i.quantity.is_empty() {
        app.ingredient_lines(i.text)
    } else {
        app.ingredient_lines(i.text)
            .max(app.quantity_lines(i.quantity))
    }
}

/// Lets `change` edit a copy of `model`'s row `at`, and sets the row when it did. A copy shares
/// the row's texts, so a row that changes only in its tick makes no text.
fn edit<T: Clone + 'static>(model: &VecModel<T>, at: usize, change: impl FnOnce(&mut T) -> bool) {
    if let Some(mut item) = model.row_data(at)
        && change(&mut item)
    {
        model.set_row_data(at, item);
    }
}

/// Sets `field` to `new` unless it is; says whether it changed.
fn put<T: PartialEq>(field: &mut T, new: T) -> bool {
    let changed = *field != new;
    if changed {
        *field = new;
    }
    changed
}

/// Sets `field` to `new` unless it says so already; says whether it changed. Makes a text only
/// when it does.
fn put_text(field: &mut slint::SharedString, new: &str) -> bool {
    let changed = *field != new;
    if changed {
        *field = new.into();
    }
    changed
}

/// Empties the items of `model` from `from` on.
fn clear_from<T: Clone + Default + 'static>(
    model: &VecModel<T>,
    from: usize,
    empty: impl Fn(&T) -> bool,
) {
    for at in from..model.row_count() {
        if model.row_data(at).is_some_and(|item| !empty(&item)) {
            model.set_row_data(at, T::default());
        }
    }
}

/// Calls `set` with `new` when it is not `now`.
fn set_if<T: PartialEq>(now: T, new: T, set: impl FnOnce(T)) {
    if now != new {
        set(new);
    }
}

/// Calls `set` with `new` when it is not the text `now`.
fn set_text(now: &slint::SharedString, new: &str, set: impl FnOnce(&str)) {
    if now != new {
        set(new);
    }
}

/// The page as the gallery shows it: a recipe of 48 steps, both columns paged, with headings
/// and chips. The page is kept for the thread, made on the first look, so a later turn onto the
/// page allocates nothing.
pub fn show_sample(app: &App) {
    thread_local! {
        static KEPT: RefCell<Option<Page>> = const { RefCell::new(None) };
    }
    const FOODS: [&str; 6] = [
        "plain flour, sifted",
        "unsalted butter, cold and cubed",
        "olive oil",
        "red wine, a full-bodied one such as a Rioja, and a little more for the cook",
        "short ribs, trimmed",
        "carrots, peeled and cut in thick rounds",
    ];
    const QUANTITIES: [&str; 6] = ["2½ cups", "250 g", "1 tbsp", "750 ml", "1.5 kg", "3"];
    const METHOD: [&str; 5] = [
        "Heat the oven to 160 degrees and season the short ribs well on all sides.",
        "Bring a large pot of salted water to the boil and cook the pasta until just tender, then drain it and keep a cup of the water.",
        "Meanwhile, soften the onion in the butter over a low heat, stirring now and then, until sweet and golden.",
        "Pour in the wine and let it bubble until it has reduced by half, scraping up everything stuck to the pan.",
        "Cover tightly and cook until the meat falls from the bone. Rest it before serving.",
    ];
    let ingredients: [Ingredient<'_>; 40] = std::array::from_fn(|i| {
        let heading = i % 14 == 0;
        Ingredient {
            heading,
            quantity: if heading { "" } else { QUANTITIES[i % 6] },
            text: if heading {
                "For the sauce"
            } else {
                FOODS[i % 6]
            },
        }
    });
    let steps: [Step<'_>; 48] = std::array::from_fn(|i| {
        let heading = i % 16 == 0;
        Step {
            heading,
            continues: false,
            text: if heading { "Braise" } else { METHOD[i % 5] },
            durations: match i % 5 {
                1 => Durations::new(&[480, 900, 5400]),
                3 => Durations::new(&[1500]),
                _ => Durations::new(&[]),
            }
            .expect("sample durations are valid"),
        }
    });
    let recipe = Recipe {
        id: RecipeId([9; 16]),
        rev: 1,
        name: "Slow-braised short ribs with red wine",
        meta: "Serves 4 \u{b7} 3 hr 30 min",
        photo: None,
        ingredients: List::from(&ingredients[..]),
        steps: List::from(&steps[..]),
        more: 0,
    };
    KEPT.with_borrow_mut(|kept| {
        let page = kept.get_or_insert_with(Page::new);
        // The sample is laid out once: a second look finds the same page.
        if page.id != Some(recipe.id) {
            page.open(app, &recipe, None);
        }
        page.apply(app, Some(&recipe), None);
    });
}
