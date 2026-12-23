//! View::CalendarPage, rendered from `calendar_page::view` through `calendar_screen::Shown`:
//! ink only where the view says, the header, the band, the hour grid and Close. No golden.

use golden::{Image, eq};
use protocol::calendar::{Event as Planned, When};
use protocol::{ClockFormat, Date, HourFormat, Locale, TimeFormat, TimeZone, UtcSeconds};
use render::{Rect, Surface};
use slint::{ComponentHandle, Model};
use ui::calendar_page::{self, Body, Hours, Page};
use ui::calendar_screen::{self, Shown};
use ui::{CalendarPageText, View};

use crate::calendar::{calendar, kept, tentative};
use crate::navigation::CLOSE;
use crate::{ink_in, page, show};

const MONDAY: Date = Date(20_808);
const UTC: TimeZone = TimeZone {
    offset_s: 0,
    next: None,
};

/// Where the design puts the parts, in px: `CalendarPagePlace`'s values.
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
}

/// A box the view placed.
struct Boxed {
    rect: Rect,
    past: bool,
    more: bool,
    title: String,
}

/// Every box of every column of `page`.
fn boxes(page: &Page<'_>) -> Vec<Boxed> {
    let boxed = |c: usize| {
        let blocks = page.day(c).into_iter().flat_map(|d| d.blocks().to_vec());
        blocks.map(move |b| Boxed {
            rect: Rect::new(
                day_x(c as u16) + u16::from(b.lane) * 214,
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
        })
    };
    (0..4).flat_map(boxed).collect()
}

fn boxed<'a>(boxes: &'a [Boxed], title: &str) -> Result<&'a Boxed, String> {
    let found = boxes.iter().find(|b| b.title == title);
    found.ok_or_else(|| format!("no box {title}"))
}

/// The now line's rows and its block's, as px of the screen, if there is a line.
fn now_rows(page: &Page<'_>) -> Option<(u16, u16)> {
    let top = GRID_BOTTOM - page.hours.height() + page.now_y()?;
    Some((top - 6, top + 6))
}

/// The box of a bar across `columns` in `row`.
fn bar_box((from, to): (u8, u8), row: u8) -> Rect {
    let (from, to, row) = (u16::from(from), u16::from(to), u16::from(row));
    Rect::new(
        day_x(from),
        BAND_Y + row * BAND_ROW + 4,
        day_x(to) + DAY_WIDTH - day_x(from),
        48,
    )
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

    /// Shows `spec` at its instant. Returns whether anything was kept anew, and the page,
    /// for the checks to hold the render to.
    fn set(&mut self, spec: &Spec) -> (bool, Page<'static>) {
        let mut events = spec.events.clone();
        events.sort();
        events.dedup();
        let calendar = calendar(spec.days, spec.first.0, kept(events));
        let locale = spec.locale.map(|l| &*Box::leak(Box::new(l)));
        let (room, line) = calendar_screen::room_and_line(&self.app);
        let page = calendar_page::view(Some(&calendar), locale, None, &UTC, spec.now, room, line)
            .expect("the calendar is fresh");
        let changed = self.shown.update(&page, locale);
        self.shown.apply(&self.app);
        (changed, page)
    }

    fn image(&self) -> Image {
        page(&self.surface)
    }
}

