//! What the recipe page says: where each column breaks into pages, the step numbers, the ticks
//! and the duration chips. No drawing.
//!
//! The page measures each item once when the recipe opens (how many lines its text wraps to,
//! how wide each chip is) and hands the measures to [`Layout::open`]. Everything after that is
//! reading the layout back. A [`Layout`] is made once at start, and nothing allocates.

use protocol::cooking::{DURATIONS_MAX, INGREDIENTS_MAX, Ingredient, Recipe, STEPS_MAX, Step};
use protocol::timer_key;

/// Room for a column that does not page: from y 240 to the frame's margin.
pub const ROOM_WHOLE: u32 = 1132;
/// Room for a column that pages: it stops above the pager.
pub const ROOM_PAGED: u32 = 1004;
/// A heading row, in either column.
pub const HEADING: u32 = 56;
/// An ingredient row is this plus [`INGREDIENT_LINE`] a line.
pub const INGREDIENT_PAD: u32 = 24;
pub const INGREDIENT_LINE: u32 = 48;
/// A method line, and the space between two steps.
pub const STEP_LINE: u32 = 64;
pub const STEP_GAP: u32 = 24;
/// A chip's height, the space between chips and between the text and its chips.
pub const CHIP: u32 = 56;
pub const CHIP_GAP: u32 = 16;
/// The width chips wrap in, from x 728 to 1372.
pub const CHIP_ROOM: u32 = 644;

/// The height of an ingredient row whose text wraps to `lines`: a row is never under one line.
pub fn ingredient_height(heading: bool, lines: u32) -> u32 {
    if heading {
        HEADING
    } else {
        INGREDIENT_PAD + INGREDIENT_LINE * lines.max(1)
    }
}

/// How many rows chips of these widths fill when they wrap in [`CHIP_ROOM`]. A chip wider than
/// the room has a row of its own.
pub fn chip_rows(widths: &[u32]) -> u32 {
    let mut rows = 0;
    let mut used = 0;
    for &w in widths {
        if rows == 0 || used + CHIP_GAP + w > CHIP_ROOM {
            rows += 1;
            used = w;
        } else {
            used += CHIP_GAP + w;
        }
    }
    rows
}

/// The height of a step whose text wraps to `lines`, with chips in `chip_rows` rows below it.
pub fn step_height(heading: bool, lines: u32, chip_rows: u32) -> u32 {
    if heading {
        return HEADING;
    }
    let chips = match chip_rows {
        0 => 0,
        n => CHIP_GAP + n * CHIP + (n - 1) * CHIP_GAP,
    };
    STEP_LINE * lines.max(1) + chips
}

/// A column's breaks: which items each page holds. Items never split, and a column that fits
/// whole has one page and no pager.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Column<const N: usize> {
    /// The first item of each page.
    starts: [u8; N],
    pages: u8,
    len: u8,
    /// Items taller than a page by themselves: each sits alone, cut by the page. The caller logs.
    pub too_tall: u8,
}

impl<const N: usize> Column<N> {
    pub const fn new() -> Self {
        Column {
            starts: [0; N],
            pages: 1,
            len: 0,
            too_tall: 0,
        }
    }

    /// Breaks items of these heights, with `gap` between neighbours on a page. Items past `N`
    /// are not paged.
    pub fn fit(&mut self, heights: impl Iterator<Item = u32>, gap: u32) {
        *self = Column::new();
        let mut used = 0;
        let mut total = 0;
        // The first pass assumes the column pages; one that fits whole is reset after.
        for (i, h) in heights.take(N).enumerate() {
            total += h + if i > 0 { gap } else { 0 };
            let needed = used + if used > 0 { gap } else { 0 } + h;
            if used > 0 && needed > ROOM_PAGED {
                self.starts[usize::from(self.pages)] = i as u8;
                self.pages += 1;
                used = h;
            } else {
                used = needed;
            }
            if h > ROOM_PAGED {
                self.too_tall += 1;
            }
            self.len = i as u8 + 1;
        }
        if total <= ROOM_WHOLE {
            self.pages = 1;
            self.too_tall = 0;
        }
    }

    /// How many pages: one for an empty column.
    pub fn pages(&self) -> usize {
        usize::from(self.pages)
    }

    /// The items on `page`, as indexes. A page past the last is empty.
    pub fn page(&self, page: usize) -> core::ops::Range<usize> {
        if page >= self.pages() {
            return 0..0;
        }
        let start = if page == 0 {
            0
        } else {
            usize::from(self.starts[page])
        };
        let end = if page + 1 < self.pages() {
            usize::from(self.starts[page + 1])
        } else {
            usize::from(self.len)
        };
        start..end
    }

