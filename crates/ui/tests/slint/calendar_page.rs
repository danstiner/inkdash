//! View::CalendarPage, rendered from `calendar_page::view` through `calendar_screen::Shown`:
//! ink only where the view says, the header, the band, the hour grid and Close. No golden.

use golden::{Image, eq};
use protocol::calendar::{Calendar, DAYS_MAX, Event as Planned, Events, When};
use protocol::{ClockFormat, Date, HourFormat, Locale, TimeFormat, TimeZone, UtcSeconds};
use render::{Rect, Surface};
use slint::{ComponentHandle, Model};
use ui::calendar_page::{self, Body, Hours};
use ui::calendar_screen::{self, Shown};
use ui::{CalendarPagePlace, CalendarPageText, View};

use crate::navigation::CLOSE;
use crate::{centre, page, show, taps_of};

const MONDAY: Date = Date(20_808);
const UTC: TimeZone = TimeZone {
    offset_s: 0,
    next: None,
};

/// Where the design puts the parts, in px: `CalendarPagePlace`'s values, which
/// `the_places_are_the_designs` holds to the tokens.
const GRID_BOTTOM: u16 = 1372;
const HOURS_X: u16 = 32;
const HOURS_RIGHT: u16 = 76;
const DAYS_X: u16 = 112;
const DAY_WIDTH: u16 = 420;
const NAME_END: u16 = 1732;
const BAND_Y: u16 = 160;
const BAND_ROW: u16 = 56;

fn day_x(column: u16) -> u16 {
    DAYS_X + 436 * column
}

/// The top of hour rule `i` of `hours`; the last rule ends on the grid's bottom.
fn rule_y(hours: &Hours, i: u16) -> u16 {
    if i == hours.count() {
        GRID_BOTTOM - 2
    } else {
        GRID_BOTTOM - hours.height() + i * hours.px
    }
}

fn at(days: i64, hour: i64, minute: i64) -> UtcSeconds {
    UtcSeconds((i64::from(MONDAY.0) + days) * 86_400 + hour * 3600 + minute * 60)
}

