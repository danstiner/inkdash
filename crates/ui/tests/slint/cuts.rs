use render::{E1003, Rect, Surface, Zones};
use slint::ComponentHandle;
use ui::View;

use crate::{eq, show};

/// View::Cuts: one cut at (110.5, 220.25) of 100.5 x 50.5, inside an offset parent, and with
/// `probe-second-cut` a second of 64 x 32 at (300, 400). Left and top round down, right and
/// bottom up; the list is sorted by top, and a cut under a false `if` is not in it.
pub fn a_cut_reports_its_box_in_screen_pixels_and_only_while_shown() -> Result<(), String> {
    let (_surface, app) = show(View::Cuts);
    eq(ui::cuts(&app), vec![Rect::new(110, 220, 101, 51)])?;
    app.set_probe_second_cut(true);
    eq(
        ui::cuts(&app),
        vec![Rect::new(110, 220, 101, 51), Rect::new(300, 400, 64, 32)],
    )?;
    // Asking again answers again.
    eq(ui::cuts(&app).len(), 2)?;
    app.set_probe_second_cut(false);
    eq(ui::cuts(&app), vec![Rect::new(110, 220, 101, 51)])?;
    app.set_view(View::Type);
    eq(ui::cuts(&app), Vec::new())
}

pub fn asking_for_cuts_draws_nothing() -> Result<(), String> {
    let (tracking, app) = Surface::tracking(E1003, ui::app);
    app.set_view(View::Cuts);
    app.show().unwrap();
    tracking.settle();
    ui::cuts(&app);
    ui::cuts(&app);
    eq(tracking.render_changed(&Zones::default()).len(), 0)
}
