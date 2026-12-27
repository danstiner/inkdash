//! What the recipe page says: where each column breaks into pages, the step numbers and the
//! ticks. No drawing.
//!
//! The page measures each item once when the recipe opens and hands the heights to
//! [`Pages::open`]. A [`Pages`] is made once at start, and nothing allocates.

use protocol::List;
use protocol::cooking::{DURATIONS_MAX, INGREDIENTS_MAX, Ingredient, Recipe, STEPS_MAX, Step};

/// The page breaks of the open recipe's two columns.
#[derive(Debug)]
pub struct Pages {
    pub ingredients: Column<INGREDIENTS_MAX>,
    pub steps: Column<STEPS_MAX>,
}

impl Pages {
    pub const fn new() -> Self {
        Pages {
            ingredients: Column::new(),
            steps: Column::new(),
        }
    }

    /// Breaks `recipe` into pages from the height of each row, which the page gets from
    /// [`ingredient_height`] and [`step_height`]. Each is asked once a row, in order.
    pub fn open(
        &mut self,
        recipe: &Recipe<'_>,
        mut ingredient_height: impl FnMut(&Ingredient<'_>) -> u32,
        mut step_height: impl FnMut(&Step<'_>) -> u32,
    ) {
        self.ingredients.fit(
            recipe.ingredients.iter().map(|i| Item {
                height: ingredient_height(&i),
                heading: i.heading,
                continues: false,
            }),
            0,
            ROOM,
        );
        self.steps.fit(
            recipe.steps.iter().map(|s| Item {
                height: step_height(&s),
                heading: s.heading,
                continues: s.continues,
            }),
            STEP_GAP,
            ROOM,
        );
    }

    /// The rows on an ingredients page.
    pub fn ingredients_on<'a>(
        &self,
        recipe: &Recipe<'a>,
        page: usize,
        ticks: Ticks,
    ) -> impl Iterator<Item = IngredientRow<'a>> + use<'a, '_> {
        let places = self.ingredients.places(page, 0);
        let first = self.ingredients.page(page).start;
        recipe
            .ingredients
            .iter()
            .enumerate()
            .skip(first)
            .zip(places)
            .map(move |((index, i), (y, height))| IngredientRow {
                index,
                y,
                height,
                heading: i.heading,
                quantity: i.quantity,
                text: i.text,
                // A heading is never crossed off, whatever its bit.
                ticked: !i.heading && ticks.contains(index),
            })
    }

    /// The steps on a method page.
    pub fn steps_on<'a>(
        &self,
        recipe: &Recipe<'a>,
        page: usize,
    ) -> impl Iterator<Item = StepRow<'a>> + use<'a, '_> {
        let range = self.steps.page(page);
        let places = self.steps.places(page, STEP_GAP);
        recipe
            .steps
            .iter()
            .enumerate()
            // Before the skip: a step's number counts the steps on the pages above.
            .scan(0, |number, (index, s)| {
                let numbered = !s.heading && !s.continues;
                *number += u8::from(numbered);
                Some(StepRow {
                    index,
                    y: 0,
                    height: 0,
                    number: numbered.then_some(*number),
                    heading: s.heading,
                    text: s.text,
                    durations: s.durations,
                })
            })
            .skip(range.start)
            .zip(places)
            .map(|(row, (y, height))| StepRow { y, height, ..row })
    }
}

impl Default for Pages {
    fn default() -> Self {
        Pages::new()
    }
}

/// One ingredient row to draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IngredientRow<'a> {
    /// The ingredient in the recipe, which is its tick's bit.
    pub index: usize,
    /// Its top, from the page's first row, and its height.
    pub y: u32,
    pub height: u32,
    pub heading: bool,
    /// As the add-on shaped it, fractions included.
    pub quantity: &'a str,
    pub text: &'a str,
    pub ticked: bool,
}