    /// The page an item is on.
    pub fn page_of(&self, item: usize) -> usize {
        (0..self.pages())
            .find(|&p| self.page(p).contains(&item))
            .unwrap_or(0)
    }

    pub fn is_paged(&self) -> bool {
        self.pages > 1
    }
}

impl<const N: usize> Default for Column<N> {
    fn default() -> Self {
        Column::new()
    }
}

/// The ingredients that are ticked, one bit a row, kept with the recipe held. The page passes
/// the set in; a tick changes nothing else.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ticks(u64);

impl Ticks {
    pub const NONE: Ticks = Ticks(0);

    pub fn contains(self, row: usize) -> bool {
        row < INGREDIENTS_MAX && self.0 >> row & 1 == 1
    }

    /// The set with `row` flipped, or unchanged for a row that is not one.
    pub fn toggled(self, row: usize) -> Ticks {
        if row < INGREDIENTS_MAX {
            Ticks(self.0 ^ 1 << row)
        } else {
            self
        }
    }
}

/// The breaks of the open recipe, and the numbers of its steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub ingredients: Column<INGREDIENTS_MAX>,
    pub steps: Column<STEPS_MAX>,
    /// A step's number: none for a heading and for a part that continues.
    numbers: [u8; STEPS_MAX],
}

impl Layout {
    pub const fn new() -> Self {
        Layout {
            ingredients: Column::new(),
            steps: Column::new(),
            numbers: [0; STEPS_MAX],
        }
    }

    /// Lays out `recipe` from what the page measured: `ingredient_lines` and `step_lines` the
    /// lines a row's text wraps to, and `chip_width` the width of a chip that counts down
    /// `seconds`.
    pub fn open(
        &mut self,
        recipe: &Recipe<'_>,
        mut ingredient_lines: impl FnMut(&Ingredient<'_>) -> u32,
        mut step_lines: impl FnMut(&Step<'_>) -> u32,
        mut chip_width: impl FnMut(u32) -> u32,
    ) {
        self.ingredients.fit(
            recipe
                .ingredients
                .iter()
                .map(|i| ingredient_height(i.heading, ingredient_lines(&i))),
            0,
        );
        let mut number = 0;
        for (n, step) in self.numbers.iter_mut().zip(recipe.steps.iter()) {
            *n = if step.heading || step.continues {
                0
            } else {
                number += 1;
                number
            };
        }
        self.steps.fit(
            recipe.steps.iter().map(|s| {
                let mut widths = [0; DURATIONS_MAX];
                let secs = s.durations.as_slice();
                for (w, &sec) in widths.iter_mut().zip(secs) {
                    *w = chip_width(sec);
                }
                step_height(s.heading, step_lines(&s), chip_rows(&widths[..secs.len()]))
            }),
            STEP_GAP,
        );
    }

    /// The rows on an ingredients page.
    pub fn ingredients_on<'a>(
        &self,
        recipe: &Recipe<'a>,
        page: usize,
        ticks: Ticks,
    ) -> impl Iterator<Item = IngredientRow<'a>> + use<'a> {
        let range = self.ingredients.page(page);
        recipe
            .ingredients
            .iter()
            .enumerate()
            .skip(range.start)
            .take(range.len())
            .map(move |(row, i)| IngredientRow {
                row,
                heading: i.heading,
                quantity: i.quantity,
                text: i.text,
                ticked: !i.heading && ticks.contains(row),
            })
    }

    /// The steps on a method page.
    pub fn steps_on<'a>(
        &self,
        recipe: &Recipe<'a>,
        page: usize,
    ) -> impl Iterator<Item = StepRow<'a>> + use<'a> {
        let range = self.steps.page(page);
        let id = recipe.id;
        let numbers = self.numbers;
        recipe
            .steps
            .iter()
            .enumerate()
            .skip(range.start)
            .take(range.len())
            .map(move |(index, s)| StepRow {
                index,
                number: Some(numbers[index]).filter(|&n| n > 0),
                heading: s.heading,
                text: s.text,
                chips: Chips::of(&s, id, index),
            })
    }
}

impl Default for Layout {
    fn default() -> Self {
        Layout::new()
    }
}

/// One ingredient row to draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IngredientRow<'a> {
    /// The row in the recipe, which is its tick's bit.
    pub row: usize,
    pub heading: bool,
    /// As the add-on shaped it, fractions included.
    pub quantity: &'a str,
    pub text: &'a str,
    pub ticked: bool,
}

/// One step to draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StepRow<'a> {
    /// The step in the recipe: what a chip's timer names.
    pub index: usize,
    pub number: Option<u8>,
    pub heading: bool,
    pub text: &'a str,
    pub chips: Chips,
}

/// The chips under a step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chips {
    chips: [Chip; DURATIONS_MAX],
    len: u8,
}

