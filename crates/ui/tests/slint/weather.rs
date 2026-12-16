use golden::{Image, eq, golden};
use protocol::weather::{Condition, DAYS_MAX, Date, Day, Forecast, Reading};
use protocol::{DashState, Locale, Slot, TimeZone, UtcSeconds, Widget, overview};
use render::{Rect, Waveform, Zones};
use slint::ComponentHandle;
use ui::View;
use ui::dashboard::{Heard, Seen};
use ui::weather_widget::{Layout, Widths, layout};

use crate::clock::seen;
use crate::dashboard::slots;
use crate::looks::pipeline;
use crate::{Kept, ink_inside, page, say, show};

/// The coldest today the widget must hold, in whole degrees: its figure, and its high and low.
const TODAY_COLDEST: i16 = -14;
/// The coldest a row's high and low the widget must hold.
const ROWS_COLDEST: i16 = -24;
/// The hottest today it holds: a three-digit figure in Headline is the widest text, and one
/// digit more of 8 (105 to 129 have one) leaves the gaps under 4 px.
const TODAY_HOTTEST: i16 = 104;
/// The hottest a row's high and low it holds.
const ROWS_HOTTEST: i16 = 129;

/// The sample home's forecast with its first day on `date`, in the sample's clock. The
/// reading is from 09:00 that day.
fn forecast(date: i32, days: &[Day], reading: Option<i16>) -> Forecast {
    let mut all = [Day::EMPTY; DAYS_MAX];
    all[..days.len()].copy_from_slice(days);
    Forecast {
        date: Date(date),
        days: all,
        current: reading.map(|degrees| Reading {
            degrees,
            observed: UtcSeconds(i64::from(date) * 86_400 + 9 * 3600),
        }),
    }
}

fn day(condition: Condition, high: i16, low: i16) -> Day {
    Day {
        condition: Some(condition),
        high: Some(high),
        low: Some(low),
    }
}

/// The sample home with `forecast` in the weather's slot, or with none.
fn home_with(forecast: Option<Forecast>) -> DashState<'static> {
    let mut home = ui::dashboard::sample_state();
    let clock = home.slots.iter().next().expect("the sample has a clock");
    let mut slots = vec![clock];
    slots.extend(forecast.map(|f| Slot {
        id: overview::TOP_2,
        widget: Widget::Weather(f),
    }));
    home.slots = slots.into();
    home
}

/// Minutes at `hour` and `minute` on local day `date` of the sample home.
fn on(date: i64, hour: i64, minute: i64) -> i64 {
    date * 24 * 60 + hour * 60 + minute
}

/// The dashboard with its weather, and what it keeps between says.
struct Board {
    surface: render::Surface,
    app: ui::App,
    kept: Kept,
}

fn board() -> Board {
    let (surface, app) = show(View::Dashboard);
    let kept = Kept::new(&app);
    Board { surface, app, kept }
}

impl Board {
    fn say(&mut self, home: &DashState<'_>, minute: i64) {
        say(&self.app, &seen(home, minute), &mut self.kept);
    }

    fn slot(&self) -> Rect {
        slots(&self.app)[1]
    }

    /// Top 2, as drawn.
    fn crop(&self) -> Image {
        page(&self.surface).crop(self.slot())
    }

    /// The columns: where today's texts end, where the weekdays, the rows' icons and the
    /// slashes start, in px from the slot's left.
    fn columns(&self) -> [u16; 4] {
        let g = self.app.global::<ui::WeatherText>();
        [
            g.get_today_end(),
            g.get_weekday_x(),
            g.get_rows_icon_x(),
            g.get_slash_x(),
        ]
        .map(|x| x as u16)
    }

    /// Where row `k` of three is, from the slot's top, to the right of `from`.
    fn row(&self, k: u16, from: u16) -> Rect {
        let w = self.slot().w - from;
        Rect::new(from, 48 * k, w, 48)
    }
}

/// Says `forecast` at 09:41 on its first day.
fn shown(forecast: Forecast) -> Board {
    let mut board = board();
    board.say(
        &home_with(Some(forecast)),
        on(i64::from(forecast.date.0), 9, 41),
    );
    board
}

