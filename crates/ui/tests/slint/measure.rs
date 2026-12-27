//! The probes the recipe page measures with: the lines a text wraps to in each column's style
//! and width, and a chip's text width.

use golden::eq;

use crate::show;

pub fn texts_wrap_in_each_columns_width_and_a_heading_in_the_one_it_is_given() -> Result<(), String>
{
    let (_surface, app) = show(ui::View::Type);
    // An ingredient's words have 404 px, the bold quantity and the text as one, and a step 660.
    eq(app.ingredient_lines("1 cup", "plain flour"), 1)?;
    eq(app.ingredient_lines("", "unsalted butter, cubed"), 1)?;
    eq(app.ingredient_lines("250 g", "unsalted butter, cubed"), 2)?;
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