/// One step to draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StepRow<'a> {
    /// The step in the recipe.
    pub index: usize,
    /// Its top, from the page's first step, and its height, chips included.
    pub y: u32,
    pub height: u32,
    /// None for a heading and for a part that continues.
    pub number: Option<u8>,
    pub heading: bool,
    pub text: &'a str,
    /// The seconds of each chip under the step.
    pub durations: List<'a, u32, DURATIONS_MAX>,
}

/// One item to place in a column.
#[derive(Clone, Copy)]
pub(crate) struct Item {
    pub(crate) height: u32,
    /// A heading stays on the page of the item after it.
    pub(crate) heading: bool,
    /// A part that continues stays on the page of the step it continues.
    pub(crate) continues: bool,
}

/// A column's breaks: which items each page holds. Items never split, and a column that fits
/// whole has one page and no pager.
#[derive(Debug)]
pub struct Column<const N: usize> {
    /// The first item of each page.
    starts: [u8; N],
    heights: [u16; N],
    pages: u8,
    len: u8,
}

impl<const N: usize> Column<N> {
    pub(crate) const fn new() -> Self {
        const { assert!(N <= u8::MAX as usize) };
        Column {
            starts: [0; N],
            heights: [0; N],
            pages: 1,
            len: 0,
        }
    }

    /// Breaks the items, with `gap` between neighbours on a page, in `room`: the height of a
    /// column that fits whole, and of one over its pager. Items past `N` are not paged.
    ///
    /// A break that would fall after a heading or before a continued part moves back to before
    /// that heading or that numbered step, unless the group is taller than a page. Then a
    /// heading still moves with the one item under it, if the two fit.
    ///
    /// An item taller than a page sits alone and the page cuts it. The wire's bounds on a
    /// step and an ingredient keep any but one of very wide letters under a page.
    pub(crate) fn fit(
        &mut self,
        items: impl Iterator<Item = Item>,
        gap: u32,
        (whole, paged): (u32, u32),
    ) {
        *self = Column::new();
        let mut heights = [0u16; N];
        // Whether the item may not start a page, and whether that is for a heading above it.
        let mut glued = [false; N];
        let mut headed = [false; N];
        let mut total: u32 = 0;
        for (i, item) in items.take(N).enumerate() {
            total = total
                .saturating_add(item.height)
                .saturating_add(if i > 0 { gap } else { 0 });
            heights[i] = item.height.min(u32::from(u16::MAX)) as u16;
            glued[i] = i > 0 && (headed[i] || item.continues);
            if i + 1 < N {
                headed[i + 1] = item.heading;
            }
            self.len = i as u8 + 1;
        }
        self.heights = heights;
        if total <= whole {
            return;
        }
        let len = usize::from(self.len);
        let height = |items: &[u16]| items.iter().map(|&h| u32::from(h) + gap).sum::<u32>() - gap;
        let mut start = 0;
        while start < len {
            let mut end = start + 1;
            while end < len && height(&heights[start..=end]) <= paged {
                end += 1;
            }
            if end < len {
                let mut back = end;
                while back > start && glued[back] {
                    back -= 1;
                }
                // The group that would move: from `back` to the last item glued after `end`.
                let mut last = end;
                while last + 1 < len && glued[last + 1] {
                    last += 1;
                }
                let fits = |to: usize| height(&heights[back..=to]) <= paged;
                if back > start && (fits(last) || headed[end] && fits(end)) {
                    end = back;
                }
                self.starts[usize::from(self.pages)] = end as u8;
                self.pages += 1;
            }
            start = end;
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
        let start = usize::from(self.starts[page]);
        let end = if page + 1 < self.pages() {
            usize::from(self.starts[page + 1])
        } else {
            usize::from(self.len)
        };
        start..end
    }
}

impl<const N: usize> Column<N> {
    /// The top and height of each item on `page`, with `gap` between neighbours.
    pub(crate) fn places(&self, page: usize, gap: u32) -> impl Iterator<Item = (u32, u32)> + '_ {
        self.heights[self.page(page)].iter().scan(0, move |y, &h| {
            let place = (*y, u32::from(h));
            *y += u32::from(h) + gap;
            Some(place)
        })
    }
}

/// The ingredients that are ticked, one bit each, kept with the recipe held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ticks(u64);