/// The summer sample: three rows, and a reading.
fn summer() -> Forecast {
    forecast(
        0,
        &[
            day(Condition::PartlyCloudy, 27, 16),
            day(Condition::Sunny, 29, 17),
            day(Condition::Rainy, 21, 14),
            day(Condition::Cloudy, 24, 15),
        ],
        Some(23),
    )
}

/// The width of every number text the widget can show: today in Headline, and the lines of
/// today's high and low, and the rows' highs, and slashes with lows, in Body Secondary. A
/// number is a whole degree in the envelope or a dash. The weekdays are the seven of the
/// fallback locale.
fn widest(app: &ui::App) -> Widths {
    let text = |n: Option<i16>| -> String {
        // The widget's own words for a number, through the view that makes them.
        let f = forecast(0, &[day(Condition::Sunny, 0, 0), Day::EMPTY], None);
        let mut f = f;
        f.days[0].high = n;
        let tz = TimeZone {
            offset_s: 0,
            next: None,
        };
        let v = ui::weather::view(&f, None, &tz, UtcSeconds(0), None).expect("a day to show");
        v.today.high.to_string()
    };
    let numbers = |coldest: i16, hottest: i16| -> Vec<String> {
        std::iter::once(None)
            .chain((coldest..=hottest).map(Some))
            .map(text)
            .collect()
    };
    let (today, rows) = (
        numbers(TODAY_COLDEST, TODAY_HOTTEST),
        numbers(ROWS_COLDEST, ROWS_HOTTEST),
    );
    let most = |texts: &mut dyn Iterator<Item = String>, width: &dyn Fn(&str) -> f32| -> f32 {
        texts.map(|t| width(&t)).fold(0.0, f32::max)
    };
    let (headline, body) = (
        |t: &str| app.headline_width(t),
        |t: &str| app.body_secondary_width(t),
    );
    let lines = today
        .iter()
        .flat_map(|h| today.iter().map(move |l| format!("{h} / {l}")));
    Widths {
        figure: most(&mut today.iter().cloned(), &headline),
        high_low: most(&mut lines.collect::<Vec<_>>().into_iter(), &body),
        weekday: most(
            &mut Locale::FALLBACK.weekdays.iter().map(|d| d.to_string()),
            &body,
        ),
        high: most(&mut rows.iter().cloned(), &body),
        rest: most(&mut rows.iter().map(|n| format!("/{n}")), &body),
    }
}

/// The layout at the widest of everything, as the app has its tokens.
fn widest_layout(app: &ui::App) -> (Widths, Layout) {
    let (g, size) = (app.global::<ui::Grid>(), app.global::<ui::Size>());
    let w = widest(app);
    let today_left = app.global::<ui::WeatherText>().get_today_left();
    (w, layout(g.invoke_span(4), today_left, size.get_mark(), &w))
}

pub fn the_widest_numbers_fit_the_slot() -> Result<(), String> {
    let (_surface, app) = show(View::Dashboard);
    let (w, at) = widest_layout(&app);
    if at.fits {
        Ok(())
    } else {
        Err(format!(
            "the gaps are under 4 px, the spare width {:.2} px: {w:?}",
            at.spare
        ))
    }
}

/// The figure's digits' tops are on the first row's capitals' tops, and the rows keep their
/// pitch.
pub fn the_figure_and_the_rows_have_their_places() -> Result<(), String> {
    let board = shown(summer());
    let [today_end, weekday_x, rows_icon_x, _] = board.columns();
    let p = board.crop();
    let near = |a: u16, b: u16, what: &str| {
        if a.abs_diff(b) <= 1 {
            Ok(())
        } else {
            Err(format!("{what}: {a} against {b}"))
        }
    };
    // The figure's box, left of today's end and above the high and low.
    let figure = p
        .crop(Rect::new(107, 0, today_end - 107, 76))
        .ink()
        .ok_or("no figure")?;
    // Each row's weekday ends on the baseline, 48 apart; the third is at 136.
    let (mut tops, mut bottoms) = (Vec::new(), Vec::new());
    for k in 0..3 {
        let weekday = Rect::new(weekday_x, 48 * k, rows_icon_x - weekday_x - 2, 48);
        let ink = p.crop(weekday).ink().ok_or("no weekday")?;
        tops.push(48 * k + ink.y);
        bottoms.push(48 * k + ink.bottom());
    }
    near(
        figure.y,
        tops[0],
        "the figure's top and the first row's capitals",
    )?;
    near(bottoms[1], bottoms[0] + 48, "the second row")?;
    near(bottoms[2], bottoms[0] + 96, "the third row")?;
    near(bottoms[2], 136, "the third row's baseline")
}

