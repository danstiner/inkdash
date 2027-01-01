use std::cell::OnceCell;
use std::ops::RangeInclusive;
use std::rc::Rc;

use golden::{Image, eq};
use protocol::weather::{Condition, DAYS_MAX, Day, Forecast, Hours, Reading};
use protocol::{DashState, Date, Locale, Slot, TimeZone, UtcSeconds, Widget, overview};
use render::{Rect, Waveform, Zones};
use slint::ComponentHandle;
use ui::View;

use crate::clock::seen;
use crate::dashboard::slots;
use crate::looks::pipeline;
use crate::{Kept, ink_inside, page, say, show};

/// The sample home's forecast with its first day on `date`, in the sample's clock. The
/// reading is from 09:00 that day.
fn forecast(date: i32, days: &[Day], reading: Option<i16>) -> Forecast {
    let mut all = [Day::EMPTY; DAYS_MAX];
    all[..days.len()].copy_from_slice(days);
    Forecast {
        today: None,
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

/// Where the widget's columns are, in px from the slot's left, as `WeatherPlacement` has them.
#[derive(Clone, Copy, Debug)]
struct Places {
    /// Where today's box starts. It ends where the weekdays start.
    today_x: u16,
    /// Where today's icon box ends.
    icon_bottom: u16,
    weekday_x: u16,
    row_icon_x: u16,
    /// Where the highs' column starts and ends.
    high_x: u16,
    high_end: u16,
    /// Where the slashes and the lows start.
    slash_x: u16,
    low_x: u16,
    /// Where the lows' column ends.
    end: u16,
    /// The slot's height.
    h: u16,
}

impl Places {
    /// The part of today's box that holds the figure.
    fn figure(&self) -> Rect {
        Rect::new(self.today_x, 0, self.weekday_x - self.today_x, UNDER_FIGURE)
    }

    /// The part of today's box that holds today's high and low.
    fn today_line(&self) -> Rect {
        let figure = self.figure();
        Rect::new(figure.x, UNDER_FIGURE, figure.w, self.h - UNDER_FIGURE)
    }

    /// Row `k` of three, from `from` to `to`.
    fn row(&self, k: u16, from: u16, to: u16) -> Rect {
        Rect::new(from, ROW * k, to - from, ROW)
    }

    /// The whole of row `k`: its weekday, icon, high and low.
    fn whole_row(&self, k: u16) -> Rect {
        self.row(k, self.weekday_x, self.end)
    }
}

/// Today's figure is drawn above this y of the slot, and today's high and low under it.
const UNDER_FIGURE: u16 = 84;

/// A row's height: the slot has three.
const ROW: u16 = 48;

fn places(app: &ui::App) -> Places {
    let p = app.global::<ui::WeatherPlacement>();
    let px = |length: f32| length.round() as u16;
    let high_end = p.get_high_x() + p.get_high();
    let slash_x = high_end + p.get_high_to_slash();
    let low_x = slash_x + p.get_slash() + p.get_slash_to_low();
    Places {
        today_x: px(p.get_today_x()),
        icon_bottom: px(p.get_today_icon_y() + p.get_today_icon_height()),
        weekday_x: px(p.get_weekday_x()),
        row_icon_x: px(p.get_row_icon_x()),
        high_x: px(p.get_high_x()),
        high_end: px(high_end),
        slash_x: px(slash_x),
        low_x: px(low_x),
        end: px(low_x + p.get_low()),
        h: slots(app)[1].h,
    }
}

/// The sweep, drawn once for all the tests that look at it. The tests run on one thread.
fn sweep() -> Rc<Sweep> {
    SWEEP.with(|kept| {
        let draw = || {
            let mut at = None;
            let drawn = cases()
                .into_iter()
                .map(|(name, forecast)| {
                    let board = shown(forecast);
                    at = Some(places(&board.app));
                    Drawn {
                        name,
                        forecast,
                        page: page(&board.surface),
                        slot: board.slot(),
                    }
                })
                .collect();
            Rc::new(Sweep {
                at: at.expect("a case"),
                drawn,
            })
        };
        kept.get_or_init(draw).clone()
    })
}

thread_local! {
    static SWEEP: OnceCell<Rc<Sweep>> = const { OnceCell::new() };
}

/// Every one of `cases` drawn, and where the columns are.
struct Sweep {
    at: Places,
    drawn: Vec<Drawn>,
}

impl Sweep {
    fn case(&self, name: &str) -> &Drawn {
        let found = self.drawn.iter().find(|d| d.name == name);
        found.expect("a case of that name")
    }
}

/// One of `cases` as the dashboard drew it at 09:41 on its first day.
struct Drawn {
    name: &'static str,
    forecast: Forecast,
    page: Image,
    slot: Rect,
}

impl Drawn {
    /// Top 2.
    fn crop(&self) -> Image {
        self.page.crop(self.slot)
    }
}

/// Forecasts from across what the widget shows, by name: ordinary days with a reading and
/// without, a narrow figure, the hot end, the widest of everything, and an evening with a
/// high and a low missing. Each has three rows, and between them the rows have every weekday.
fn cases() -> Vec<(&'static str, Forecast)> {
    let mut no_reading = summer();
    no_reading.current = None;
    let narrow = forecast(
        3,
        &[
            day(Condition::PartlyCloudy, 12, -3),
            day(Condition::Sunny, 10, 1),
            day(Condition::Rainy, 8, -2),
            day(Condition::Cloudy, 13, 4),
        ],
        Some(7),
    );
    let hot = forecast(
        0,
        &[
            day(Condition::Sunny, 140, 108),
            day(Condition::Sunny, 138, 108),
            day(Condition::Sunny, 140, 106),
            day(Condition::Sunny, 108, 100),
        ],
        Some(108),
    );
    vec![
        ("summer", summer()),
        ("no reading", no_reading),
        ("narrow", narrow),
        ("hot", hot),
        ("cold", cold()),
        ("evening", evening()),
    ]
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

/// The widest of everything: a cold figure, with Wed and −40° in the rows (day 5 is a
/// Tuesday). Today's high and low are the first row's.
fn cold() -> Forecast {
    forecast(
        5,
        &[
            day(Condition::Snowy, -38, -40),
            day(Condition::Snowy, -38, -40),
            day(Condition::Snowy, -30, -38),
            day(Condition::Snowy, -36, -40),
        ],
        Some(-38),
    )
}

/// The evening feed has dropped today's daytime period: a night icon, no high, and a last
/// row with a high and no low.
fn evening() -> Forecast {
    let some = |condition, high, low| Day {
        condition: Some(condition),
        high,
        low,
    };
    forecast(
        0,
        &[
            some(Condition::ClearNight, None, Some(41)),
            day(Condition::Cloudy, 55, 43),
            day(Condition::Rainy, 52, 44),
            some(Condition::Sunny, Some(49), None),
        ],
        Some(45),
    )
}

/// The widget's own words for a temperature, through the view that makes them.
fn words(degrees: Option<i16>) -> String {
    let mut f = forecast(0, &[day(Condition::Sunny, 0, 0)], None);
    f.days[0].high = degrees;
    let tz = TimeZone {
        offset_s: 0,
        next: None,
    };
    let v = ui::weather::view(&f, None, &tz, UtcSeconds(0)).expect("a day to show");
    v.today.high.to_string()
}

/// Every text the widget is checked to hold is no wider than its column, the columns fill the
/// slot, and the cold case of the sweep has the widest text of each column.
pub fn every_temperature_and_weekday_fits_its_column() -> Result<(), String> {
    // The temperatures, in whole degrees, checked to fit, today and in the rows. A temperature
    // outside this range still shows: it may overlap its neighbour or run past the slot's edge.
    const FITS: RangeInclusive<i16> = -40..=140;
    let (_surface, app) = show(View::Dashboard);
    let at = places(&app);
    let place = app.global::<ui::WeatherPlacement>();
    let headline = |t: &str| app.headline_width(t);
    let body = |t: &str| app.body_secondary_width(t);
    eq(at.end, slots(&app)[1].w)?;
    eq(body("/"), place.get_slash())?;
    // The widest text of each column, by its width.
    let mut widest = [(0.0, String::new()), (0.0, String::new())];
    let mut keep = |k: usize, width: f32, text: &str| {
        if width > widest[k].0 {
            widest[k] = (width, text.to_string());
        }
    };
    // The figure has a blank pixel each side of it, a weekday and a row's icon one after.
    let figure_room = at.weekday_x - at.today_x - 2;
    let number_room = (at.high_end - at.high_x).min(at.end - at.low_x);
    let fits = |what: &str, text: &str, width: f32, room: u16| {
        if width <= f32::from(room) {
            Ok(())
        } else {
            Err(format!(
                "{what} {text} is {width} px wide, its room {room} px"
            ))
        }
    };
    for degrees in FITS {
        let text = words(Some(degrees));
        let (figure, number) = (headline(&text), body(&text));
        fits("the figure", &text, figure, figure_room)?;
        fits("the high or low", &text, number, number_room)?;
        keep(0, figure, &text);
        keep(1, number, &text);
    }
    let dash = words(None);
    fits("the high or low", &dash, body(&dash), number_room)?;
    let mut widest_weekday = (0.0, "");
    for weekday in Locale::FALLBACK.weekdays {
        let width = body(weekday);
        fits(
            "the weekday",
            weekday,
            width,
            at.row_icon_x - at.weekday_x - 1,
        )?;
        if width > widest_weekday.0 {
            widest_weekday = (width, weekday);
        }
    }
    let icon = place.get_row_icon_dx() + place.get_row_icon_width();
    fits("a row's", "icon", icon, at.high_x - at.row_icon_x - 1)?;
    // Today's high and low at their widest are narrower than the figure at its.
    let line = f32::from(at.end - at.high_x);
    fits("today's high and low", "at their widest", line, figure_room)?;
    // The cold case draws a text as wide as the widest in every column.
    let c = cold();
    let (figure, row) = (c.current.expect("a reading").degrees, c.days[1]);
    eq(headline(&words(Some(figure))), widest[0].0)?;
    eq(body(&words(row.high)), widest[1].0)?;
    eq(body(&words(row.low)), widest[1].0)?;
    let first_row = Locale::FALLBACK.weekdays[(c.date.weekday() + 1) % 7];
    eq(body(first_row), widest_weekday.0)
}

/// What is drawn stays inside the slot, and every column's last pixel is blank, so no text
/// reaches its neighbour: today's box has a blank pixel each side.
pub fn no_ink_crosses_a_column_s_edge() -> Result<(), String> {
    let sweep = sweep();
    let at = sweep.at;
    let edges = [
        ("today's box's left", at.today_x),
        ("today's box's right", at.weekday_x - 1),
        ("the weekdays' right", at.row_icon_x - 1),
        ("the rows' icons' right", at.high_x - 1),
        ("the slashes' right", at.low_x - 1),
    ];
    for drawn in &sweep.drawn {
        let named = |e: String| format!("{}: {e}", drawn.name);
        ink_inside(&drawn.page, drawn.slot).map_err(named)?;
        let p = drawn.crop();
        for (edge, x) in edges {
            if let Some(ink) = p.crop(Rect::new(x, 0, 1, at.h)).ink() {
                return Err(named(format!("ink at {edge}, x {x} y {}", ink.y)));
            }
        }
    }
    Ok(())
}

/// In every row of every case the slash starts at one x. The high, which ends with a degree
/// sign in all of them, ends within a pixel of one x inside its column: a text starts on a
/// whole pixel, and its width is not a whole number.
pub fn the_rows_slashes_share_one_x_and_the_highs_end_together() -> Result<(), String> {
    let sweep = sweep();
    let at = sweep.at;
    let (mut slashes, mut highs) = (Vec::new(), Vec::new());
    for drawn in &sweep.drawn {
        let p = drawn.crop();
        for k in 0..3 {
            let ink = |from: u16, to: u16| {
                let found = p.crop(at.row(k, from, to)).ink();
                found.ok_or(format!("{}: row {k} has nothing at {from}", drawn.name))
            };
            // Between the slash's start and the low's there is only the slash.
            slashes.push(at.slash_x + ink(at.slash_x, at.low_x)?.x);
            highs.push(at.high_x + ink(at.high_x, at.slash_x)?.right());
        }
    }
    let ends = |all: &[u16]| {
        let least = all.iter().min().copied();
        (least.unwrap_or(0), all.iter().max().copied().unwrap_or(0))
    };
    let (slash, high) = (ends(&slashes), ends(&highs));
    // The slash's ink starts within 2 px of its place, and the degree sign's ends within 6 px
    // of the column's end.
    eq(
        (
            slash.0 == slash.1,
            (at.slash_x..=at.slash_x + 2).contains(&slash.0),
            high.1 - high.0 <= 1,
            high.0 >= at.high_end - 6 && high.1 <= at.high_end,
        ),
        (true, true, true, true),
    )
    .map_err(|e| format!("slashes start at {slash:?}, highs end at {high:?}, {at:?}: {e}"))
}

/// Today's figure and today's high and low are each centered on the middle of today's box.
/// With no reading there is no figure.
pub fn today_s_figure_and_its_high_and_low_are_centered_on_one_axis() -> Result<(), String> {
    // A text's ink is off the text's own middle by half the difference of its first and last
    // glyphs' side bearings, up to 3 px here.
    const NEAR: u16 = 2 * 4;
    let sweep = sweep();
    let at = sweep.at;
    let middle_twice = at.today_x + at.weekday_x;
    for drawn in &sweep.drawn {
        let p = drawn.crop();
        let centered = |what: &str, part: Rect| {
            let Some(ink) = p.crop(part).ink() else {
                return Ok(false);
            };
            let ink_twice = 2 * (part.x + ink.x) + ink.w;
            if ink_twice.abs_diff(middle_twice) <= NEAR {
                Ok(true)
            } else {
                Err(format!(
                    "{}: {what} is at {} to {}, the middle at {}",
                    drawn.name,
                    part.x + ink.x,
                    part.x + ink.right(),
                    f32::from(middle_twice) / 2.0
                ))
            }
        };
        eq(
            (
                centered("the figure", at.figure())?,
                centered("the high and low", at.today_line())?,
            ),
            (drawn.forecast.current.is_some(), true),
        )
        .map_err(|e| format!("{}: {e}", drawn.name))?;
    }
    Ok(())
}

/// Today's high and low are the same drawing as a row's: the same three texts with the same
/// gaps. In the cold case today's are the first row's.
pub fn today_s_high_and_low_are_drawn_like_a_row_s() -> Result<(), String> {
    let sweep = sweep();
    let (at, p) = (sweep.at, sweep.case("cold").crop());
    let today = p.drawing(at.today_line()).ok_or("no high and low today")?;
    let row = p
        .drawing(at.row(0, at.high_x, at.end))
        .ok_or("no first row")?;
    if today == row {
        Ok(())
    } else {
        Err(format!(
            "today's is {} x {}, the row's {} x {}, or they differ inside",
            today.width, today.height, row.width, row.height
        ))
    }
}

/// The figure's digits' tops are on the first row's capitals' tops, and the rows keep their
/// pitch.
pub fn the_figure_and_the_rows_have_their_places() -> Result<(), String> {
    let sweep = sweep();
    let (at, p) = (sweep.at, sweep.case("summer").crop());
    let near = |a: u16, b: u16, what: &str| {
        if a.abs_diff(b) <= 1 {
            Ok(())
        } else {
            Err(format!("{what}: {a} against {b}"))
        }
    };
    let figure = p.crop(at.figure()).ink().ok_or("no figure")?;
    // Each row's weekday ends on the baseline, 48 apart; the third is at 136.
    let (mut tops, mut bottoms) = (Vec::new(), Vec::new());
    for k in 0..3 {
        let weekday = at.row(k, at.weekday_x, at.row_icon_x);
        let ink = p.crop(weekday).ink().ok_or("no weekday")?;
        tops.push(ROW * k + ink.y);
        bottoms.push(ROW * k + ink.bottom());
    }
    near(
        figure.y,
        tops[0],
        "the figure's top and the first row's capitals",
    )?;
    near(bottoms[1], bottoms[0] + ROW, "the second row")?;
    near(bottoms[2], bottoms[0] + 2 * ROW, "the third row")?;
    near(bottoms[2], 136, "the third row's baseline")
}

pub fn the_sun_s_rays_touch_the_slot_s_left_edge() -> Result<(), String> {
    let sweep = sweep();
    // Today is sunny in the hot case.
    let (at, hot) = (sweep.at, sweep.case("hot"));
    let icon = Rect::new(0, 0, at.today_x, at.icon_bottom);
    let ink = hot.crop().crop(icon).ink().ok_or("no icon")?;
    if ink.x > 1 {
        return Err(format!("the ink starts {} px in", ink.x));
    }
    // Nothing is left of the slot.
    let slot = hot.slot;
    let left = Rect::new(slot.x - 9, slot.y, 9, slot.h);
    eq(hot.page.crop(left).ink(), None)
}

/// Every condition's icon is drawn inside its box: today's, 96 x 112 from 4 px left of the slot,
/// and a row's, 28 x 32 from 2 px into the icon column and 32 px at most tall.
pub fn every_icon_stays_inside_its_box() -> Result<(), String> {
    let mut board = board();
    let place = board.app.global::<ui::WeatherPlacement>();
    let at = places(&board.app);
    let px = |length: f32| length.round() as i32;
    let today = (px(place.get_today_icon_x()), px(place.get_today_icon_y()));
    let today = Rect::new(
        0,
        today.1 as u16,
        (today.0 + px(place.get_today_icon_width())) as u16,
        px(place.get_today_icon_height()) as u16,
    );
    let row_x = at.row_icon_x + px(place.get_row_icon_dx()) as u16;
    let (row_w, row_h) = (
        px(place.get_row_icon_width()) as u16,
        px(place.get_row_icon_height()) as u16,
    );
    for condition in Condition::ALL {
        let one = Day {
            condition: Some(condition),
            high: None,
            low: None,
        };
        board.say(&home_with(Some(forecast(0, &[one; 4], None))), on(0, 9, 41));
        let p = board.crop();
        let ink = p
            .crop(Rect::new(0, 0, at.today_x - 4, at.h))
            .ink()
            .ok_or(format!("{condition:?} has no icon today"))?;
        if ink.y < today.y || ink.y + ink.h > today.y + today.h || ink.x + ink.w > today.w {
            return Err(format!("{condition:?} draws {ink:?} outside {today:?}"));
        }
        for k in 0..3 {
            let column = at.row(k, at.row_icon_x, at.high_x);
            let ink = p
                .crop(column)
                .ink()
                .ok_or(format!("{condition:?} row {k}"))?;
            // The box's middle is on the weekday's middle: the weekday's ink runs from its
            // capitals' top to its baseline, give or take a pixel of overshoot.
            let weekday = at.row(k, at.weekday_x, at.row_icon_x);
            let name = p.crop(weekday).ink().ok_or("no weekday")?;
            let middle = i32::from(name.y) + i32::from(name.h) / 2;
            let (top, bottom) = (middle - i32::from(row_h) / 2, middle + i32::from(row_h) / 2);
            let (above, below) = (i32::from(ink.y), i32::from(ink.y + ink.h));
            if ink.x < row_x - at.row_icon_x
                || ink.x + ink.w > row_x - at.row_icon_x + row_w
                || above < top - 2
                || below > bottom + 2
            {
                return Err(format!(
                    "{condition:?} row {k} draws {ink:?}, its box is y {top} to {bottom}"
                ));
            }
        }
    }
    Ok(())
}

/// Today's box starts 14 px past the right edge of today's icon box. No condition's icon draws
/// in the gap, or in the first 12 px of the box.
pub fn no_icon_draws_in_today_s_box() -> Result<(), String> {
    let mut board = board();
    let at = places(&board.app);
    // Today with an icon and no numbers: its high and low are two dashes, in the box's middle.
    let place = board.app.global::<ui::WeatherPlacement>();
    let box_end = (place.get_today_icon_x() + place.get_today_icon_width()).round() as u16;
    let clear = Rect::new(box_end, 0, at.today_x + 12 - box_end, at.h);
    for condition in Condition::ALL {
        let today = Day {
            condition: Some(condition),
            high: None,
            low: None,
        };
        board.say(&home_with(Some(forecast(0, &[today], None))), on(0, 9, 41));
        let p = board.crop();
        if p.crop(Rect::new(0, 0, box_end, clear.h)).ink().is_none() {
            return Err(format!("{condition:?} has no icon"));
        }
        if let Some(ink) = p.crop(clear).ink() {
            return Err(format!(
                "{condition:?} draws {} px into {clear:?}",
                ink.right()
            ));
        }
    }
    Ok(())
}

pub fn without_a_view_the_slot_is_empty() -> Result<(), String> {
    let mut board = board();
    // A device with no state draws nothing there.
    eq(board.crop().ink(), None)?;
    // A state with no forecast leaves the slot empty.
    board.say(&home_with(None), on(0, 9, 41));
    let empty = board.crop();
    // A forecast that went away leaves nothing behind.
    board.say(&home_with(Some(summer())), on(0, 9, 41));
    eq(board.crop().ink().is_some(), true)?;
    eq(board.crop() != empty, true)?;
    board.say(&home_with(None), on(0, 9, 41));
    eq(board.crop() == empty, true)
}

/// With no reading there is no figure, and everything else is drawn as it is with one.
pub fn with_no_reading_there_is_no_figure() -> Result<(), String> {
    let sweep = sweep();
    let at = sweep.at;
    let (with, without) = (sweep.case("summer").crop(), sweep.case("no reading").crop());
    eq(with.crop(at.figure()).ink().is_some(), true)?;
    eq(without.crop(at.figure()).ink(), None)?;
    let rest = [
        Rect::new(0, 0, at.today_x, at.h),
        at.today_line(),
        Rect::new(at.weekday_x, 0, at.end - at.weekday_x, at.h),
    ];
    for part in rest {
        eq(without.crop(part), with.crop(part))?;
    }
    Ok(())
}

/// A missing high or low is drawn as a dash: in the evening case today has no high and the
/// last row no low.
pub fn a_missing_high_or_low_is_a_dash() -> Result<(), String> {
    let sweep = sweep();
    let (at, p) = (sweep.at, sweep.case("evening").crop());
    // A dash is a low, wide stroke; a number is as tall as its digits.
    let is_dash = |ink: Rect| ink.h <= 6 && ink.w >= 12;
    let ink = |part: Rect| p.crop(part).ink().ok_or(format!("nothing in {part:?}"));
    let (high, low) = (
        ink(at.row(2, at.high_x, at.slash_x))?,
        ink(at.row(2, at.low_x, at.end))?,
    );
    eq((is_dash(high), is_dash(low)), (false, true))
        .map_err(|e| format!("the last row's high {high:?} and low {low:?}: {e}"))?;
    // Today's high and low start with the dash, and end with a number.
    let line = at.today_line();
    let whole = ink(line)?;
    let first = Rect::new(line.x + whole.x, line.y, 12, line.h);
    let last = Rect::new(line.x + whole.right() - 12, line.y, 12, line.h);
    eq((ink(first)?.h <= 6, ink(last)?.h <= 6), (true, false))
        .map_err(|e| format!("today's high and low {whole:?}: {e}"))
}

/// After midnight the forecast's second day is today: the widget draws what it draws of a
/// forecast that starts on that day and has no reading, with no third row.
pub fn after_midnight_the_forecast_s_second_day_is_today() -> Result<(), String> {
    let mut late = board();
    late.say(&home_with(Some(summer())), on(1, 0, 5));
    let at = places(&late.app);
    let from_tomorrow = shown(forecast(1, &summer().days[1..], None));
    let p = late.crop();
    eq(p.crop(at.figure()).ink(), None)?;
    eq(p.crop(at.whole_row(1)).ink().is_some(), true)?;
    eq(p.crop(at.whole_row(2)).ink(), None)?;
    eq(p, from_tomorrow.crop())
}

/// The forecast of a Tuesday, whose rows are Wednesday to Friday, the last the narrowest.
fn tuesday(days: &[Day]) -> Forecast {
    forecast(5, days, Some(23))
}

/// A day the forecast lacks, or has nothing for, leaves its row blank, and the other rows are
/// drawn as they are with it.
pub fn a_day_with_nothing_leaves_its_row_blank() -> Result<(), String> {
    let days = [
        day(Condition::Sunny, 27, 16),
        day(Condition::Cloudy, 29, 17),
        day(Condition::Rainy, 21, 14),
        day(Condition::Cloudy, 5, 3),
    ];
    let mut with_a_hole = days;
    with_a_hole[2] = Day::EMPTY;
    let full = shown(tuesday(&days));
    let at = places(&full.app);
    let full = full.crop();
    // The forecast lacks the last day, and has nothing for the day before it.
    for (forecast, blank) in [(tuesday(&days[..3]), 2), (tuesday(&with_a_hole), 1)] {
        let p = shown(forecast).crop();
        for k in 0..3 {
            let row = at.whole_row(k);
            if k == blank {
                eq(p.crop(row).ink(), None)?;
            } else {
                eq(p.crop(row), full.crop(row))?;
            }
        }
        // Today is as it is with every day.
        let today = Rect::new(0, 0, at.weekday_x, at.h);
        eq(p.crop(today), full.crop(today))?;
    }
    Ok(())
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

pub fn other_hours_draw_another_hill() -> Result<(), String> {
    // The same high and low at another hour: no text changes, only the hill.
    let peak_at = |hour: usize| {
        let mut degrees = [50; 25];
        degrees[hour] = 60;
        let today = Some(Hours {
            degrees,
            sky: [0; 24],
            wind: [0; 24],
        });
        home_with(Some(Forecast { today, ..summer() }))
    };
    let mut t = Ticker::new(&peak_at(6), on(0, 9, 41));
    let top_2 = slots(t.p.next())[1];
    let sent = t.to(&peak_at(18), on(0, 9, 41));
    eq(sent.is_empty(), false)?;
    for (area, waveform) in sent {
        if !reach(top_2).holds(area.aligned(&render::E1003)) {
            return Err(format!("{area:?} is not inside {top_2:?}"));
        }
        // The foot's wash is grey.
        eq(waveform, Waveform::Gc16)?;
    }
    Ok(())
}

pub fn the_same_forecast_again_sends_nothing() -> Result<(), String> {
    let mut t = Ticker::new(&home_with(Some(summer())), on(0, 9, 41));
    eq(t.to(&home_with(Some(summer())), on(0, 9, 41)), Vec::new())
}