impl Ticks {
    pub const NONE: Ticks = Ticks(0);

    fn contains(self, index: usize) -> bool {
        const { assert!(INGREDIENTS_MAX <= u64::BITS as usize) };
        index < INGREDIENTS_MAX && self.0 >> index & 1 == 1
    }

    /// The set with the ingredient at `index` flipped, or unchanged past the last there can be.
    pub fn toggled(self, index: usize) -> Ticks {
        if index < INGREDIENTS_MAX {
            Ticks(self.0 ^ 1 << index)
        } else {
            self
        }
    }
}

/// The most items a page holds, the shortest ones down a column that does not page: headings
/// among the ingredients, and one-line steps with their gaps in the method.
pub const INGREDIENT_ITEMS: usize = (ROOM_WHOLE / HEADING) as usize;
pub const STEP_ITEMS: usize = ((ROOM_WHOLE + STEP_GAP) / (STEP_LINE + STEP_GAP)) as usize;
const _: () = assert!(STEP_LINE <= HEADING && HEADING <= INGREDIENT_ROW);

/// Room for a column that does not page: from y 240 to the frame's margin.
const ROOM_WHOLE: u32 = 1132;
/// Room for a column that pages: it stops above the pager.
const ROOM_PAGED: u32 = 1004;
const ROOM: (u32, u32) = (ROOM_WHOLE, ROOM_PAGED);
/// A heading's line: the label row. A heading that wraps takes a row a line.
const HEADING: u32 = 56;
/// An ingredient row of one line, as tall as a row that takes a press, and what each line more
/// adds: its words' natural line, as Slint gives marked text no pitch.
const INGREDIENT_ROW: u32 = 72;
const INGREDIENT_WRAP: u32 = 52;
/// A method line, and the space between two steps.
const STEP_LINE: u32 = 48;
const STEP_GAP: u32 = 24;
/// A chip's height, the space between chips and between the text and its chips.
pub const CHIP: u32 = 56;
pub const CHIP_GAP: u32 = 16;
/// A chip's text is this far from its edge.
pub const CHIP_PAD: u32 = 24;
/// The width chips wrap in, from x 556 to 1216.
pub const CHIP_ROOM: u32 = 660;

/// The height of an ingredient row whose text wraps to `lines`: a row is never under one line.
pub fn ingredient_height(heading: bool, lines: u32) -> u32 {
    if heading {
        HEADING * lines.max(1)
    } else {
        INGREDIENT_ROW + INGREDIENT_WRAP * lines.saturating_sub(1)
    }
}

/// Where chips of these widths go when they wrap in [`CHIP_ROOM`]: each one's x from the first
/// chip's, and its row. A chip wider than the room has a row of its own.
pub fn chip_places(widths: &[u32]) -> impl Iterator<Item = (u32, u32)> + '_ {
    let (mut row, mut next) = (0, 0);
    widths.iter().map(move |&w| {
        if next > 0 && next + w > CHIP_ROOM {
            row += 1;
            next = 0;
        }
        let x = next;
        next = x + w + CHIP_GAP;
        (x, row)
    })
}

/// How many rows chips of these widths fill.
pub fn chip_rows(widths: &[u32]) -> u32 {
    chip_places(widths).last().map_or(0, |(_, row)| row + 1)
}