impl Chips {
    fn of(step: &Step<'_>, id: protocol::cooking::RecipeId, index: usize) -> Self {
        let mut chips = [Chip::NONE; DURATIONS_MAX];
        let secs = step.durations.as_slice();
        for (chip, &seconds) in chips.iter_mut().zip(secs) {
            *chip = Chip {
                seconds,
                minutes: seconds.div_ceil(60),
                // A step is below `STEPS_MAX`, so the index is a byte.
                key: timer_key(id, index as u8, seconds),
            };
        }
        Chips {
            chips,
            len: secs.len() as u8,
        }
    }

    pub fn as_slice(&self) -> &[Chip] {
        &self.chips[..usize::from(self.len)]
    }
}

/// A duration chip: a timer a tap starts, and the key that finds it among the running ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chip {
    pub seconds: u32,
    /// Whole minutes, rounded up.
    pub minutes: u32,
    /// `timer_key` of the recipe, the step and the seconds.
    pub key: u32,
}

impl Chip {
    const NONE: Chip = Chip {
        seconds: 0,
        minutes: 0,
        key: 0,
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::cooking::{Durations, List, RecipeId};

    fn column(heights: &[u32], gap: u32) -> Column<64> {
        let mut c = Column::new();
        c.fit(heights.iter().copied(), gap);
        c
    }

    #[test]
    fn heights_follow_the_design() {
        // (heading, lines, chip rows) -> ingredient, step
        let table = [
            (false, 0, 0, 72, 64),
            (false, 1, 0, 72, 64),
            (false, 2, 0, 120, 128),
            (false, 15, 1, 744, 64 * 15 + 16 + 56),
            (false, 10, 2, 504, 640 + 16 + 56 + 16 + 56),
            (true, 3, 2, 56, 56),
        ];
        for (heading, lines, rows, ingredient, step) in table {
            assert_eq!(ingredient_height(heading, lines), ingredient, "{lines}");
            assert_eq!(step_height(heading, lines, rows), step, "{lines} {rows}");
        }
    }

    #[test]
    fn chips_wrap_in_the_methods_width() {
        let table: [(&[u32], u32); 7] = [
            (&[], 0),
            (&[200], 1),
            (&[200, 200, 200], 1),
            (&[200, 200, 213], 2),
            (&[200, 200, 212], 1),
            (&[644], 1),
            (&[300, 645, 300], 3),
        ];
        for (widths, rows) in table {
            assert_eq!(chip_rows(widths), rows, "{widths:?}");
        }
    }

    #[test]
    fn fifteen_ingredient_rows_fit_whole_and_thirteen_with_a_pager() {
        let fifteen = column(&[72; 15], 0);
        assert_eq!((fifteen.pages(), fifteen.page(0)), (1, 0..15));
        let sixteen = column(&[72; 16], 0);
        assert_eq!(sixteen.pages(), 2);
        assert_eq!((sixteen.page(0), sixteen.page(1)), (0..13, 13..16));
    }

    #[test]
    fn a_page_takes_what_fits_and_never_splits_an_item() {
        let c = column(&[500, 500, 4, 500, 500], 0);
        let pages: Vec<_> = (0..c.pages()).map(|p| c.page(p)).collect();
        assert_eq!(pages, [0..3, 3..5]);
        // The gap counts between neighbours only: 1004 = 500 + 4 + 500.
        let c = column(&[500, 500], 4);
        assert_eq!(c.pages(), 1);
        let c = column(&[600, 600], 0);
        assert_eq!(c.pages(), 2);
        assert_eq!(c.page_of(1), 1);
        assert_eq!(c.page(2), 0..0);
    }

    #[test]
    fn an_item_that_fills_a_page_sits_alone_and_one_taller_is_counted() {
        let c = column(&[100, ROOM_PAGED, 100], 0);
        assert_eq!((c.page(0), c.page(1), c.page(2)), (0..1, 1..2, 2..3));
        assert_eq!(c.too_tall, 0);
        let c = column(&[100, ROOM_PAGED + 1, 100, 100], STEP_GAP);
        assert_eq!((c.page(0), c.page(1), c.page(2)), (0..1, 1..2, 2..4));
        assert_eq!(c.too_tall, 1);
        // A lone tall item is no pager.
        let one = column(&[ROOM_WHOLE + 1], 0);
        assert_eq!((one.pages(), one.page(0), one.too_tall), (1, 0..1, 1));
        let empty = column(&[], 0);
        assert_eq!(
            (empty.pages(), empty.page(0), empty.is_paged()),
            (1, 0..0, false)
        );
    }

    fn recipe_of<'a>(ingredients: &'a [Ingredient<'a>], steps: &'a [Step<'a>]) -> Recipe<'a> {
        Recipe {
            id: RecipeId([7; 16]),
            rev: 1,
            name: "Stew",
            meta: "Serves 4",
            photo: None,
            ingredients: List::from(ingredients),
            steps: List::from(steps),
            more: 0,
        }
    }

    fn ingredient(heading: bool, quantity: &'static str) -> Ingredient<'static> {
        Ingredient {
            heading,
            quantity,
            text: "flour",
        }
    }

    fn step(text: &'static str, secs: &[u32]) -> Step<'static> {
        Step {
            heading: false,
            continues: false,
            text,
            durations: Durations::new(secs).unwrap(),
        }
    }

    #[test]
    fn the_two_columns_page_apart() {
        let ingredients = [ingredient(false, "2½ cups"); 30];
        let steps = [step("Stir.", &[]); 4];
        let recipe = recipe_of(&ingredients, &steps);
        let mut layout = Layout::new();
        // Thirty rows page; four short steps do not.
        layout.open(&recipe, |_| 1, |_| 2, |_| 100);
        assert_eq!(layout.ingredients.pages(), 3);
        assert_eq!(layout.steps.pages(), 1);
        let on = |page| layout.ingredients_on(&recipe, page, Ticks::NONE).count();
        assert_eq!((on(0), on(1), on(2), on(3)), (13, 13, 4, 0));
        assert_eq!(layout.steps_on(&recipe, 0).count(), 4);
        // A method that pages leaves the ingredients' page alone.
        let steps = [step("Stir.", &[]); 12];
        let recipe = recipe_of(&ingredients, &steps);
        layout.open(&recipe, |_| 1, |_| 4, |_| 100);
        assert_eq!((layout.ingredients.pages(), layout.steps.pages()), (3, 4));
        assert_eq!(layout.steps.page(0), 0..3);
    }

    #[test]
    fn a_48_part_recipe_pages_and_numbers_its_steps() {
        let mut steps = [step("Stir.", &[]); STEPS_MAX];
        steps[0].heading = true;
        steps[1].durations = Durations::new(&[600]).unwrap();
        steps[2].continues = true;
        let ingredients = [ingredient(false, "1")];
        let recipe = recipe_of(&ingredients, &steps);
        let mut layout = Layout::new();
        layout.open(&recipe, |_| 1, |_| 3, |_| 150);
        let pages = layout.steps.pages();
        assert!(pages >= 8, "{pages}");
        let all: Vec<_> = (0..pages)
            .flat_map(|p| layout.steps_on(&recipe, p))
            .collect();
        assert_eq!(all.len(), STEPS_MAX);
        assert!(all.iter().enumerate().all(|(i, s)| s.index == i));
        let numbers: Vec<_> = all.iter().map(|s| s.number).collect();
        assert_eq!(&numbers[..5], [None, Some(1), None, Some(2), Some(3)]);
        assert_eq!(numbers[STEPS_MAX - 1], Some(46));
        assert_eq!(layout.steps.page_of(STEPS_MAX - 1), pages - 1);
    }

    #[test]
    fn ticks_show_on_rows_and_never_on_headings_or_past_the_cap() {
        let ingredients = [
            ingredient(true, ""),
            ingredient(false, "1"),
            ingredient(false, "2"),
        ];
        let recipe = recipe_of(&ingredients, &[]);
        let mut layout = Layout::new();
        layout.open(&recipe, |_| 1, |_| 1, |_| 1);
        let ticks = Ticks::NONE
            .toggled(0)
            .toggled(2)
            .toggled(64)
            .toggled(2)
            .toggled(1);
        let rows: Vec<_> = layout
            .ingredients_on(&recipe, 0, ticks)
            .map(|r| r.ticked)
            .collect();
        assert_eq!(rows, [false, true, false]);
        assert!(!ticks.contains(64) && ticks.toggled(1) == Ticks::NONE.toggled(0));
    }

    #[test]
    fn chips_carry_the_timer_key_and_whole_minutes() {
        let steps = [
            step("Boil.", &[90, 600]),
            step("Rest.", &[]),
            step("Bake.", &[3600]),
        ];
        let recipe = recipe_of(&[], &steps);
        let mut layout = Layout::new();
        layout.open(&recipe, |_| 1, |_| 1, |_| 100);
        let rows: Vec<_> = layout.steps_on(&recipe, 0).collect();
        let chips = rows[0].chips.as_slice();
        assert_eq!(chips.len(), 2);
        assert_eq!((chips[0].seconds, chips[0].minutes), (90, 2));
        assert_eq!(chips[1].key, timer_key(recipe.id, 0, 600));
        assert!(rows[1].chips.as_slice().is_empty());
        assert_eq!(
            rows[2].chips.as_slice()[0].key,
            timer_key(recipe.id, 2, 3600)
        );
        assert_ne!(chips[0].key, chips[1].key);
    }
}