pub fn the_sun_s_rays_touch_the_slot_s_left_edge() -> Result<(), String> {
    let board = shown(forecast(
        0,
        &[day(Condition::Sunny, 27, 16), day(Condition::Sunny, 29, 17)],
        Some(23),
    ));
    let slot = board.slot();
    let ink = board
        .crop()
        .crop(Rect::new(0, 0, 107, 112))
        .ink()
        .ok_or("no icon")?;
    if ink.x > 1 {
        return Err(format!("the ink starts {} px in", ink.x));
    }
    // Nothing is left of the slot.
    let p = page(&board.surface);
    let left = Rect::new(slot.x - 9, slot.y, 9, slot.h);
    eq(p.crop(left).ink(), None)
}

pub fn all_the_ink_is_inside_the_slot_and_the_slashes_line_up() -> Result<(), String> {
    let board = shown(summer());
    ink_inside(&page(&board.surface), board.slot())?;
    let [.., slash_x] = board.columns();
    let p = board.crop();
    let mut lefts = Vec::new();
    for k in 0..3 {
        let slash = Rect::new(slash_x, 48 * k, 12, 48);
        lefts.push(p.crop(slash).ink().ok_or("no slash")?.x);
    }
    eq(lefts[0] == lefts[1] && lefts[1] == lefts[2], true).map_err(|e| format!("{lefts:?}: {e}"))
}

pub fn without_a_view_the_slot_is_empty() -> Result<(), String> {
    let mut board = board();
    // A device with no state, and a state with no forecast.
    eq(board.crop().ink(), None)?;
    board.say(&home_with(None), on(0, 9, 41));
    eq(board.crop().ink(), None)?;
    // A forecast that went away leaves nothing behind.
    board.say(&home_with(Some(summer())), on(0, 9, 41));
    eq(board.crop().ink().is_some(), true)?;
    board.say(&home_with(None), on(0, 9, 41));
    eq(board.crop().ink(), None)
}

/// The forecast of a Tuesday, whose rows are Wednesday to Friday, the last the narrowest.
fn tuesday(days: &[Day]) -> Forecast {
    forecast(5, days, Some(23))
}

pub fn a_missing_third_row_leaves_its_place_blank() -> Result<(), String> {
    let rows = [
        day(Condition::Sunny, 27, 16),
        day(Condition::Cloudy, 29, 17),
        day(Condition::Rainy, 21, 14),
        day(Condition::Cloudy, 5, 3),
    ];
    let full = shown(tuesday(&rows));
    let two = shown(tuesday(&rows[..3]));
    let [today_end, ..] = two.columns();
    eq(two.columns(), full.columns())?;
    let from = today_end;
    eq(two.crop().crop(two.row(2, from)).ink(), None)?;
    let both = Rect::new(from, 0, 560 - from, 96);
    eq(two.crop().crop(both), full.crop().crop(both))
}

/// Top 2 and the area a change next to it may redraw: `INK_BLEED` further out each side.
fn reach(slot: Rect) -> Rect {
    let b = ui::INK_BLEED;
    Rect::new(slot.x - b, slot.y - b, slot.w + 2 * b, slot.h + 2 * b)
}

/// A pipeline on the dashboard, saying one sample at a time.
struct Ticker {
    p: render::Pipeline<ui::App>,
    kept: Kept,
}

impl Ticker {
    fn new(home: &DashState<'_>, minute: i64) -> Ticker {
        let p = pipeline(View::Dashboard);
        let mut t = Ticker {
            kept: Kept::new(p.next()),
            p,
        };
        say(t.p.next(), &seen(home, minute), &mut t.kept);
        let cut = ui::cuts(t.p.next());
        t.p.first(&Zones {
            pictures: &[],
            cut: &cut,
        });
        t
    }