/// The height of a step whose text wraps to `lines`, with chips in `chip_rows` rows below it.
pub fn step_height(heading: bool, lines: u32, chip_rows: u32) -> u32 {
    if heading {
        return HEADING * lines.max(1);
    }
    STEP_LINE * lines.max(1) + chip_rows * (CHIP_GAP + CHIP)
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::cooking::RecipeId;

    fn fit(table: &[(u32, bool, bool)], gap: u32) -> Vec<core::ops::Range<usize>> {
        let mut c = Column::<8>::new();
        c.fit(
            table.iter().map(|&(height, heading, continues)| Item {
                height,
                heading,
                continues,
            }),
            gap,
            ROOM,
        );
        pages(&c)
    }

    fn column(heights: &[u32], gap: u32) -> Column<64> {
        let mut c = Column::new();
        c.fit(
            heights.iter().map(|&height| Item {
                height,
                heading: false,
                continues: false,
            }),
            gap,
            ROOM,
        );
        c
    }

    fn pages<const N: usize>(c: &Column<N>) -> Vec<core::ops::Range<usize>> {
        (0..c.pages()).map(|p| c.page(p)).collect()
    }

    #[test]
    fn heights_follow_the_design() {
        // (heading, lines, chip rows) -> ingredient, step
        let table = [
            (false, 0, 0, 72, 48),
            (false, 2, 0, 124, 96),
            (false, 10, 2, 540, 480 + 16 + 56 + 16 + 56),
            (true, 0, 2, 56, 56),
            (true, 3, 2, 168, 168),
        ];
        for (heading, lines, rows, ingredient, step) in table {
            assert_eq!(ingredient_height(heading, lines), ingredient, "{lines}");
            assert_eq!(step_height(heading, lines, rows), step, "{lines} {rows}");
        }
    }

    #[test]
    fn fifteen_ingredient_rows_fit_whole_and_thirteen_with_a_pager() {
        let fifteen = column(&[72; 15], 0);
        assert_eq!((fifteen.pages(), fifteen.page(0)), (1, 0..15));
        let sixteen = column(&[72; 16], 0);
        assert_eq!(pages(&sixteen), [0..13, 13..16]);
    }

    #[test]
    fn a_page_takes_what_fits_with_the_gap_between_neighbours() {
        assert_eq!(pages(&column(&[500, 500, 4, 500, 500], 0)), [0..3, 3..5]);
        // 1004 = 500 + 4 + 500.
        assert_eq!(pages(&column(&[500, 500, 500], 4)), [0..2, 2..3]);
        assert_eq!(pages(&column(&[500, 500, 500], 5)), [0..1, 1..2, 2..3]);
        assert_eq!(column(&[600, 600], 0).page(2), 0..0);
    }

    #[test]
    fn an_item_as_tall_as_a_page_or_taller_sits_alone() {
        let c = column(&[100, ROOM_PAGED, 100], 0);
        assert_eq!(pages(&c), [0..1, 1..2, 2..3]);
        let c = column(&[100, ROOM_PAGED + 1, 100, 100], STEP_GAP);
        assert_eq!(pages(&c), [0..1, 1..2, 2..4]);
        // A lone tall item is no pager.
        let one = column(&[ROOM_WHOLE + 1], 0);
        assert_eq!((one.pages(), one.page(0)), (1, 0..1));
        let empty = column(&[], 0);
        assert_eq!((empty.pages(), empty.page(0)), (1, 0..0));
    }

    #[test]
    fn a_heading_stays_with_the_item_after_it() {
        let (half, heading) = ((500, false, false), (4, true, false));
        // The heading fits the first page, where it would be the last: it moves to the next.
        assert_eq!(fit(&[half, half, heading, half], 0), [0..2, 2..4]);
        // One with an item too tall to share a page with it is left where it fell.
        let (most, page) = ((900, false, false), (ROOM_PAGED, false, false));
        assert_eq!(fit(&[most, heading, page], 0), [0..2, 2..3]);
        // One whose step has a part that fills a page moves with the step alone.
        let (step, part) = ((100, false, false), (901, false, true));
        assert_eq!(
            fit(&[(950, false, false), heading, step, part], 0),
            [0..1, 1..3, 3..4]
        );
    }

    #[test]
    fn a_continued_part_stays_with_its_numbered_step() {
        // The step and its two parts: the break moves before the step, not between its parts.
        let (half, step, part) = ((500, false, false), (300, false, false), (300, false, true));
        assert_eq!(fit(&[half, step, part, part], 0), [0..1, 1..4]);
        // Parts taller than a page with their step are left to break where they fall.
        let (small, step) = ((100, false, false), (ROOM_PAGED / 2, false, false));
        let part = (ROOM_PAGED / 2 + 1, false, true);
        assert_eq!(fit(&[small, step, part, part], 0), [0..2, 2..3, 3..4]);
    }

    fn recipe_of<'a>(ingredients: &'a [Ingredient<'a>], steps: &'a [Step<'a>]) -> Recipe<'a> {
        Recipe {
            id: RecipeId([7; 16]),
            etag: 1,
            name: "Stew",
            meta: "Serves 4",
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

    fn step(text: &'static str, secs: &'static [u32]) -> Step<'static> {
        Step {
            heading: false,
            continues: false,
            text,
            durations: List::from(secs),
        }
    }

    #[test]
    fn chips_wrap_in_their_room_and_a_wide_one_has_a_row_of_its_own() {
        let places = |w: &[u32]| chip_places(w).collect::<Vec<_>>();
        assert_eq!(places(&[]), []);
        assert_eq!(places(&[100, 200]), [(0, 0), (116, 0)]);
        // 300 + 16 + 344 is the room, to the pixel; a pixel more does not fit.
        assert_eq!(places(&[300, 344, 100]), [(0, 0), (316, 0), (0, 1)]);
        assert_eq!(places(&[300, 345]), [(0, 0), (0, 1)]);
        assert_eq!(places(&[700, 100]), [(0, 0), (0, 1)]);
        assert_eq!(chip_rows(&[300, 300, 100]), 2);
        assert_eq!(chip_rows(&[]), 0);
    }

    #[test]
    fn each_column_pages_by_its_own_heights() {
        let ingredients = [ingredient(false, "2½ cups"); 30];
        let steps = [step("Stir.", &[]); 4];
        let recipe = recipe_of(&ingredients, &steps);
        let mut pages = Pages::new();
        // Thirty rows page; four short steps do not.
        pages.open(&recipe, |_| 72, |_| 128);
        assert_eq!(pages.ingredients.pages(), 3);
        assert_eq!(pages.steps.pages(), 1);
        let on = |page| pages.ingredients_on(&recipe, page, Ticks::NONE).count();
        assert_eq!((on(0), on(1), on(2), on(3)), (13, 13, 4, 0));
        assert_eq!(pages.steps_on(&recipe, 0).count(), 4);
    }

    #[test]
    fn a_48_part_recipe_pages_and_numbers_its_steps() {
        let mut steps = [step("Stir.", &[]); STEPS_MAX];
        steps[0].heading = true;
        steps[1].durations = List::from(&[600][..]);
        steps[2].continues = true;
        let recipe = recipe_of(&[], &steps);
        let mut pages = Pages::new();
        pages.open(&recipe, |_| 72, |_| 192);
        let count = pages.steps.pages();
        assert!(count >= 8, "{count}");
        let all: Vec<_> = (0..count)
            .flat_map(|p| pages.steps_on(&recipe, p))
            .collect();
        assert_eq!(all.len(), STEPS_MAX);
        assert!(all.iter().enumerate().all(|(i, s)| s.index == i));
        let numbers: Vec<_> = all.iter().map(|s| s.number).collect();
        assert_eq!(&numbers[..5], [None, Some(1), None, Some(2), Some(3)]);
        assert_eq!(numbers[STEPS_MAX - 1], Some(46));
        assert!(all[1].durations.iter().eq([600]));
    }

    #[test]
    fn ticks_toggle_rows_and_show_on_no_heading_or_row_past_the_recipe() {
        let ingredients = [
            ingredient(true, ""),
            ingredient(false, "1"),
            ingredient(false, "2"),
        ];
        let recipe = recipe_of(&ingredients, &[]);
        let mut pages = Pages::new();
        pages.open(&recipe, |_| 72, |_| 64);
        let ticks = [0, 2, 64, 2, 1]
            .into_iter()
            .fold(Ticks::NONE, Ticks::toggled);
        let rows: Vec<_> = pages
            .ingredients_on(&recipe, 0, ticks)
            .map(|r| r.ticked)
            .collect();
        assert_eq!(rows, [false, true, false]);
        assert_eq!(ticks.toggled(1).toggled(0), Ticks::NONE);
    }
}