fn timed(start: UtcSeconds, minutes: u32, title: &'static str) -> Planned<'static> {
    Planned {
        when: When::Timed {
            start,
            duration_min: minutes,
        },
        tentative: false,
        title,
    }
}

fn all_day(day: i64, days: u16, title: &'static str) -> Planned<'static> {
    Planned {
        when: When::AllDay {
            date: MONDAY.saturating_add(day),
            days,
        },
        tentative: false,
        title,
    }
}

fn tentative(event: Planned<'static>) -> Planned<'static> {
    Planned {
        tentative: true,
        ..event
    }
}

/// A calendar to show: its first day, how many days it has, its events, the locale and the
/// instant, which is 10:00 on the first day unless said.
#[derive(Clone)]
struct Spec {
    first: Date,
    days: u8,
    events: Vec<Planned<'static>>,
    locale: Option<Locale<'static>>,
    now: UtcSeconds,
}

impl Spec {
    fn new(events: Vec<Planned<'static>>) -> Spec {
        Spec {
            first: MONDAY,
            days: 4,
            events,
            locale: None,
            now: at(0, 10, 0),
        }
    }

    fn now(self, now: UtcSeconds) -> Spec {
        Spec { now, ..self }
    }

    fn days(self, days: u8) -> Spec {
        Spec { days, ..self }
    }

    fn locale(self, locale: Locale<'static>) -> Spec {
        Spec {
            locale: Some(locale),
            ..self
        }
    }
}

/// What the view said about a page, for the checks to hold the render to.
struct Said {
    hours: Hours,
    names: Vec<String>,
    covered: Vec<bool>,
    /// Each bar's columns, row and title.
    bars: Vec<((u16, u16), u16, String, bool)>,
    more: Vec<Option<String>>,
    /// Every box of every column, and the now line's px below the grid's top.
    boxes: Vec<Boxed>,
    now_y: Option<u16>,
}

/// A box the view placed.
struct Boxed {
    rect: Rect,
    past: bool,
    more: bool,
    title: String,
}

impl Said {
    fn of(page: &calendar_page::Page<'_>) -> Said {
        Said {
            hours: page.hours,
            names: page.columns.iter().map(|c| c.name.to_string()).collect(),
            covered: page.columns.iter().map(|c| c.covered).collect(),
            bars: page
                .band
                .bars()
                .map(|b| {
                    (
                        (u16::from(b.columns.0), u16::from(b.columns.1)),
                        u16::from(b.row),
                        b.title.to_string(),
                        b.tentative,
                    )
                })
                .collect(),
            more: page
                .band
                .more
                .iter()
                .map(|m| m.map(|m| m.to_string()))
                .collect(),
            boxes: (0..4)
                .flat_map(|c| {
                    let day = page.day(c);
                    let blocks = day
                        .iter()
                        .flat_map(|d| d.blocks().to_vec())
                        .collect::<Vec<_>>();
                    blocks.into_iter().map(move |b| {
                        let lane = u16::from(b.lane) * 214;
                        Boxed {
                            rect: Rect::new(
                                day_x(c as u16) + lane,
                                GRID_BOTTOM - page.hours.height() + b.top,
                                if b.half { 206 } else { DAY_WIDTH },
                                b.bottom - b.top - 4,
                            ),
                            past: b.past,
                            more: matches!(b.body, Body::More(_)),
                            title: match b.body {
                                Body::Event(e) => e.title.to_string(),
                                Body::More(m) => m.to_string(),
                            },
                        }
                    })
                })
                .collect(),
            now_y: page.now_y(),
        }
    }

    /// The now line's rows and its block's, as px of the screen, if there is a line.
    fn now_rows(&self) -> Option<(u16, u16)> {
        let top = GRID_BOTTOM - self.hours.height() + self.now_y?;
        Some((top - 6, top + 6))
    }

    /// The box of a bar across `columns` in `row`.
    fn bar_box((from, to): (u16, u16), row: u16) -> Rect {
        Rect::new(
            day_x(from),
            BAND_Y + row * BAND_ROW + 4,
            day_x(to) + DAY_WIDTH - day_x(from),
            48,
        )
    }
}

/// The page on screen and the texts that feed it.
struct Rig {
    surface: Surface,
    app: ui::App,
    shown: Shown,
}

impl Rig {
    fn new() -> Rig {
        let (surface, app) = show(View::CalendarPage);
        Rig {
            surface,
            app,
            shown: Shown::new(),
        }
    }

    /// Shows `spec` at 10:00 on Monday. Returns whether anything was kept anew, and what the
    /// view said.
    fn set(&mut self, spec: &Spec) -> (bool, Said) {
        let mut events = spec.events.clone();
        events.sort();
        events.dedup();
        let mut calendar = Calendar {
            date: spec.first,
            days: spec.days,
            event_counts: [0; DAYS_MAX],
            events: Events::from(&events[..]),
        };
        for i in 0..usize::from(spec.days) {
            calendar.event_counts[i] = calendar.day_events(i, UTC).count() as u16;
        }
        let (room, line) = calendar_screen::room_and_line(&self.app);
        let page = calendar_page::view(
            Some(&calendar),
            spec.locale.as_ref(),
            None,
            &UTC,
            spec.now,
            room,
            line,
        )
        .expect("the calendar is fresh");
        let changed = self.shown.update(Some(&page), spec.locale.as_ref());
        self.shown.apply(&self.app);
        (changed, Said::of(&page))
    }

    fn image(&self) -> Image {
        page(&self.surface)
    }
}

/// `spec` shown, what the view said and the image.
fn looked(spec: &Spec) -> Result<(Rig, Said, Image), String> {
    let mut rig = Rig::new();
    let (_, said) = rig.set(spec);
    let image = rig.image();
    Ok((rig, said, image))
}

/// The page's own bars and counts for the checks that need a busy page: a day with three
/// all-day events, a bar over two days, a tentative one, and timed events to 21:00.
fn busy() -> Spec {
    Spec::new(vec![
        all_day(0, 1, "Garden club"),
        all_day(0, 1, "Library books due"),
        all_day(0, 1, "Recycling"),
        all_day(1, 2, "Grandma visits"),
        all_day(1, 1, "Trash day"),
        tentative(all_day(2, 2, "Ski trip?")),
        timed(at(0, 8, 30), 30, "Standup"),
        timed(at(0, 10, 15), 45, "Dentist"),
        timed(at(0, 18, 30), 150, "Dinner"),
        timed(at(1, 9, 0), 60, "Design review"),
    ])
}

/// A day with an event from 00:10 to 23:50, so the grid shows all 24 hours.
fn all_hours() -> Vec<Planned<'static>> {
    vec![timed(at(0, 0, 10), 23 * 60 + 40, "Conference")]
}

fn format(hours: HourFormat) -> Locale<'static> {
    Locale {
        time: TimeFormat {
            clock: ClockFormat {
                hours,
                separator: ":",
            },
            ..Locale::FALLBACK.time
        },
        ..Locale::FALLBACK
    }
}

/// The ink of `p` inside `r` (given in screen px), relative to the screen.
fn ink_in(p: &Image, r: Rect) -> Option<Rect> {
    p.crop(r)
        .ink()
        .map(|i| Rect::new(r.x + i.x, r.y + i.y, i.w, i.h))
}

/// The bounds of the pixels of `p` darker than `below`, in `p`'s own px.
fn dark(p: &Image, below: u8) -> Option<Rect> {
    let hit = |x: u32, y: u32| p.at(x, y) < below;
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
    for y in 0..p.height {
        for x in 0..p.width {
            if hit(x, y) {
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
            }
        }
    }
    (x1 > 0).then(|| Rect::new(x0 as u16, y0 as u16, (x1 - x0) as u16, (y1 - y0) as u16))
}

/// A pixel of the faintest grey the page draws is lighter than this, and of the quieter text
/// no lighter than `QUIET`, with ink below `INK`.
const FAINT: u8 = 180;
const QUIET: u8 = 60;
const INK: u8 = 30;

pub fn the_places_are_the_designs() -> Result<(), String> {
    let (_surface, app) = show(View::CalendarPage);
    let place = app.global::<CalendarPagePlace>();
    eq(
        [0, 1, 2, 3].map(|c| place.invoke_day_x(c) as u16),
        [112, 548, 984, 1420],
    )?;
    eq(place.invoke_day_x(3) as u16 + DAY_WIDTH, 1840)?; // the right margin
    eq(
        (
            place.get_day_width() as u16,
            place.get_hours_right() as u16,
            place.get_hours_x() as u16,
            place.get_header_y() as u16,
            place.get_name_end() as u16,
            place.get_band_y() as u16,
            place.get_band_row() as u16,
            place.get_grid_bottom() as u16,
        ),
        (
            DAY_WIDTH,
            HOURS_RIGHT,
            HOURS_X,
            68,
            NAME_END,
            BAND_Y,
            BAND_ROW,
            GRID_BOTTOM,
        ),
    )?;
    eq(calendar_screen::room_and_line(&app), (1088, 44))
}

pub fn close_is_the_pages_only_control_and_is_where_page_puts_it() -> Result<(), String> {
    let (_surface, app) = show(View::CalendarPage);
    let list = ui::controls(&app);
    eq(list.len(), 1)?;
    eq(list[0].drawn, CLOSE)?;
    // The same box as the controls page's Close, its second control after Back.
    let (_surface, controls) = show(View::Controls);
    eq(ui::controls(&controls)[1], list[0])
}

pub fn a_tap_on_close_fires_it() -> Result<(), String> {
    let (surface, app) = show(View::CalendarPage);
    let taps = taps_of(&app);
    let (x, y) = centre(CLOSE);
    surface.press(x, y);
    surface.release(x, y);
    eq(taps.borrow().clone(), vec!["close".to_string()])
}

pub fn the_names_sit_in_their_columns_in_the_header() -> Result<(), String> {
    let (_rig, said, p) = looked(&busy())?;
    eq(
        said.names.clone(),
        ["Today", "Tomorrow", "Wed", "Thu"]
            .map(String::from)
            .to_vec(),
    )?;
    for c in 0..4 {
        let column = Rect::new(day_x(c), 0, DAY_WIDTH.min(NAME_END - day_x(c)), BAND_Y);
        let ink = ink_in(&p, column).ok_or("no name")?;
        // Body's box: 68 to 124, and its ink starts at the column's left edge.
        eq(
            (ink.x >= day_x(c), ink.y >= 68, ink.bottom() <= 124),
            (true, true, true),
        )?;
        eq(ink.right() <= column.right(), true)?;
        // Today's name is ink; the others are grey.
        let darkest = *p.crop(column).grey.iter().min().unwrap_or(&255);
        eq((c, darkest < INK, darkest >= QUIET), (c, c == 0, c != 0))?;
    }
    Ok(())
}

pub fn the_last_name_stops_before_closes_tap_area() -> Result<(), String> {
    let long = "Wednesday Wednesday Wednesday";
    let spec = busy().locale(Locale {
        weekdays: [long; 7],
        ..Locale::FALLBACK
    });
    let (_rig, _, p) = looked(&spec)?;
    let (_surface, app) = show(View::CalendarPage);
    let tap = ui::controls(&app)[0].tap;
    eq(tap.x - 16, NAME_END)?;
    // Every column's name is cut with an ellipsis inside its box; the last stops 16 px before
    // Close's tap area, which begins where the box's left side reaches.
    for (c, end) in [(2, day_x(2) + DAY_WIDTH), (3, NAME_END)] {
        let ink =
            ink_in(&p, Rect::new(day_x(c), 32, 436.min(tap.x - day_x(c)), 128)).ok_or("no name")?;
        eq(ink.right() <= end, true)?;
        // It is cut, not dropped: it fills most of the room.
        eq(ink.right() + 80 > end, true)?;
    }
    Ok(())
}

pub fn the_hour_rules_are_exact_faint_grey_rows() -> Result<(), String> {
    let (_rig, said, p) = looked(&busy())?;
    let hours = said.hours;
    eq((hours.first, hours.end, hours.px), (8, 21, 80))?;
    let grid = Rect::new(
        0,
        GRID_BOTTOM - hours.height() - 4,
        1872,
        hours.height() + 4 + 8,
    );
    // The last column has no event, so its rows are rules and nothing else.
    let rules = Rect::new(day_x(3), 0, DAY_WIDTH, 1404);
    let rule = p.at(u32::from(rules.x), u32::from(rule_y(&hours, 0)));
    eq((rule < 255, rule > FAINT), (true, true))?;
    let mut rows = Vec::new();
    for y in grid.y..grid.bottom() {
        // A row is a rule when its whole span is the rule's grey, and has nothing at all
        // otherwise outside the labels' column.
        let row = p.crop(Rect::new(rules.x, y, rules.w, 1));
        if row.grey.iter().all(|&g| g == rule) {
            rows.push(y);
        } else {
            eq((y, row.ink()), (y, None))?;
        }
    }
    let expected: Vec<u16> = (0..=hours.count())
        .flat_map(|i| [rule_y(&hours, i), rule_y(&hours, i) + 1])
        .collect();
    eq(rows, expected)
}

pub fn the_grid_ends_on_the_bottom_margin_for_every_hour_count() -> Result<(), String> {
    // Hours from 8 to 20 up to the whole day, a count at a time.
    for end in 20..=24u32 {
        for first in (0..=8u32).rev() {
            let mut events = vec![];
            if first < 8 {
                events.push(timed(at(0, first as i64, 0), 30, "Early"));
            }
            if end > 20 {
                events.push(timed(at(0, end as i64 - 1, 0), 30, "Late"));
            }
            let (_rig, said, p) = looked(&Spec::new(events))?;
            let hours = said.hours;
            eq((u32::from(hours.first), u32::from(hours.end)), (first, end))?;
            eq(hours.px % 4, 0)?;
            eq(hours.px >= 44, true)?;
            // The last rule ends on the bottom margin and nothing is drawn below it.
            let ink = ink_in(&p, Rect::new(0, 200, 1872, 1204)).ok_or("nothing")?;
            eq(ink.bottom(), GRID_BOTTOM)?;
            eq(p.crop(Rect::new(0, GRID_BOTTOM, 1872, 32)).ink(), None)?;
            // Its first rule is `count * px` above it.
            eq(
                ink_in(&p, Rect::new(DAYS_X, rule_y(&hours, 0), 1728, 2)).map(|r| (r.y, r.w)),
                Some((rule_y(&hours, 0), 1728)),
            )?;
        }
    }
    Ok(())
}

/// Hour labels: each is the ink in its column at its rule, a pitch tall and centred on it.
fn label_ink(p: &Image, hours: &Hours, i: u16) -> Option<Rect> {
    let centre = rule_y(hours, i) + 1;
    let top = centre.saturating_sub(hours.px / 2);
    ink_in(p, Rect::new(HOURS_X, top, 48, hours.px))
}

pub fn an_hour_label_is_centred_on_its_rule_in_its_column() -> Result<(), String> {
    let (_rig, said, p) = looked(&busy())?;
    let hours = said.hours;
    for i in 0..hours.count() {
        let ink = label_ink(&p, &hours, i).ok_or("no label")?;
        // Grey, not ink.
        let darkest = *p
            .crop(Rect::new(HOURS_X, 0, 48, 1404))
            .grey
            .iter()
            .min()
            .unwrap_or(&255);
        eq(darkest >= QUIET, true)?;
        let mid = i32::from(ink.y) + i32::from(ink.h) / 2;
        let rule = i32::from(rule_y(&hours, i)) + 1;
        eq((i, (mid - rule).abs() <= 3), (i, true))?;
        // Right-aligned at 76, to a side bearing.
        eq(
            (
                i,
                ink.right() <= HOURS_RIGHT,
                ink.right() + 8 >= HOURS_RIGHT,
            ),
            (i, true, true),
        )?;
        eq((i, ink.x >= HOURS_X), (i, true))?;
    }
    // The end rule has none.
    eq(
        ink_in(
            &p,
            Rect::new(HOURS_X, rule_y(&hours, hours.count()) - 2, 48, 8),
        ),
        None,
    )
}

pub fn the_hour_labels_fit_for_every_hour_format() -> Result<(), String> {
    for format in HourFormat::ALL.map(format) {
        let spec = Spec::new(all_hours()).locale(format);
        let (_rig, said, p) = looked(&spec)?;
        let hours = said.hours;
        eq((hours.first, hours.end, hours.px), (0, 24, 44))?;
        for i in 0..hours.count() {
            let ink = label_ink(&p, &hours, i).ok_or("no label")?;
            // Two digits fit the column, and are not run into by the next label.
            eq(
                (
                    format.time.clock.hours,
                    i,
                    ink.x >= HOURS_X,
                    ink.right() <= HOURS_RIGHT,
                ),
                (format.time.clock.hours, i, true, true),
            )?;
            let mid = i32::from(ink.y) + i32::from(ink.h) / 2;
            eq(
                (i, (mid - i32::from(rule_y(&hours, i)) - 1).abs() <= 3),
                (i, true),
            )?;
        }
    }
    Ok(())
}

/// The hour labels in the model the page reads.
fn labels(rig: &Rig) -> Vec<String> {
    let model = rig.app.global::<CalendarPageText>().get_hours();
    model.iter().map(|s| s.to_string()).collect()
}

pub fn the_hour_labels_follow_the_locale_s_format_and_digits() -> Result<(), String> {
    let hours = |kind: HourFormat| -> Result<Vec<String>, String> {
        let mut rig = Rig::new();
        rig.set(&Spec::new(vec![]).locale(format(kind)));
        Ok(labels(&rig))
    };
    let twelve: Vec<_> = [
        "8", "9", "10", "11", "12", "1", "2", "3", "4", "5", "6", "7",
    ]
    .map(String::from)
    .to_vec();
    eq(hours(HourFormat::h)?, twelve)?;
    eq(
        hours(HourFormat::HH)?[..2].to_vec(),
        vec!["08".to_string(), "09".to_string()],
    )?;
    eq(hours(HourFormat::hh)?[5].clone(), "01".to_string())?;
    // The locale's own digits, a letter each here, write the labels too.
    let digits = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j"];
    let mut rig = Rig::new();
    rig.set(&Spec::new(vec![]).locale(Locale {
        digits: Some(digits),
        ..format(HourFormat::HH)
    }));
    eq(
        labels(&rig)[..4].to_vec(),
        ["ai", "aj", "ba", "bb"].map(String::from).to_vec(),
    )
}

pub fn the_band_draws_each_bar_in_its_box() -> Result<(), String> {
    let (_rig, said, p) = looked(&busy())?;
    eq(said.bars.len(), 4)?;
    for (columns, row, title, _) in &said.bars {
        let b = Said::bar_box(*columns, *row);
        let bar = p.crop(b);
        // A filled box, no outline: one grey at its corners and edges, paper just outside, and
        // the title inside it, darker.
        let ground = bar.at(0, 0);
        eq((title, ground < 255, ground > FAINT), (title, true, true))?;
        let at = |x: u16, y: u16| bar.at(x.into(), y.into());
        eq(
            (
                title,
                at(b.w - 1, 0),
                at(0, b.h - 1),
                at(b.w - 1, b.h - 1),
                at(b.w / 2, 0),
            ),
            (title, ground, ground, ground, ground),
        )?;
        eq(p.at(u32::from(b.x) - 1, u32::from(b.y) + 20), 255)?;
        eq(p.at(u32::from(b.right()), u32::from(b.y) + 20), 255)?;
        let inside = dark(&bar, ground).ok_or("no title")?;
        eq(
            (title, inside.x >= 10, inside.right() + 10 <= b.w),
            (title, true, true),
        )?;
    }
    // A bar across two days is one box across both.
    eq(said.bars.iter().any(|b| b.0 == (1, 2)), true)
}

pub fn a_long_title_stays_inside_its_bar() -> Result<(), String> {
    let long = "Annual general meeting of the neighbourhood garden allotment society";
    let (_rig, said, p) = looked(&Spec::new(vec![all_day(0, 1, long)]))?;
    let b = Said::bar_box(said.bars[0].0, said.bars[0].1);
    let inside = dark(&p.crop(b), 128).ok_or("no title")?;
    // Elided: it fills the box to the text's inset on the right, 12 px, and not past it.
    eq(
        (inside.right() <= b.w - 8, inside.right() + 40 > b.w),
        (true, true),
    )
}

pub fn a_tentative_bar_has_a_ring_before_its_title() -> Result<(), String> {
    let (_rig, said, p) = looked(&Spec::new(vec![
        tentative(all_day(0, 1, "Ski trip?")),
        all_day(1, 1, "Ski trip?"),
    ]))?;
    eq(
        said.bars.iter().map(|b| b.3).collect::<Vec<_>>(),
        vec![true, false],
    )?;
    let b = Said::bar_box((0, 0), 0);
    // A ring: ink all round its 22 px, and the bar's grey in the middle.
    let ring = p.crop(Rect::new(b.x + 12, b.y + 12, 24, 24));
    let ink = dark(&ring, 128).ok_or("no ring")?;
    eq((ink.w, ink.h), (22, 22))?;
    eq(ring.at(12, 12) > FAINT, true)?;
    // The title follows it, 32 px later than a plain bar's: the 24 px mark and 8 px.
    let end = |b: Rect| dark(&p.crop(b), 128).map(|i| i32::from(i.right()));
    let plain = Said::bar_box((1, 1), 0);
    eq(end(b).zip(end(plain)).map(|(a, b)| a - b), Some(32))
}

pub fn a_day_with_more_events_shows_its_count_in_the_second_row() -> Result<(), String> {
    let (rig, said, p) = looked(&busy())?;
    let counts: Vec<_> = said.more.iter().map(|m| m.as_deref()).collect();
    eq(counts[0], Some("+2 more"))?;
    let model = rig.app.global::<CalendarPageText>().get_more();
    eq(
        model.row_data(0).map(|s| s.to_string()),
        Some("+2 more".to_string()),
    )?;
    for (c, more) in said.more.iter().enumerate() {
        let row = Rect::new(day_x(c as u16), BAND_Y + BAND_ROW, DAY_WIDTH, BAND_ROW);
        let ink = ink_in(&p, row);
        if more.is_some() && c == 0 {
            let ink = ink.ok_or("no count")?;
            // Inset like a bar's text, in the second row.
            eq(
                (ink.x >= row.x + 12, ink.right() <= row.right() - 12),
                (true, true),
            )?;
        }
    }
    Ok(())
}

pub fn a_day_the_calendar_does_not_have_keeps_its_name_and_shows_cloud_off() -> Result<(), String> {
    let spec = Spec::new(vec![
        all_day(2, 1, "Trash day"),
        timed(at(2, 9, 0), 60, "Walk"),
    ])
    .days(3);
    let (_rig, said, p) = looked(&spec)?;
    eq(said.covered.clone(), vec![true, true, true, false])?;
    // The name stays.
    eq(
        ink_in(&p, Rect::new(day_x(3), 32, 300, 128)).is_some(),
        true,
    )?;
    // The mark is in the band's first row, centred in the column, 56 px.
    let mark = Rect::new(day_x(3) + 182, BAND_Y, 56, 56);
    let ink = ink_in(&p, Rect::new(day_x(3), BAND_Y, DAY_WIDTH, 112)).ok_or("no cloud-off")?;
    eq(mark.holds(ink), true)?;
    // Nothing else of that day: no rule runs across it, and the rules stop at the third day.
    let hours = said.hours;
    for i in 0..=hours.count() {
        let rule = ink_in(&p, Rect::new(DAYS_X, rule_y(&hours, i), 1728, 2)).ok_or("no rule")?;
        eq((i, rule.x, rule.right()), (i, 112, day_x(2) + DAY_WIDTH))?;
    }
    eq(ink_in(&p, Rect::new(day_x(3), 272, DAY_WIDTH, 1100)), None)
}

pub fn data_dated_ahead_starts_its_rules_at_the_first_day_it_has() -> Result<(), String> {
    let mut spec = Spec::new(vec![]);
    spec.first = MONDAY.saturating_add(1);
    let (_rig, said, p) = looked(&spec)?;
    eq(said.covered.clone(), vec![false, true, true, true])?;
    let rule = ink_in(&p, Rect::new(DAYS_X, rule_y(&said.hours, 0), 1728, 2)).ok_or("no rule")?;
    eq((rule.x, rule.right()), (day_x(1), 1840))?;
    // The first column keeps its name and shows the mark.
    eq(
        ink_in(&p, Rect::new(day_x(0), BAND_Y, DAY_WIDTH, 56)).is_some(),
        true,
    )
}

pub fn no_calendar_draws_only_close() -> Result<(), String> {
    let mut rig = Rig::new();
    rig.set(&busy());
    eq(rig.shown.update(None, None), true)?;
    rig.shown.apply(&rig.app);
    let p = rig.image();
    let ink = p.ink().ok_or("no Close")?;
    eq(CLOSE.holds(ink), true)?;
    eq(labels(&rig), Vec::<String>::new())
}

pub fn the_band_has_two_rows_whether_or_not_it_is_used() -> Result<(), String> {
    let plain = Spec::new(vec![timed(at(0, 9, 0), 60, "Walk")]);
    let mut busy = busy();
    busy.events
        .retain(|e| matches!(e.when, When::AllDay { .. }));
    busy.events.push(timed(at(0, 9, 0), 60, "Walk"));
    let (_, a, p) = looked(&plain)?;
    let (_, b, q) = looked(&busy)?;
    eq((a.hours.first, a.hours.end), (b.hours.first, b.hours.end))?;
    // The grid starts under the band and is the same either way.
    let below = Rect::new(0, 272, 1872, 1132);
    eq(p.crop(below) == q.crop(below), true)?;
    eq(ink_in(&p, Rect::new(0, BAND_Y, 1872, 112)), None)
}

pub fn ink_is_only_where_the_view_says() -> Result<(), String> {
    let (_rig, said, p) = looked(&busy())?;
    let hours = said.hours;
    let mut allowed = vec![CLOSE];
    for c in 0..4 {
        allowed.push(Rect::new(
            day_x(c),
            68,
            DAY_WIDTH.min(NAME_END - day_x(c)),
            56,
        ));
        if said.more[c as usize].is_some() {
            allowed.push(Rect::new(
                day_x(c) + 12,
                BAND_Y + BAND_ROW,
                DAY_WIDTH - 24,
                BAND_ROW,
            ));
        }
    }
    for (columns, row, ..) in &said.bars {
        allowed.push(Said::bar_box(*columns, *row));
    }
    for i in 0..=hours.count() {
        allowed.push(Rect::new(DAYS_X, rule_y(&hours, i), 1728, 2));
    }
    allowed.extend(said.boxes.iter().map(|b| b.rect));
    if let Some((top, bottom)) = said.now_rows() {
        allowed.push(Rect::new(84, top, 448, bottom - top));
    }
    for i in 0..hours.count() {
        let top = rule_y(&hours, i) + 1 - 28;
        allowed.push(Rect::new(HOURS_X, top, HOURS_RIGHT - HOURS_X, 56));
    }
    for y in 0..p.height {
        for x in 0..p.width {
            if p.at(x, y) < 255 {
                let (x, y) = (x as u16, y as u16);
                if !allowed.iter().any(|r| r.contains(x, y)) {
                    return Err(format!(
                        "ink at ({x}, {y}) outside the places the view says"
                    ));
                }
            }
        }
    }
    // Margins: nothing inside 32 px of the screen's edge.
    let ink = p.ink().ok_or("blank")?;
    eq(
        (
            ink.x >= 32,
            ink.y >= 32,
            ink.right() <= 1840,
            ink.bottom() <= GRID_BOTTOM,
        ),
        (true, true, true, true),
    )
}

pub fn a_look_that_changes_nothing_changes_nothing() -> Result<(), String> {
    let mut rig = Rig::new();
    let spec = busy();
    eq(rig.set(&spec).0, true)?;
    let first = rig.image();
    // The same page again: nothing is kept anew, and the picture is the same.
    eq(rig.set(&spec).0, false)?;
    eq(rig.image() == first, true)?;
    eq(rig.image() == first, true)
}

pub fn a_new_day_name_changes_only_its_header() -> Result<(), String> {
    let mut rig = Rig::new();
    rig.set(&busy());
    let before = rig.image();
    let spec = busy().locale(Locale {
        weekdays: ["Lun", "Mar", "Mer", "Jeu", "Ven", "Sam", "Dim"],
        ..Locale::FALLBACK
    });
    eq(rig.set(&spec).0, true)?;
    let changed = rig.image().changed_from(&before).ok_or("nothing changed")?;
    // Wed and Thu became Mer and Jeu: the third and fourth names, nothing else.
    eq(
        Rect::new(day_x(2), 56, 1732 - day_x(2), 80).holds(changed),
        true,
    )
}

/// A day of every kind of box, at 10:00: two side by side, a third at the same time, one that
/// has ended, a short one, and a cut at midnight each way, with a ring on a tentative one.
fn lanes() -> Spec {
    Spec::new(vec![
        timed(at(0, 8, 30), 30, "Standup"),
        timed(at(0, 9, 0), 5, "Check-in"),
        timed(at(0, 10, 15), 45, "Dentist"),
        timed(at(0, 10, 15), 30, "Swim lesson"),
        timed(at(0, 10, 20), 30, "A third at once"),
        tentative(timed(at(0, 14, 30), 60, "Coffee with Jo")),
        timed(at(0, 16, 30), 150, "A long afternoon of the garden club"),
        timed(at(0, 22, 0), 750, "Night shift"),
        timed(at(1, 9, 0), 60, "Design review"),
        timed(at(1, 11, 0), 60, "Interview"),
        timed(at(1, 11, 0), 60, "Team sync"),
        timed(at(1, 11, 15), 30, "Call with Ines"),
    ])
}

/// The first pixel of `p` in `r` darker than 200 (the faint greys and the box fill are lighter)
/// outside the rows `skip`, or `None`.
fn dark_in(p: &Image, r: Rect, skip: Option<(u16, u16)>) -> Option<(u16, u16)> {
    (r.y..r.bottom())
        .filter(|y| skip.is_none_or(|(a, b)| *y < a || *y >= b))
        .flat_map(|y| (r.x..r.right()).map(move |x| (x, y)))
        .find(|&(x, y)| p.at(u32::from(x), u32::from(y)) < 200)
}

pub fn a_box_s_ink_stays_inside_its_lane() -> Result<(), String> {
    let (_rig, said, p) = looked(&lanes())?;
    // Two lanes in the first column, the third event at once counted, the day's cut ends.
    eq(said.boxes.iter().any(|b| b.more), true)?;
    eq(said.boxes.len(), 11)?;
    let skip = said.now_rows();
    for b in &said.boxes {
        let r = b.rect;
        let at = |x: u16, y: u16| p.at(u32::from(x), u32::from(y));
        // A box's own ink is inside it: nothing dark in a margin round it, 8 px at the sides
        // (the lane gap) and 4 px above and below.
        let margins = [
            Rect::new(r.x - 8, r.y - 4, 8, r.h + 8),
            Rect::new(r.right(), r.y - 4, 8, r.h + 8),
            Rect::new(r.x, r.y - 4, r.w, 4),
            Rect::new(r.x, r.bottom(), r.w, 4),
        ];
        for m in margins {
            eq((&b.title, dark_in(&p, m, skip)), (&b.title, None))?;
        }
        // The title, after the bar, stops short of the right edge by its inset.
        if !b.more {
            let ink =
                dark(&p.crop(Rect::new(r.x + 3, r.y, r.w - 3, r.h)), 200).ok_or("no title")?;
            eq((&b.title, ink.right() + 8 <= r.w - 3), (&b.title, true))?;
            eq((&b.title, ink.bottom() <= r.h), (&b.title, true))?;
            // The bar: 3 px wide down the whole left side.
            let tone = at(r.x, r.y);
            eq((&b.title, tone == 0 || tone == 102), (&b.title, true))?;
            for y in r.y..r.bottom() {
                eq(
                    (&b.title, (0..3).map(|d| at(r.x + d, y)).collect::<Vec<_>>()),
                    (&b.title, vec![tone; 3]),
                )?;
            }
            eq(
                (
                    &b.title,
                    at(r.x + 3, r.y + 1),
                    at(r.right() - 1, r.bottom() - 1),
                ),
                (&b.title, 238, 238),
            )?;
        }
    }
    Ok(())
}

pub fn a_box_wraps_its_title_only_when_it_is_tall_enough() -> Result<(), String> {
    let (_rig, said, p) = looked(&lanes())?;
    let long = said
        .boxes
        .iter()
        .find(|b| b.title.starts_with("A long afternoon"))
        .ok_or("no long box")?;
    let short = said
        .boxes
        .iter()
        .find(|b| b.title == "Dentist")
        .ok_or("no short box")?;
    // A tall box has two lines of ink; a short one has one.
    let lines = |b: &Boxed| {
        let ink = dark(
            &p.crop(Rect::new(b.rect.x + 12, b.rect.y, b.rect.w - 12, b.rect.h)),
            128,
        );
        ink.map(|i| i.h)
    };
    eq(long.rect.h >= 100, true)?;
    eq(lines(long).is_some_and(|h| h > 48), true)?;
    eq(lines(short).is_some_and(|h| h <= 48), true)
}

pub fn the_marks_are_before_the_title() -> Result<(), String> {
    let (_rig, said, p) = looked(&lanes())?;
    let mark = |title: &str| -> Result<Rect, String> {
        let b = said
            .boxes
            .iter()
            .find(|b| b.title == title)
            .ok_or("no box")?;
        // The first 24 px after the bar and its inset.
        let first = p.crop(Rect::new(b.rect.x + 15, b.rect.y, 24, b.rect.h));
        dark(&first, 128).ok_or_else(|| "no mark".into())
    };
    for title in ["Coffee with Jo", "Night shift"] {
        let m = mark(title)?;
        eq((title, m.w <= 24, m.h <= 24), (title, true, true))?;
    }
    // A plain event has no mark: its title starts at the inset.
    let plain = said
        .boxes
        .iter()
        .find(|b| b.title == "Dentist")
        .ok_or("no box")?;
    let r = Rect::new(
        plain.rect.x + 3,
        plain.rect.y,
        plain.rect.w - 3,
        plain.rect.h,
    );
    let ink = dark(&p.crop(r), 128).ok_or("no title")?;
    eq(ink.x >= 12, true)
}

pub fn a_past_event_s_bar_and_title_are_grey() -> Result<(), String> {
    let (_rig, said, p) = looked(&lanes())?;
    let past: Vec<_> = said.boxes.iter().filter(|b| b.past).collect();
    let titles: Vec<_> = past.iter().map(|b| b.title.as_str()).collect();
    eq(titles, vec!["Standup", "Check-in"])?;
    for b in &past {
        let ink = p.crop(b.rect);
        // Nothing in it is darker than the quiet grey, the bar is that grey, and the title
        // reaches it.
        let darkest = *ink.grey.iter().min().ok_or("empty")?;
        eq((&b.title, darkest), (&b.title, 102))?;
        eq((&b.title, ink.at(1, 5)), (&b.title, 102))?;
    }
    // A box that has not ended has ink black.
    for b in said.boxes.iter().filter(|b| !b.past && !b.more) {
        eq(
            (&b.title, p.crop(b.rect).grey.iter().min().copied()),
            (&b.title, Some(0)),
        )?;
    }
    Ok(())
}

/// What moving the page from one instant to the next changed on screen.
struct Moved {
    rect: Rect,
    /// The before and after of each pixel that changed.
    pixels: Vec<(u8, u8)>,
    before: Said,
    after: Said,
}

impl Moved {
    fn black_and_white(&self) -> bool {
        (self.pixels.iter()).all(|(a, b)| [0, 255].contains(a) && [0, 255].contains(b))
    }
}

/// `spec` shown at `from`, then at `to`.
fn moved(spec: &Spec, from: UtcSeconds, to: UtcSeconds) -> Result<Moved, String> {
    let mut rig = Rig::new();
    let (_, before_said) = rig.set(&Spec {
        now: from,
        ..spec.clone()
    });
    let before = rig.image();
    let (changed, after_said) = rig.set(&Spec {
        now: to,
        ..spec.clone()
    });
    eq(changed, true)?;
    let after = rig.image();
    let rect = after.changed_from(&before).ok_or("nothing moved")?;
    let mut pixels = Vec::new();
    for y in rect.y..rect.bottom() {
        for x in rect.x..rect.right() {
            let pair = (before.at(x.into(), y.into()), after.at(x.into(), y.into()));
            if pair.0 != pair.1 {
                pixels.push(pair);
            }
        }
    }
    Ok(Moved {
        rect,
        pixels,
        before: before_said,
        after: after_said,
    })
}

pub fn a_moved_now_line_changes_only_black_and_white_pixels_in_its_strip() -> Result<(), String> {
    // Between the hours' rules, so no grey rule is covered or uncovered.
    let (from, to) = (at(0, 10, 20), at(0, 10, 25));
    for spec in [lanes(), Spec::new(vec![timed(at(0, 14, 0), 60, "Later")])] {
        let m = moved(&spec, from, to)?;
        let rows = |s: &Said| s.now_rows().ok_or("no line");
        let (y0, y1) = (rows(&m.before)?, rows(&m.after)?);
        eq(y0 != y1, true)?;
        // The strip: the block's x to the line's end, and the rows of the two positions.
        let top = y0.0.min(y1.0);
        let strip = Rect::new(84, top, 448, y0.1.max(y1.1) - top);
        eq((m.rect, strip.holds(m.rect)), (m.rect, true))?;
        eq(m.pixels.is_empty(), false)?;
        eq(m.black_and_white(), true)?;
    }
    Ok(())
}

pub fn a_line_under_a_box_moves_only_its_block() -> Result<(), String> {
    // A box covers the line from 10:15 to 10:45: only the block in the strip changes.
    let spec = Spec::new(vec![timed(at(0, 10, 15), 30, "Dentist")]);
    let m = moved(&spec, at(0, 10, 20), at(0, 10, 25))?;
    eq((m.rect.x >= 84, m.rect.right() <= 108), (true, true))?;
    eq(m.black_and_white(), true)
}

pub fn a_look_at_the_same_events_a_minute_later_changes_nothing() -> Result<(), String> {
    let mut rig = Rig::new();
    let spec = lanes();
    rig.set(&spec);
    let first = rig.image();
    let (changed, _) = rig.set(&spec.now(at(0, 10, 1)));
    eq(changed, false)?;
    eq(rig.image() == first, true)
}
