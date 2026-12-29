//! View::WeatherPage: the sample's page, and how a tap on the widget gets it. What the view says
//! is tested in `ui::weather_page`.

use std::cell::RefCell;
use std::time::Instant;

use golden::{eq, golden};
use protocol::weather::Forecast;
use protocol::{DashState, RequestKind, Slot, ToDevice, Widget, encode, overview};
use ui::View;
use ui::navigation::{Draw, Navigation};

use crate::clock::seen;
use crate::dashboard::slots;
use crate::{Kept, centre, page, say, show};

pub fn weather_page_golden() -> Result<(), String> {
    let (surface, app) = show(View::WeatherPage);
    ui::gallery::show(&app, View::WeatherPage);
    golden!(page(&surface), "weather-page")
}

/// The sample home with `forecast` in the weather's slot, and nothing else.
fn home_with<'a>(mut forecast: Forecast) -> DashState<'a> {
    // Without a day the widget draws nothing.
    forecast.days[0].high = Some(49);
    let mut home: DashState<'a> = ui::dashboard::sample_state();
    home.slots = vec![Slot {
        id: overview::TOP_2,
        widget: Widget::Weather(forecast),
    }]
    .into();
    home
}

/// A tap on the widget asks for the page and waits, pressed; the page opens when its copy
/// comes, and a tap that hour opens it from the copy held. The open page asks again each hour
/// and takes the copy that comes. A request that fails lets go of the widget.
pub fn a_tap_on_the_weather_asks_for_its_page_and_opens_it_when_it_comes() -> Result<(), String> {
    let (surface, app) = show(View::Dashboard);
    let mut kept = Kept::new(&app);
    let mut navigation = Navigation::new(&app, 4096);
    let start = Instant::now();
    let asked = RefCell::new(0);
    ui::gallery::sample_weather_page(|sample, forecast, now| {
        let home = home_with(*forecast);
        let step = |navigation: &mut Navigation, minutes: i64| {
            let now = Some(now + minutes * 60);
            navigation.step(Some(&home), now, start, None, false, &mut |kind| {
                *asked.borrow_mut() += usize::from(kind == RequestKind::WeatherPage);
                true
            })
        };
        let came = |navigation: &mut Navigation| {
            let mut frame = encode(&ToDevice::WeatherPage(*sample));
            navigation.ended(RequestKind::WeatherPage, |into| {
                std::mem::swap(into, &mut frame);
                true
            });
        };
        let widget = centre(slots(&app)[1]);
        say(&app, &seen(&home, now.0 / 60), &mut kept);

        surface.tap(widget.0, widget.1);
        eq(step(&mut navigation, 0), Draw::Dashboard)?;
        eq((*asked.borrow(), navigation.weather_waiting()), (1, true))?;
        navigation.ended(RequestKind::WeatherPage, |_| false);
        eq(step(&mut navigation, 0), Draw::Dashboard)?;
        eq(navigation.weather_waiting(), false)?;

        surface.tap(widget.0, widget.1);
        eq(step(&mut navigation, 0), Draw::Dashboard)?;
        came(&mut navigation);
        eq(step(&mut navigation, 0), Draw::Opened)?;
        eq((*asked.borrow(), navigation.weather_waiting()), (2, false))?;
        navigation.show(&app, None, &Default::default());
        eq(app.get_view(), View::WeatherPage)?;

        // It is 09:41: the hour turns at 19 minutes, and the page asks then.
        eq(step(&mut navigation, 18), Draw::Same)?;
        eq(*asked.borrow(), 2)?;
        step(&mut navigation, 19);
        eq(*asked.borrow(), 3)?;
        came(&mut navigation);
        step(&mut navigation, 19);

        let close = ui::controls(&app);
        eq(close.len(), 1)?;
        let close = centre(close[0].drawn);
        surface.tap(close.0, close.1);
        eq(step(&mut navigation, 20), Draw::Closed)?;
        // The copy of this hour opens the page at once.
        app.set_view(View::Dashboard);
        surface.tap(widget.0, widget.1);
        eq(step(&mut navigation, 21), Draw::Opened)?;
        eq(*asked.borrow(), 3)
    })
}
