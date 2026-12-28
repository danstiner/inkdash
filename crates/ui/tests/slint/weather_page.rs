//! View::WeatherPage: the sample's forecast, and texts as long as the wire allows. What the view
//! says is tested in `ui::weather_page`.

use golden::{eq, golden};
use protocol::weather::page::{PAGE_DAYS, Packed, Page, PageDay, Reading, Scale};
use protocol::weather::{DAYS_MAX, Day, Forecast};
use protocol::{Date, TimeZone, UtcSeconds};
use render::Rect;
use slint::ComponentHandle;
use ui::weather_page::{DAY_PX, LEFT};
use ui::weather_screen::Shown;
use ui::{View, WeatherPagePlacement};

use crate::{page, show};

pub fn weather_page_text_golden() -> Result<(), String> {
    let (surface, app) = show(View::Dashboard);
    ui::gallery::show(&app, View::WeatherPage);
    golden!(page(&surface), "weather-page-text")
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
    let zone = TimeZone {
        offset_s: 0,
        next: None,
    };
    let mut shown = Shown::new();
    shown.update(&ui::weather_page::view(&forecast, None, &zone, first).unwrap());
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
