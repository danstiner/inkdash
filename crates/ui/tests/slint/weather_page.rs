//! View::WeatherPage: the sample's page, and how a tap on the widget gets it. What the view says
//! is tested in `ui::weather_page`.

use std::cell::RefCell;
use std::time::Instant;

use golden::{Image, eq, golden};
use protocol::weather::Forecast;
use protocol::weather::Hours;
use protocol::weather::page::{Alert, Figure, PAGE_DAYS, Page, PageDay};
use protocol::{
    DashState, Date, RequestKind, Slot, TimeZone, ToDevice, UtcSeconds, Widget, encode, overview,
};
use render::{E1003, Rect, Surface, Zones};
use slint::ComponentHandle;
use ui::navigation::{Draw, Navigation};
use ui::weather_page::{DAY_PX, HOUR_PX, LEFT, PageView};
use ui::weather_screen::Shown;
use ui::{View, WeatherPagePlacement, WeatherPageText};

use crate::clock::seen;
use crate::dashboard::slots;
use crate::{Kept, centre, page, say, show};

/// The sample's zone.
const UTC: TimeZone = TimeZone {
    offset_s: 0,
    next: None,
};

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
    let (surface, app) = show(View::WeatherPage);
    ui::gallery::show(&app, View::WeatherPage);
    golden!(page(&surface), "weather-page")
}

/// The places of the days' hill and of the picked day's own.
fn hills(app: &ui::App) -> [Rect; 2] {
    let place = app.global::<WeatherPagePlacement>();
    let wide = PAGE_DAYS as u16 * DAY_PX;
    let (days, own) = (place.get_strip_y() as u16, place.get_day_y() as u16);
    [
        Rect::new(LEFT, days, wide, 152),
        Rect::new(LEFT, own, wide, 304),
    ]
}

/// What of `part` differs between two screens, in screen px.
fn changed_in(part: Rect, screen: &Image, before: &Image) -> Option<Rect> {
    let changed = screen.crop(part).changed_from(&before.crop(part))?;
    Some(Rect::new(
        part.x + changed.x,
        part.y + changed.y,
        changed.w,
        changed.h,
    ))
}

/// Slint does not know what is painted: a changed hour must still reach the panel, by a draw of
/// the hills alone. Today's own is under the page.
pub fn a_changed_hour_is_repainted_by_a_partial_draw() -> Result<(), String> {
    let zones = Zones::default();
    let (surface, app) = surface();
    let [hill, own] = hills(&app);
    let mut shown = Shown::new();
    ui::gallery::sample_weather_page(|sample, _, now| {
        let mut show = |page: &Page<'_>| {
            let view = ui::weather_page::view(page, None, None, &UTC, now);
            let changed = shown.update(&view.ok_or("no view")?);
            shown.apply(&app);
            Ok::<_, String>(changed)
        };
        show(sample)?;
        let before = surface.render(&zones);
        // The day's sixth mark, which is neither its high nor its low: no text changes.
        let mut warmer = *sample;
        warmer.days[0].hours.as_mut().ok_or("no hours")?.degrees[5] += 2;
        eq(show(&warmer)?, true)?;
        let drawn = surface.render_changed(&zones);
        let whole = surface.render(&zones);
        let (screen, before) = (Image::of(&whole), Image::of(&before));
        // The crest bends over the two hours either side of the mark.
        let changed = changed_in(hill, &screen, &before).ok_or("nothing changed")?;
        eq((changed.w <= 4 * HOUR_PX, changed), (true, changed))?;
        let bent = changed_in(own, &screen, &before).ok_or("the same hill")?;
        for changed in [changed, bent] {
            eq(drawn.iter().any(|(area, _)| area.holds(changed)), true)?;
        }
        for (area, levels) in &drawn {
            eq(
                (hill.holds(*area) || own.holds(*area), *area),
                (true, *area),
            )?;
            eq(*levels == whole.area(*area), true)?;
        }
        Ok(())
    })
}

/// A tap on a day puts its own hill under the page. Slint does not know what is painted: the
/// other day's hill must still reach the panel, by a partial draw.
pub fn a_tap_on_a_day_brings_its_own_hill_by_a_partial_draw() -> Result<(), String> {
    let zones = Zones::default();
    let (surface, app) = surface();
    ui::gallery::show(&app, View::WeatherPage);
    let [hill, own] = hills(&app);
    let before = Image::of(&surface.render(&zones));
    // The third day, in its part of the days' hill.
    surface.tap(hill.x + 2 * DAY_PX + DAY_PX / 2, hill.y + hill.h / 2);
    eq(app.global::<WeatherPageText>().get_picked(), 2)?;
    let drawn = surface.render_changed(&zones);
    let whole = surface.render(&zones);
    let changed = changed_in(own, &Image::of(&whole), &before).ok_or("the same hill")?;
    eq(drawn.iter().any(|(area, _)| area.holds(changed)), true)?;
    for (area, levels) in &drawn {
        eq(*levels == whole.area(*area), true)?;
    }
    Ok(())
}

