//! View::WeatherPage with the sample's forecast. What the view says is tested in
//! `ui::weather_page`.

use golden::{Image, eq, golden};
use render::{E1003, Rect, Surface, Zones};
use slint::ComponentHandle;
use ui::View;
use ui::dashboard::SAMPLE_ZONE;
use ui::weather_screen::Shown;

use crate::page;

/// The page's surface, with its painter.
fn surface() -> (Surface, ui::App) {
    let (surface, app) = Surface::tracking(E1003, || {
        let app = ui::app();
        app.set_view(View::WeatherPage);
        app.show().unwrap();
        app
    });
    surface.set_painter(Some(ui::weather_plots::painter(&app)));
    (surface, app)
}

pub fn weather_page_golden() -> Result<(), String> {
    let (surface, app) = surface();
    ui::gallery::show(&app, View::WeatherPage);
    golden!(page(&surface), "weather-page")
}

/// Slint does not know what is painted: a changed plot must still reach the panel.
pub fn a_changed_hour_is_repainted_by_a_partial_draw() -> Result<(), String> {
    const PLOTS: Rect = Rect::new(96, 736, 1712, 564);
    let zones = Zones::default();
    let (surface, app) = surface();
    let mut shown = Shown::new();
    ui::gallery::sample_weather_page(|forecast, now| {
        let mut view = ui::weather_page::view(forecast, None, &SAMPLE_ZONE, now).unwrap();
        shown.update(&view);
        shown.apply(&app);
        let before = surface.render(&zones);
        view.plots.degrees[5].1 -= 3;
        eq(shown.update(&view), true)?;
        shown.apply(&app);
        let drawn = surface.render_changed(&zones);
        let whole = surface.render(&zones);
        eq(whole.levels != before.levels, true)?;
        let changed = Image::of(&whole).changed_from(&Image::of(&before));
        let changed = changed.ok_or("nothing changed")?;
        eq(drawn.iter().any(|(area, _)| area.holds(changed)), true)?;
        for (area, levels) in &drawn {
            eq((PLOTS.holds(*area), *area), (true, *area))?;
            eq(*levels == whole.area(*area), true)?;
        }
        Ok(())
    })
}

/// The pop-up is over the plots.
pub fn nothing_is_painted_over_the_update_pop_up() -> Result<(), String> {
    let (surface, app) = surface();
    ui::gallery::show(&app, View::WeatherPage);
    ui::update_notice::show(&app, None);
    let painted = page(&surface);
    surface.set_painter(None);
    eq(painted.changed_from(&page(&surface)), None)
}
