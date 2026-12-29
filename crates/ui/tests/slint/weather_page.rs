//! View::WeatherPage: the sample's page, and how a tap on the widget gets it. What the view says
//! is tested in `ui::weather_page`.

use std::cell::RefCell;
use std::time::Instant;

use golden::{Image, eq, golden};
use protocol::weather::Forecast;
use protocol::weather::page::{Alert, Figure, PAGE_DAYS, Page, PageDay, Scale};
use protocol::{
    DashState, Date, RequestKind, Slot, TimeZone, ToDevice, UtcSeconds, Widget, encode, overview,
};
use render::{E1003, Rect, Surface, Zones};
use slint::ComponentHandle;
use ui::navigation::{Draw, Navigation};
use ui::weather_page::{DAY_PX, HOUR_PX, LEFT};
use ui::weather_screen::Shown;
use ui::{View, WeatherPagePlacement};

use crate::clock::seen;
use crate::dashboard::slots;
use crate::{Kept, centre, page, say, show};

/// The sample's zone.
const UTC: TimeZone = TimeZone {
    offset_s: 0,
    next: None,
};

pub fn weather_page_golden() -> Result<(), String> {
    let (surface, app) = show(View::WeatherPage);
    ui::gallery::show(&app, View::WeatherPage);
    golden!(page(&surface), "weather-page")
}

/// Slint does not know what is painted: a changed plot must still reach the panel, by a draw of
/// the plots alone.
pub fn a_changed_hour_is_repainted_by_a_partial_draw() -> Result<(), String> {
    const PLOTS: Rect = Rect::new(96, 606, 1712, 694);
    let zones = Zones::default();
    let (surface, app) = Surface::tracking(E1003, || {
        let app = ui::app();
        app.set_view(View::WeatherPage);
        app.show().unwrap();
        app
    });
    let mut shown = Shown::new();
    ui::gallery::sample_weather_page(|sample, forecast, now| {
        let view = ui::weather_page::view(sample, Some(forecast), None, None, &UTC, now);
        let mut view = view.ok_or("no view")?;
        shown.update(&view);
        shown.apply(&app);
        let before = surface.render(&zones);
        view.plots.degrees[5].1 -= 3;
        eq(shown.update(&view), true)?;
        shown.apply(&app);
        let drawn = surface.render_changed(&zones);
        let whole = surface.render(&zones);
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

/// The update pop-up is over the plots: nothing is painted on it or its shadow.
pub fn nothing_is_painted_over_the_update_pop_up() -> Result<(), String> {
    let (surface, app) = show(View::WeatherPage);
    ui::gallery::show(&app, View::WeatherPage);
    let closed = page(&surface);
    ui::update_notice::show(&app, None);
    let open = page(&surface);
    let area = open.changed_from(&closed).ok_or("no pop-up")?;
    surface.set_painter(None);
    let unpainted = page(&surface);
    // The box, and the shadow it throws down and to the right.
    for by in [0, 16] {
        let part = Rect::new(area.x + by, area.y + by, area.w - 16, area.h - 16);
        eq(open.crop(part).changed_from(&unpainted.crop(part)), None)?;
    }
    Ok(())
}

/// Texts as long as the wire allows stay out of their neighbours' places. The plots' px are in
/// `ui::weather_page` and the columns' in the tokens: they are the same columns.
pub fn the_longest_texts_stay_in_their_places() -> Result<(), String> {
    let (surface, app) = show(View::WeatherPage);
    let placement = app.global::<WeatherPagePlacement>();
    eq(placement.invoke_day_x(0), f32::from(LEFT))?;
    eq(placement.get_day_width(), f32::from(DAY_PX))?;
    let first = UtcSeconds(i64::from(Date(20_811).0) * 86_400);
    // The wire's longest name, three times: the bar has its times and "+2" too.
    let alerts = [Alert {
        name: "WIND, WAVES AND WIDESPREAD WATER WARNING AHEAD W",
        starts: first,
        ends: first + 14 * 3600,
        text: "",
    }; 3];
    let wire = Page {
        first_hour: first,
        degrees: [40; 24][..].into(),
        conditions: [0; 24][..].into(),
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
        figures: [Figure {
            label: "Relative humidit",
            value: "100 per cent",
        }; 6][..]
            .into(),
        alerts: alerts[..].into(),
    };
    let mut shown = Shown::new();
    let view = ui::weather_page::view(&wire, None, None, None, &UTC, first);
    shown.update(&view.ok_or("no view")?);
    shown.apply(&app);
    let image = page(&surface);
    // Left of the rules' labels, before the alert bar's outline, right of each figure, and right of each day's flags and of its
    // chance and total.
    let mut gaps = vec![Rect::new(0, 1140, 1, 120), Rect::new(1674, 58, 12, 60)];
    gaps.extend((1..=3).map(|cell| Rect::new(464 + cell * 448 - 12, 201, 10, 96)));
    for column in 1..=PAGE_DAYS as u16 {
        let side = LEFT + column * DAY_PX;
        gaps.push(Rect::new(side - 12, 470, 10, 48));
        gaps.push(Rect::new(side - 12, 1300, 10, 48));
    }
    for gap in gaps {
        if let Some(ink) = image.crop(gap).ink() {
            return Err(format!("ink in {gap:?}, at {ink:?}"));
        }
    }
    Ok(())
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
