//! View::WeatherPage: the sample's forecast, and texts as long as the wire allows. What the view
//! says is tested in `ui::weather_page`.

use std::time::Instant;

use golden::{Image, eq, golden};
use protocol::weather::page::{Alert, PAGE_DAYS, Packed, Page, PageDay, Reading, Scale};
use protocol::weather::{DAYS_MAX, Day, Forecast};
use protocol::{DashState, Date, Slot, UtcSeconds, Widget, overview};
use render::{E1003, Rect, Surface, Zones};
use slint::ComponentHandle;
use ui::dashboard::SAMPLE_ZONE;
use ui::navigation::{Draw, Navigation};
use ui::weather_page::{DAY_PX, HOUR_PX, LEFT, PageView};
use ui::weather_screen::Shown;
use ui::{View, WeatherPagePlacement, WeatherPageText};

use crate::clock::seen;
use crate::dashboard::slots;
use crate::{Kept, centre, page, say, show};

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
        let mut view = ui::weather_page::view(forecast, None, None, &SAMPLE_ZONE, now).unwrap();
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

/// The sample home with `forecast` in the weather's slot, and nothing else.
fn home_with<'a>(mut forecast: Forecast<'a>) -> DashState<'a> {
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

/// A tap on the widget opens the page and Close closes it. The open page changes on the hour, and
/// closes when its state has no weather or the clock has passed its hours. A tap on a forecast
/// without a page opens nothing.
pub fn the_weather_page_follows_taps_the_state_and_the_hour() -> Result<(), String> {
    let (surface, app) = show(View::Dashboard);
    let mut kept = Kept::new(&app);
    let mut navigation = Navigation::new(&app, 0);
    let start = Instant::now();
    ui::gallery::sample_weather_page(|forecast, now| {
        let home = home_with(*forecast);
        let mut bare = home_with(*forecast);
        bare.slots = Vec::new().into();
        let pageless = home_with(Forecast {
            page: None,
            ..*forecast
        });
        let mut step = |home: &DashState<'_>, minutes: i64, posted| {
            let now = Some(now + minutes * 60);
            navigation.step(Some(home), now, start, None, posted, &mut |_| false)
        };
        let widget = centre(slots(&app)[1]);

        say(&app, &seen(&pageless, now.0 / 60), &mut kept);
        surface.tap(widget.0, widget.1);
        eq(step(&pageless, 0, false), Draw::Dashboard)?;

        say(&app, &seen(&home, now.0 / 60), &mut kept);
        surface.tap(widget.0, widget.1);
        eq(step(&home, 0, false), Draw::Opened)?;
        // It is 09:41.
        eq(step(&home, 18, false), Draw::Same)?;
        eq(step(&home, 19, false), Draw::Changed)?;
        eq(step(&home, 19, true), Draw::Same)?;
        eq(step(&bare, 19, true), Draw::Closed)?;

        surface.tap(widget.0, widget.1);
        eq(step(&home, 0, false), Draw::Opened)?;
        eq(step(&home, 6 * 24 * 60, false), Draw::Closed)?;

        surface.tap(widget.0, widget.1);
        eq(step(&home, 0, false), Draw::Opened)?;
        navigation.show(&app, None, &Default::default());
        eq(app.get_view(), View::WeatherPage)?;
        // Over the alert bar.
        let close = centre(ui::controls(&app)[0].drawn);
        surface.tap(close.0, close.1);
        let now = Some(now);
        let closed = navigation.step(Some(&home), now, start, None, false, &mut |_| false);
        eq(closed, Draw::Closed)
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

/// The alerts' pop-up is over the plots, and what was under it is painted when it closes.
pub fn the_alerts_pop_up_covers_the_plots_and_gives_them_back() -> Result<(), String> {
    let zones = Zones::default();
    let (surface, app) = surface();
    ui::gallery::show(&app, View::WeatherPage);
    let closed = page(&surface);
    let bar = ui::controls(&app).into_iter().map(|c| c.drawn);
    let bar = centre(bar.max_by_key(|drawn| drawn.w).ok_or("no control")?);
    surface.tap(bar.0, bar.1);
    let open = page(&surface);
    golden!(open, "weather-page-alert")?;

    // The lowest control.
    let close = centre(ui::controls(&app).last().ok_or("no control")?.drawn);
    surface.tap(close.0, close.1);
    let area = open.changed_from(&closed).ok_or("no pop-up")?;
    let drawn = surface.render_changed(&zones);
    let whole = surface.render(&zones);
    eq(Image::of(&whole).changed_from(&closed), None)?;
    eq(drawn.iter().any(|(part, _)| part.holds(area)), true)?;
    for (part, levels) in &drawn {
        eq(*levels == whole.area(*part), true)?;
    }

    surface.tap(bar.0, bar.1);
    pop_up_is_clear(&surface, &closed, &open)
}

pub fn a_pop_up_whose_alert_went_stays_closed() -> Result<(), String> {
    let (_surface, app) = show(View::WeatherPage);
    let text = app.global::<WeatherPageText>();
    let mut shown = Shown::new();
    ui::gallery::sample_weather_page(|forecast, now| {
        let mut view = ui::weather_page::view(forecast, None, None, &SAMPLE_ZONE, now).unwrap();
        let mut show = |view: &PageView<'_>| {
            shown.update(view);
            shown.apply(&app);
        };
        show(&view);
        let last = view.alerts.iter().flatten().count() - 1;
        text.set_open(last as i32);
        eq(text.get_opened(), true)?;
        let alert = view.alerts[last].take();
        show(&view);
        eq(text.get_opened(), false)?;
        view.alerts[last] = alert;
        show(&view);
        eq(text.get_opened(), false)
    })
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
    let alerts = [Alert {
        name: "WIND, WAVES AND WIDESPREAD WATER WARNING AHEAD ",
        starts: first,
        ends: first + 14 * 3600,
        text: "",
    }; 3];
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
        alerts: alerts[..].into(),
    };
    let mut bytes = Vec::new();
    let forecast = Forecast {
        date,
        days: [Day::EMPTY; DAYS_MAX],
        current: None,
        page: Packed::write(&forecast_page, &mut bytes),
    };
    let mut shown = Shown::new();
    shown.update(&ui::weather_page::view(&forecast, None, None, &SAMPLE_ZONE, first).unwrap());
    shown.apply(&app);
    let image = page(&surface);
    // Left of the rules' labels, before the alert bar's outline, right of each reading, and right of each day's flags and total.
    let mut gaps = vec![Rect::new(0, 1180, 1, 90), Rect::new(1674, 58, 12, 60)];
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