    /// Says `home` at `minute`; what is sent.
    fn to(&mut self, home: &DashState<'_>, minute: i64) -> Vec<(Rect, Waveform)> {
        let Ticker { p, kept } = self;
        say(p.next(), &seen(home, minute), kept);
        let cut = ui::cuts(p.next());
        let zones = Zones {
            pictures: &[],
            cut: &cut,
        };
        let sent = p.advance(|_| {}, &zones);
        sent.into_iter().map(|u| (u.area, u.waveform)).collect()
    }
}

pub fn a_clock_minute_sends_nothing_inside_top_2() -> Result<(), String> {
    let home = home_with(Some(summer()));
    let mut t = Ticker::new(&home, on(0, 9, 41));
    let top_2 = slots(t.p.next())[1];
    let sent = t.to(&home, on(0, 9, 42));
    eq(sent.is_empty(), false)?;
    for (area, _) in sent {
        if area.intersects(&top_2) {
            return Err(format!("{area:?} reaches {top_2:?}"));
        }
    }
    Ok(())
}

pub fn a_changed_forecast_stays_in_top_2() -> Result<(), String> {
    let mut changed = summer();
    changed.days[1].high = Some(30);
    let mut t = Ticker::new(&home_with(Some(summer())), on(0, 9, 41));
    let (top_1, top_2) = (slots(t.p.next())[0], slots(t.p.next())[1]);
    let sent = t.to(&home_with(Some(changed)), on(0, 9, 41));
    eq(sent.is_empty(), false)?;
    for (area, waveform) in sent {
        if !reach(top_2).holds(area.aligned(&render::E1003)) || area.intersects(&top_1) {
            return Err(format!("{area:?} is not inside {top_2:?}"));
        }
        eq(waveform, Waveform::Gc16)?;
    }
    Ok(())
}

pub fn the_same_forecast_again_sends_nothing() -> Result<(), String> {
    let mut t = Ticker::new(&home_with(Some(summer())), on(0, 9, 41));
    eq(t.to(&home_with(Some(summer())), on(0, 9, 41)), Vec::new())
}

fn golden_of(forecast: Forecast, name: &str) -> Result<(), String> {
    let board = shown(forecast);
    golden!(board.crop(), name)
}

pub fn weather_summer_golden() -> Result<(), String> {
    golden_of(summer(), "weather-summer")
}

pub fn weather_cold_golden() -> Result<(), String> {
    golden_of(
        forecast(
            0,
            &[
                day(Condition::Snowy, -10, -22),
                day(Condition::Snowy, -12, -20),
                day(Condition::Snowy, -15, -24),
                day(Condition::Snowy, -11, -19),
            ],
            Some(-14),
        ),
        "weather-cold",
    )
}

pub fn weather_hot_golden() -> Result<(), String> {
    golden_of(
        forecast(
            0,
            &[
                day(Condition::Sunny, 109, 86),
                day(Condition::Sunny, 109, 86),
                day(Condition::Sunny, 107, 88),
                day(Condition::Sunny, 105, 85),
            ],
            Some(104),
        ),
        "weather-hot",
    )
}

/// The evening feed has dropped today's daytime period: a night icon, no high, and a last
/// row with a high and no low.
pub fn weather_evening_golden() -> Result<(), String> {
    let some = |condition, high, low| Day {
        condition,
        high,
        low,
    };
    golden_of(
        forecast(
            0,
            &[
                some(Some(Condition::ClearNight), None, Some(41)),
                day(Condition::Cloudy, 55, 43),
                day(Condition::Rainy, 52, 44),
                some(Some(Condition::Sunny), Some(49), None),
            ],
            Some(45),
        ),
        "weather-evening",
    )
}

/// The add-on was lost yesterday. The forecast dated then has no third row, and its reading
/// went at midnight.
pub fn weather_after_midnight_golden() -> Result<(), String> {
    let mut board = board();
    let home = home_with(Some(summer()));
    let lost = Seen {
        heard: Heard::Lost,
        ..seen(&home, on(1, 0, 5))
    };
    say(&board.app, &lost, &mut board.kept);
    golden!(board.crop(), "weather-after-midnight")
}

pub fn weather_no_reading_golden() -> Result<(), String> {
    let mut f = summer();
    f.current = None;
    golden_of(f, "weather-no-reading")
}
