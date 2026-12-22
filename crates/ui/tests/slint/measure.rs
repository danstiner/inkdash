//! The probes the recipe page measures with: the lines a text wraps to in each column's style
//! and width, and a chip's text width.

use golden::eq;

use crate::show;

pub fn texts_wrap_in_each_columns_width_and_a_heading_in_the_one_it_is_given() -> Result<(), String>
{
    let (_surface, app) = show(ui::View::Type);
    // A quantity has 136 px: "1 cup" fits, a long one wraps.
    eq(app.quantity_lines("1 cup"), 1)?;
    eq(app.quantity_lines("1 1/2 tablespoons") >= 2, true)?;
    // An ingredient has 356 px, a step 644.
    eq(app.ingredient_lines("plain flour"), 1)?;
    eq(
        app.ingredient_lines("plain flour, sifted twice through a fine sieve into the bowl") >= 3,
        true,
    )?;
    eq(app.step_lines("Stir."), 1)?;
    let long = "Stir the pot well and keep stirring until it is smooth, then taste it. ".repeat(3);
    eq(app.step_lines(&long) >= 6, true)?;
    // The same words fill more lines in the narrower column.
    let mut heading = String::new();
    while app.ingredient_heading_lines(&heading) < 2 {
        heading.push_str("Mix well ");
    }
    eq(
        (
            app.ingredient_heading_lines(&heading),
            app.step_heading_lines(&heading),
        ),
        (2, 1),
    )?;
    // And the probe reads each one again as its width says, in either order.
    eq(app.ingredient_heading_lines(&heading), 2)
}

pub fn a_chip_s_text_width_grows_with_its_words() -> Result<(), String> {
    let (_surface, app) = show(ui::View::Type);
    let (short, long) = (
        app.chip_text_width("8 min"),
        app.chip_text_width("1 hr 31 min"),
    );
    eq((short > 40.0, long > short), (true, true))
}
