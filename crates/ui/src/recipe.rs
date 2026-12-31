//! What the recipe page says: where each column breaks into pages, the step numbers and the
//! ticks. No drawing.
//!
//! The page measures each item once when the recipe opens and hands the heights to
//! [`Pages::open`]. A [`Pages`] is made once at start, and nothing allocates.

use std::fmt::Write;

use protocol::List;
use protocol::cooking::{DURATIONS_MAX, INGREDIENTS_MAX, Ingredient, Recipe, STEPS_MAX, Step};

use crate::column::{Column, Item};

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
        ingredient_height: impl FnMut(&Ingredient<'_>) -> u32,
        mut step_height: impl FnMut(&Step<'_>) -> u32,
    ) {
        self.fit_ingredients(recipe, ingredient_height);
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

    /// Breaks the ingredients alone: their amounts were scaled, so their rows may wrap anew.
    pub fn fit_ingredients(
        &mut self,
        recipe: &Recipe<'_>,
        mut height: impl FnMut(&Ingredient<'_>) -> u32,
    ) {
        self.ingredients.fit(
            recipe.ingredients.iter().map(|i| Item {
                height: height(&i),
                heading: i.heading,
                continues: false,
            }),
            0,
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
                ingredient: i,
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
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IngredientRow<'a> {
    /// The ingredient in the recipe, which is its tick's bit.
    pub index: usize,
    /// Its top, from the page's first row, and its height.
    pub y: u32,
    pub height: u32,
    pub heading: bool,
    /// Its amount and unit, for [`write_quantity`].
    pub ingredient: Ingredient<'a>,
    pub text: &'a str,
    pub ticked: bool,
}

const FRACTIONS: [(f32, &str); 9] = [
    (1.0 / 8.0, "\u{202f}\u{215b}"),
    (1.0 / 4.0, "\u{202f}\u{bc}"),
    (1.0 / 3.0, "\u{202f}\u{2153}"),
    (3.0 / 8.0, "\u{202f}\u{215c}"),
    (1.0 / 2.0, "\u{202f}\u{bd}"),
    (5.0 / 8.0, "\u{202f}\u{215d}"),
    (2.0 / 3.0, "\u{202f}\u{2154}"),
    (3.0 / 4.0, "\u{202f}\u{be}"),
    (7.0 / 8.0, "\u{202f}\u{215e}"),
];

/// The fraction `part` is, to a thousandth, and how it is written.
fn fraction(part: f32) -> Option<(f32, &'static str)> {
    let near = |(f, _): &&(f32, &str)| (part - f).abs() < 1e-3;
    FRACTIONS.iter().find(near).copied()
}

/// Writes a count as a cook writes it: `2 ½`, `1 ⅓`, `1.25`. A quarter, a third or an eighth is
/// its fraction's glyph, set a narrow no-break space (U+202F) off a whole number. A fraction is
/// matched to a thousandth, as Mealie stores a third.
pub fn write_count(n: f32, out: &mut String) {
    let (whole, part) = (n.floor(), n - n.floor());
    if !(1e-3..1.0 - 1e-3).contains(&part) {
        let _ = write!(out, "{}", n.round());
        return;
    }
    if let Some((_, written)) = fraction(part) {
        if whole > 0.0 {
            let _ = write!(out, "{whole}{written}");
        } else {
            out.push_str(written.trim_start());
        }
        return;
    }
    // The shortest text that reads back, unless that is float noise.
    let start = out.len();
    let _ = write!(out, "{n}");
    if out.len() - start > 5 {
        out.truncate(start);
        let _ = write!(out, "{n:.2}");
        let kept = out.trim_end_matches('0').trim_end_matches('.').len();
        out.truncate(kept);
    }
}

/// The amount a cook measures nearest a scaled `amount`, within about a tenth of it:
/// - under ten, a whole number and a quarter, a third or a half, and never under an eighth;
/// - under a hundred, a whole number;
/// - from there a multiple of 5, then of 50 from a thousand, and so on.
fn measured(amount: f32) -> f32 {
    if amount < 10.0 {
        let whole = amount.floor();
        let least = if whole == 0.0 { 0.125 } else { 0.0 };
        let parts = [least, 0.25, 1.0 / 3.0, 0.5, 2.0 / 3.0, 0.75, 1.0];
        let off = |part: &f32| (amount - whole - part).abs();
        let nearest = parts.iter().min_by(|a, b| off(a).total_cmp(&off(b)));
        return whole + nearest.copied().unwrap_or(least);
    }
    let mut step = if amount < 100.0 { 1.0 } else { 5.0 };
    while amount >= step * 200.0 {
        step *= 10.0;
    }
    (amount / step).round() * step
}

/// Writes an ingredient's quantity: its amount `scale` times over, then its unit, the plural
/// after more than one. The recipe's own amount is written as it is, and a scaled one as a cook
/// would measure it.
pub fn write_quantity(i: &Ingredient<'_>, scale: f32, out: &mut String) {
    // Mealie's 0.333 is a third: taken as one before it is scaled, or four times over it is
    // 1.332 and no fraction.
    let whole = i.amount.floor();
    let part = fraction(i.amount - whole).map_or(i.amount - whole, |(exact, _)| exact);
    let mut amount = whole + part;
    if amount > 0.0 && scale != 1.0 {
        amount = measured(amount * scale);
    }
    if amount > 0.0 {
        write_count(amount, out);
    }
    let many = amount > 1.0 + 1e-3 && !i.unit_plural.is_empty();
    let unit = if many { i.unit_plural } else { i.unit };
    if !(out.is_empty() || unit.is_empty()) {
        out.push(' ');
    }
    out.push_str(unit);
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

    fn recipe_of<'a>(ingredients: &'a [Ingredient<'a>], steps: &'a [Step<'a>]) -> Recipe<'a> {
        Recipe {
            id: RecipeId([7; 16]),
            etag: 1,
            name: "Stew",
            yields: 4.0,
            yield_text: "",
            times: "",
            ingredients: List::from(ingredients),
            steps: List::from(steps),
            more: 0,
            photo: None,
        }
    }

    fn ingredient(heading: bool, unit: &'static str) -> Ingredient<'static> {
        Ingredient {
            heading,
            amount: 0.0,
            unit,
            unit_plural: "",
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

    #[test]
    fn a_quantity_is_written_as_a_cook_would_with_its_unit_plural_over_one() {
        let counts = [
            (2.0, "2"),
            (0.5, "\u{bd}"),
            (2.5, "2\u{202f}\u{bd}"),
            (1.25, "1\u{202f}\u{bc}"),
            (0.333, "⅓"),
            (1.3333333, "1\u{202f}⅓"),
            (0.125, "⅛"),
            (0.2, "0.2"),
            (2.675, "2.675"),
            // A third of a cup, three times over.
            (0.333 * 3.0, "1"),
            (0.41666, "0.42"),
        ];
        for (n, written) in counts {
            let mut out = String::new();
            write_count(n, &mut out);
            assert_eq!(out, written, "{n}");
        }
        let scaled = |amount, scale, unit, unit_plural| {
            let mut out = String::new();
            let i = Ingredient {
                heading: false,
                amount,
                unit,
                unit_plural,
                text: "",
            };
            write_quantity(&i, scale, &mut out);
            out
        };
        let quantity = |amount, unit, unit_plural| scaled(amount, 1.0, unit, unit_plural);
        assert_eq!(quantity(1.0, "cup", "cups"), "1 cup");
        assert_eq!(quantity(1.5, "cup", "cups"), "1\u{202f}\u{bd} cups");
        assert_eq!(quantity(2.0, "tsp", ""), "2 tsp");
        assert_eq!(quantity(3.0, "", ""), "3");
        assert_eq!(quantity(0.0, "pinch", ""), "pinch");
        // For six where the recipe serves four, and for one.
        assert_eq!(scaled(0.333, 4.0, "cup", "cups"), "1\u{202f}⅓ cups");
        // Three quarters for four where the recipe serves three: one, not over one.
        assert_eq!(scaled(0.75, 4.0 / 3.0, "cup", "cups"), "1 cup");
        // A scaled amount is one a cook measures; the recipe's own is left as it is written.
        assert_eq!(quantity(1125.0, "ml", ""), "1125 ml");
        for (amount, scale, written) in [
            (750.0, 1.5, "1150"),
            (250.0, 7.0 / 6.0, "290"),
            (25.0, 1.5, "38"),
            (2.5, 5.0 / 6.0, "2"),
            (1.5, 7.0 / 6.0, "1\u{202f}\u{be}"),
            (1.0, 5.0 / 6.0, "\u{be}"),
            (0.25, 0.25, "⅛"),
        ] {
            assert_eq!(scaled(amount, scale, "", ""), written, "{amount} x {scale}");
        }
    }
}
