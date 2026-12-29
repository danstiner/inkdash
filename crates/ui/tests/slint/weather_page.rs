//! View::WeatherPage: the sample's forecast, and texts as long as the wire allows. What the view
//! says is tested in `ui::weather_page`.

use golden::{Image, eq, golden};
use protocol::weather::page::{PAGE_DAYS, Packed, Page, PageDay, Reading, Scale};
use protocol::weather::{DAYS_MAX, Day, Forecast};
use protocol::{Date, UtcSeconds};
use render::{E1003, Rect, Surface, Zones};
use slint::ComponentHandle;
use ui::dashboard::SAMPLE_ZONE;
use ui::weather_page::{DAY_PX, HOUR_PX, LEFT};
use ui::weather_screen::Shown;
use ui::{View, WeatherPagePlacement};

use crate::{page, show};

/// The page's surface, which can draw only what changed.
fn surface() -> (Surface, ui::App) {
    Surface::tracking(E1003, || {
        let app = ui::app();
        app.set_view(View::WeatherPage);
        app.show().unwrap();
        app
    })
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
        // The two hours beside it at most: a number's edges do not change with the place's white.
        eq((changed.w <= 3 * HOUR_PX, changed), (true, changed))?;
        eq(drawn.iter().any(|(area, _)| area.holds(changed)), true)?;
        for (area, levels) in &drawn {
            eq((PLOTS.holds(*area), *area), (true, *area))?;
            eq(*levels == whole.area(*area), true)?;
        }
        Ok(())
    })
}

/// Whether nothing is painted over the pop-up that `open` has and `closed` has not. Takes the
/// painter away.
fn pop_up_is_clear(surface: &Surface, closed: &Image, open: &Image) -> Result<(), String> {
    let area = open.changed_from(closed).ok_or("no pop-up")?;
    surface.set_painter(None);
    let unpainted = page(surface);
    // The box, and the shadow it throws down and to the right.
    for by in [0, 16] {
        let part = Rect::new(area.x + by, area.y + by, area.w - 16, area.h - 16);
        eq(open.crop(part).changed_from(&unpainted.crop(part)), None)?;
    }
    Ok(())
}

/// The pop-up is over the plots.
pub fn nothing_is_painted_over_the_update_pop_up() -> Result<(), String> {
    let (surface, app) = surface();
    ui::gallery::show(&app, View::WeatherPage);
    let closed = page(&surface);
    ui::update_notice::show(&app, None);
    pop_up_is_clear(&surface, &closed, &page(&surface))
}

/// The plots' px are in `ui::weather_page` and the columns' in the tokens.
pub fn the_day_columns_are_the_plots() -> Result<(), String> {
    let (_surface, app) = show(View::WeatherPage);
    let placement = app.global::<WeatherPagePlacement>();
    eq(placement.invoke_day_x(0), f32::from(LEFT))?;
    eq(placement.get_day_width(), f32::from(DAY_PX))
}

pub fn the_longest_texts_stay_in_their_places() -> Result<(), String> {
    let (surface, app) = show(View::WeatherPage);
    let date = Date(20_811);
    let first = UtcSeconds(i64::from(date.0) * 86_400);
    let reading = Reading {
        label: "Relative humidit",
        value: "100 per cent",
    };
    let readings = [reading; 6];
    const DEGREES: [i16; 24] = [40; 24];
    let forecast_page = Page {
        first_hour: first,
        degrees: DEGREES[..].into(),
        conditions: &[0; 24],
        days: [PageDay {
            day: None,
            night: None,
            chance: Some(100),
            total: "12.5 inches snow",
            flags: ["AQI 112 high", "Wind 40 mph!"],
        }; PAGE_DAYS],
        first_step: first,
        steps: [][..].into(),
        scale: Scale {
            caption: "Millimetres of rain an h",
            low: "WWWWWWWW",
            high: "WWWWWWWW",
        },
        freezing: 0,
        readings: readings[..].into(),
        alerts: [][..].into(),
    };
    let mut bytes = Vec::new();
    let forecast = Forecast {
        date,
        days: [Day::EMPTY; DAYS_MAX],
        current: None,
        page: Packed::write(&forecast_page, &mut bytes),
    };
    let mut shown = Shown::new();
    shown.update(&ui::weather_page::view(&forecast, None, &SAMPLE_ZONE, first).unwrap());
    shown.apply(&app);
    let image = page(&surface);
    // Left of the rules' labels, right of each reading, and right of each day's flags and total.
    let mut gaps = vec![Rect::new(0, 1180, 1, 90)];
    gaps.extend((1..=3).map(|cell| Rect::new(720 + cell * 360 - 12, 208, 10, 232)));
    for column in 1..=PAGE_DAYS as u16 {
        let side = LEFT + column * DAY_PX;
        gaps.push(Rect::new(side - 12, 600, 10, 48));
        gaps.push(Rect::new(side - 12, 1300, 10, 48));
    }
    for gap in gaps {
        if let Some(ink) = image.crop(gap).ink() {
            return Err(format!("ink in {gap:?}, at {ink:?}"));
        }
    }
    Ok(())
}