/// `spec` shown: the page and the image.
fn looked(spec: &Spec) -> (Page<'static>, Image) {
    let mut rig = Rig::new();
    let (_, page) = rig.set(spec);
    (page, rig.image())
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

/// A pixel of the faintest grey the page draws is lighter than this, and of the quieter text
/// no lighter than `QUIET`, with ink below `INK`.
const FAINT: u8 = 180;
const QUIET: u8 = 60;
const INK: u8 = 30;

pub fn close_is_the_pages_only_control_and_is_where_page_puts_it() -> Result<(), String> {
    let (_surface, app) = show(View::CalendarPage);
    let list = ui::controls(&app);
    eq(list.len(), 1)?;
    eq(list[0].drawn, CLOSE)?;
    // The same box as the controls page's Close, its second control after Back.
    let (_surface, controls) = show(View::Controls);
    eq(ui::controls(&controls)[1], list[0])
}

pub fn the_names_sit_in_their_columns_in_the_header() -> Result<(), String> {
    let (page, p) = looked(&busy());
    eq(
        page.columns.map(|c| c.name),
        ["Today", "Tomorrow", "Wed", "Thu"],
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
    let mut rig = Rig::new();
    rig.set(&Spec {
        locale: Some(Locale {
            weekdays: [long; 7],
            ..Locale::FALLBACK
        }),
        ..busy()
    });
    let p = rig.image();
    let tap = ui::controls(&rig.app)[0].tap;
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
    // Thirteen hours and all 24: the grid's bottom is fixed and its top follows the count.
    for (spec, want) in [(busy(), (8, 21, 80)), (Spec::new(all_hours()), (0, 24, 44))] {
        let (page, p) = looked(&spec);
        let hours = page.hours;
        eq((hours.first, hours.end, hours.px), want)?;
        // The last column has no event, so its rows are rules and nothing else.
        let rule = p.at(u32::from(day_x(3)), u32::from(rule_y(&hours, 0)));
        eq((rule < 255, rule > FAINT), (true, true))?;
        // From above the first rule to the screen's bottom.
        let top = GRID_BOTTOM - hours.height() - 4;
        let mut rows = Vec::new();
        for y in top..1404 {
            // A row is a rule when its whole span is the rule's grey, and has nothing at all
            // otherwise.
            let row = p.crop(Rect::new(day_x(3), y, DAY_WIDTH, 1));
            if row.grey.iter().all(|&g| g == rule) {
                rows.push(y);
            } else {
                eq((y, row.ink()), (y, None))?;
            }
        }
        let expected: Vec<u16> = (0..=hours.count())
            .flat_map(|i| [rule_y(&hours, i), rule_y(&hours, i) + 1])
            .collect();
        eq(rows, expected)?;
    }
    Ok(())
}

/// Hour labels: each is the ink in its column at its rule, a pitch tall and centred on it.
fn label_ink(p: &Image, hours: &Hours, i: u16) -> Option<Rect> {
    let centre = rule_y(hours, i) + 1;
    let top = centre.saturating_sub(hours.px / 2);
    ink_in(p, Rect::new(HOURS_X, top, 48, hours.px))
}

pub fn an_hour_label_is_centred_on_its_rule_in_its_column_for_every_hour_format()
-> Result<(), String> {
    let mut rig = Rig::new();
    for format in HourFormat::ALL.map(format) {
        // All 24 hours, at the least an hour is given.
        let (_, page) = rig.set(&Spec {
            locale: Some(format),
            ..Spec::new(all_hours())
        });
        let p = rig.image();
        let hours = page.hours;
        let kind = format.time.clock.hours;
        // Grey, not ink.
        let column = p.crop(Rect::new(HOURS_X, 0, 48, 1404));
        eq(*column.grey.iter().min().unwrap_or(&255) >= QUIET, true)?;
        for i in 0..hours.count() {
            let ink = label_ink(&p, &hours, i).ok_or("no label")?;
            let mid = i32::from(ink.y) + i32::from(ink.h) / 2;
            let rule = i32::from(rule_y(&hours, i)) + 1;
            eq((kind, i, (mid - rule).abs() <= 3), (kind, i, true))?;
            // Two digits fit the column, right-aligned at 76 to a side bearing.
            eq(
                (
                    kind,
                    i,
                    ink.x >= HOURS_X,
                    ink.right() <= HOURS_RIGHT,
                    ink.right() + 8 >= HOURS_RIGHT,
                ),
                (kind, i, true, true, true),
            )?;
        }
        // The end rule has none.
        let end = Rect::new(HOURS_X, rule_y(&hours, hours.count()) - 2, 48, 8);
        eq(ink_in(&p, end), None)?;
    }
    Ok(())
}

pub fn the_hour_labels_follow_the_locale_s_format_and_digits() -> Result<(), String> {
    // The labels in the model the page reads, for an empty calendar: 8 to 19.
    let hours = |locale: Locale<'static>| {
        let mut rig = Rig::new();
        rig.set(&Spec {
            locale: Some(locale),
            ..Spec::new(vec![])
        });
        let model = rig.app.global::<CalendarPageText>().get_hours();
        model.iter().map(String::from).collect::<Vec<_>>().join(" ")
    };
    eq(
        hours(format(HourFormat::h)).as_str(),
        "8 9 10 11 12 1 2 3 4 5 6 7",
    )?;
    eq(
        hours(format(HourFormat::HH)).as_str(),
        "08 09 10 11 12 13 14 15 16 17 18 19",
    )?;
    // The locale's own digits, a letter each here, write the labels too.
    let digits = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j"];
    let lettered = hours(Locale {
        digits: Some(digits),
        ..format(HourFormat::HH)
    });
    eq(lettered.as_str(), "ai aj ba bb bc bd be bf bg bh bi bj")
}

pub fn the_band_draws_each_bar_in_its_box() -> Result<(), String> {
    let (page, p) = looked(&busy());
    let bars: Vec<_> = page.band.bars().collect();
    eq(bars.len(), 4)?;
    for bar in &bars {
        let title = bar.title;
        let b = bar_box(bar.columns, bar.row);
        let image = p.crop(b);
        // A filled box, no outline: one grey at its corners and edges, paper just outside, and
        // the title inside it, darker.
        let ground = image.at(0, 0);
        eq((title, ground < 255, ground > FAINT), (title, true, true))?;
        let at = |x: u16, y: u16| image.at(x.into(), y.into());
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
        let inside = image.darker(ground).ok_or("no title")?;
        eq(
            (title, inside.x >= 10, inside.right() + 10 <= b.w),
            (title, true, true),
        )?;
    }
    // A bar across two days is one box across both.
    eq(bars.iter().any(|b| b.columns == (1, 2)), true)
}

pub fn a_long_title_stays_inside_its_bar() -> Result<(), String> {
    let long = "Annual general meeting of the neighbourhood garden allotment society";
    let (_, p) = looked(&Spec::new(vec![all_day(0, 1, long)]));
    let b = bar_box((0, 0), 0);
    let inside = p.crop(b).darker(128).ok_or("no title")?;
    // Elided: it fills the box to the text's inset on the right, 12 px, and not past it.
    eq(
        (inside.right() <= b.w - 8, inside.right() + 40 > b.w),
        (true, true),
    )
}

pub fn a_tentative_bar_has_a_ring_before_its_title() -> Result<(), String> {
    let (_, p) = looked(&Spec::new(vec![
        tentative(all_day(0, 1, "Ski trip?")),
        all_day(1, 1, "Ski trip?"),
    ]));
    let b = bar_box((0, 0), 0);
    // A ring: ink all round its 22 px, and the bar's grey in the middle.
    let ring = p.crop(Rect::new(b.x + 12, b.y + 12, 24, 24));
    let ink = ring.darker(128).ok_or("no ring")?;
    eq((ink.w, ink.h), (22, 22))?;
    eq(ring.at(12, 12) > FAINT, true)?;
    // The title follows it, 32 px later than a plain bar's: the 24 px mark and 8 px.
    let end = |b: Rect| p.crop(b).darker(128).map(|i| i32::from(i.right()));
    let plain = bar_box((1, 1), 0);
    eq(end(b).zip(end(plain)).map(|(a, b)| a - b), Some(32))
}

pub fn a_day_with_more_events_shows_its_count_in_the_second_row() -> Result<(), String> {
    let (page, p) = looked(&busy());
    eq(
        page.band.more[0].map(|m| m.to_string()),
        Some("+2 more".to_string()),
    )?;
    // Inset like a bar's text, in the second row.
    let row = Rect::new(day_x(0), BAND_Y + BAND_ROW, DAY_WIDTH, BAND_ROW);
    let ink = ink_in(&p, row).ok_or("no count")?;
    eq(
        (ink.x >= row.x + 12, ink.right() <= row.right() - 12),
        (true, true),
    )
}

pub fn a_day_the_calendar_does_not_have_keeps_its_name_and_shows_cloud_off() -> Result<(), String> {
    let spec = Spec {
        days: 3,
        ..Spec::new(vec![
            all_day(2, 1, "Trash day"),
            timed(at(2, 9, 0), 60, "Walk"),
        ])
    };
    let (page, p) = looked(&spec);
    eq(page.columns.map(|c| c.covered), [true, true, true, false])?;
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
    let hours = page.hours;
    for i in 0..=hours.count() {
        let rule = ink_in(&p, Rect::new(DAYS_X, rule_y(&hours, i), 1728, 2)).ok_or("no rule")?;
        eq((i, rule.x, rule.right()), (i, 112, day_x(2) + DAY_WIDTH))?;
    }
    eq(ink_in(&p, Rect::new(day_x(3), 272, DAY_WIDTH, 1100)), None)
}

pub fn data_dated_ahead_starts_its_rules_at_the_first_day_it_has() -> Result<(), String> {
    let spec = Spec {
        first: MONDAY.saturating_add(1),
        ..Spec::new(vec![])
    };
    let (page, p) = looked(&spec);
    eq(page.columns.map(|c| c.covered), [false, true, true, true])?;
    let rule = ink_in(&p, Rect::new(DAYS_X, rule_y(&page.hours, 0), 1728, 2)).ok_or("no rule")?;
    eq((rule.x, rule.right()), (day_x(1), 1840))?;
    // The first column keeps its name and shows the mark.
    eq(
        ink_in(&p, Rect::new(day_x(0), BAND_Y, DAY_WIDTH, 56)).is_some(),
        true,
    )
}

pub fn ink_is_only_where_the_view_says() -> Result<(), String> {
    let (page, p) = looked(&busy());
    let hours = page.hours;
    let mut allowed = vec![CLOSE];
    for c in 0..4 {
        allowed.push(Rect::new(
            day_x(c),
            68,
            DAY_WIDTH.min(NAME_END - day_x(c)),
            56,
        ));
        if page.band.more[usize::from(c)].is_some() {
            allowed.push(Rect::new(
                day_x(c) + 12,
                BAND_Y + BAND_ROW,
                DAY_WIDTH - 24,
                BAND_ROW,
            ));
        }
    }
    for bar in page.band.bars() {
        allowed.push(bar_box(bar.columns, bar.row));
    }
    for i in 0..=hours.count() {
        allowed.push(Rect::new(DAYS_X, rule_y(&hours, i), 1728, 2));
    }
    allowed.extend(boxes(&page).iter().map(|b| b.rect));
    if let Some((top, bottom)) = now_rows(&page) {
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

pub fn a_new_day_name_changes_only_its_header() -> Result<(), String> {
    let mut rig = Rig::new();
    rig.set(&busy());
    let before = rig.image();
    let spec = Spec {
        locale: Some(Locale {
            weekdays: ["Lun", "Mar", "Mer", "Jeu", "Ven", "Sam", "Dim"],
            ..Locale::FALLBACK
        }),
        ..busy()
    };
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
    let (page, p) = looked(&lanes());
    let boxes = boxes(&page);
    // Two lanes in the first column, the third event at once counted, the day's cut ends.
    eq(boxes.iter().any(|b| b.more), true)?;
    eq(boxes.len(), 11)?;
    let skip = now_rows(&page);
    for b in &boxes {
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
            let title = p.crop(Rect::new(r.x + 3, r.y, r.w - 3, r.h));
            let ink = title.darker(200).ok_or("no title")?;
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
    let (page, p) = looked(&lanes());
    let boxes = boxes(&page);
    let long = boxed(&boxes, "A long afternoon of the garden club")?;
    let short = boxed(&boxes, "Dentist")?;
    // A tall box has two lines of ink; a short one has one.
    let lines = |b: &Boxed| {
        let inside = p.crop(Rect::new(b.rect.x + 12, b.rect.y, b.rect.w - 12, b.rect.h));
        inside.darker(128).map(|i| i.h)
    };
    eq(long.rect.h >= 100, true)?;
    eq(lines(long).is_some_and(|h| h > 48), true)?;
    eq(lines(short).is_some_and(|h| h <= 48), true)
}

pub fn the_marks_are_before_the_title() -> Result<(), String> {
    let (page, p) = looked(&lanes());
    let boxes = boxes(&page);
    let mark = |title: &str| -> Result<Rect, String> {
        let b = boxed(&boxes, title)?;
        // The first 24 px after the bar and its inset.
        let first = p.crop(Rect::new(b.rect.x + 15, b.rect.y, 24, b.rect.h));
        first.darker(128).ok_or_else(|| "no mark".into())
    };
    for title in ["Coffee with Jo", "Night shift"] {
        let m = mark(title)?;
        eq((title, m.w <= 24, m.h <= 24), (title, true, true))?;
    }
    // A plain event has no mark: its title starts at the inset.
    let plain = boxed(&boxes, "Dentist")?;
    let r = Rect::new(
        plain.rect.x + 3,
        plain.rect.y,
        plain.rect.w - 3,
        plain.rect.h,
    );
    let ink = p.crop(r).darker(128).ok_or("no title")?;
    eq(ink.x >= 12, true)
}

pub fn a_past_event_s_bar_and_title_are_grey() -> Result<(), String> {
    let (page, p) = looked(&lanes());
    let boxes = boxes(&page);
    let past: Vec<_> = boxes.iter().filter(|b| b.past).collect();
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
    for b in boxes.iter().filter(|b| !b.past && !b.more) {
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
    before: Page<'static>,
    after: Page<'static>,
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
        let rows = |page: &Page<'_>| now_rows(page).ok_or("no line");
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
    let (changed, _) = rig.set(&Spec {
        now: at(0, 10, 1),
        ..spec
    });
    eq(changed, false)?;
    eq(rig.image() == first, true)
}