/// The update pop-up is over the hill: nothing is painted on it or its shadow.
pub fn nothing_is_painted_over_the_update_pop_up() -> Result<(), String> {
    let (surface, app) = show(View::WeatherPage);
    ui::gallery::show(&app, View::WeatherPage);
    let closed = page(&surface);
    ui::update_notice::show(&app, None);
    pop_up_is_clear(&surface, &closed, &page(&surface))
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

/// The alerts' pop-up is over the hill, and what was under it is painted when it closes.
pub fn the_alerts_pop_up_covers_the_hill_and_gives_it_back() -> Result<(), String> {
    let zones = Zones::default();
    let (surface, app) = surface();
    ui::gallery::show(&app, View::WeatherPage);
    let closed = page(&surface);
    let bar = ui::controls(&app).into_iter().map(|c| c.drawn);
    let bar = centre(bar.max_by_key(|drawn| drawn.w).ok_or("no control")?);
    surface.tap(bar.0, bar.1);
    let open = page(&surface);

    // The lowest control.
    let close = ui::controls(&app).into_iter().map(|c| c.drawn);
    let close = centre(close.max_by_key(|drawn| drawn.y).ok_or("no control")?);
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

/// An alert that ends takes its open pop-up with it, and the one that follows stays closed.
pub fn a_pop_up_whose_alert_went_stays_closed() -> Result<(), String> {
    let (_surface, app) = show(View::WeatherPage);
    let text = app.global::<WeatherPageText>();
    let mut shown = Shown::new();
    ui::gallery::sample_weather_page(|sample, _, now| {
        let view = ui::weather_page::view(sample, None, None, &UTC, now);
        let mut view = view.ok_or("no view")?;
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

/// Texts as long as the wire allows stay out of their neighbours' places. The hill's px are in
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
    // The widest high and low: a minus and two digits each.
    let mut degrees = [-38; 25];
    degrees[0] = -40;
    let wire = Page {
        date: Date(20_811),
        now: None,
        days: [PageDay {
            hours: Some(Hours {
                degrees,
                sky: [0; 24],
                wind: [0; 24],
            }),
            chance: Some(100),
            total: "12.5 inches snow",
            flags: ["AQI 112 high", "Wind 40 mph!"],
        }; PAGE_DAYS],
        figures: [Figure {
            label: "Relative humidit",
            value: "100 per cent",
        }; 6][..]
            .into(),
        alerts: alerts[..].into(),
    };
    let mut shown = Shown::new();
    let view = ui::weather_page::view(&wire, None, None, &UTC, first);
    shown.update(&view.ok_or("no view")?);
    shown.apply(&app);
    let image = page(&surface);
    // Before the alert bar's outline, right of each column of the picked day's lines, between
    // each day's words over the hill and the next day's rule, and right of its chance and total
    // under it.
    let mut gaps = vec![Rect::new(1674, 58, 12, 60)];
    let (lines, today) = (placement.get_lines_y(), placement.get_today_y());
    let line = placement.get_line_width() as u16;
    gaps.extend((1..=4).map(|cell| Rect::new(LEFT + cell * line - 12, lines as u16, 10, 96)));
    let under = placement.get_strip_y() as u16 + 152;
    for column in 1..=PAGE_DAYS as u16 {
        let side = LEFT + column * DAY_PX;
        gaps.push(Rect::new(side - 30, today as u16, 12, 128));
        gaps.push(Rect::new(side - 12, under + 16, 10, 48));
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

        // The rightmost: the alert bar is a control too.
        let close = ui::controls(&app).into_iter().map(|c| c.drawn);
        let close = centre(close.max_by_key(|drawn| drawn.x).ok_or("no control")?);
        surface.tap(close.0, close.1);
        eq(step(&mut navigation, 20), Draw::Closed)?;
        // The copy of this hour opens the page at once.
        app.set_view(View::Dashboard);
        surface.tap(widget.0, widget.1);
        eq(step(&mut navigation, 21), Draw::Opened)?;
        eq(*asked.borrow(), 3)
    })
}
