//! View::WeatherPage with the sample's forecast. What the view says is tested in
//! `ui::weather_page`.

use golden::golden;
use ui::View;

use crate::{page, show};

pub fn weather_page_text_golden() -> Result<(), String> {
    let (surface, app) = show(View::Dashboard);
    ui::gallery::show(&app, View::WeatherPage);
    golden!(page(&surface), "weather-page-text")
}
