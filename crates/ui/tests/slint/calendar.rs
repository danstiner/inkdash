//! The calendar widget as the dashboard draws it: where its rows are, what it does with a long
//! title, a tentative event, the end of an event that began earlier, the time column, and an
//! empty day.

use golden::{Image, eq};
use protocol::calendar::{Calendar, DAYS_MAX, Event, Events, When};
use protocol::overview::{BOTTOM_1, MIDDLE_1, MIDDLE_2};
use protocol::{DashState, Date, Slot, SlotId, TimeZone, UtcMillis, UtcSeconds, Widget};
use render::{E1003, Rect, Surface};
use slint::{ComponentHandle, Model};
use ui::View;

use crate::clock::seen;
use crate::dashboard::slots;
use crate::{Kept, ink_in, ink_inside, page, say, show};

/// A row's height, `Size.row`.
const ROW: u16 = 56;

/// `events` kept for the life of the test.
pub fn kept(events: Vec<Event<'static>>) -> &'static [Event<'static>] {
    Box::leak(events.into_boxed_slice())
}

fn timed(day: i64, hour: i64, minute: i64, minutes: u32, title: &'static str) -> Event<'static> {
    Event {
        when: When::Timed {
            start: UtcSeconds(day * 86_400 + hour * 3600 + minute * 60),
            duration_min: minutes,
        },
        tentative: false,
        title,
    }
}

fn all_day(title: &'static str) -> Event<'static> {
    Event {
        when: When::AllDay {
            date: Date(0),
            days: 1,
        },
        tentative: false,
        title,
    }
}

pub fn tentative(event: Event<'static>) -> Event<'static> {
    Event {
        tentative: true,
        ..event
    }
}

/// A calendar from the sample home's first day, `days` long, with the counts its events give.
pub fn calendar(days: u8, first: i32, events: &'static [Event<'static>]) -> Calendar<'static> {
    let zone = TimeZone {
        offset_s: 0,
        next: None,
    };
    let mut calendar = Calendar {
        date: Date(first),
        days,
        event_counts: [0; DAYS_MAX],
        events: Events::from(events),
    };
    for i in 0..usize::from(days) {
        calendar.event_counts[i] = calendar.day_events(i, zone).count() as u16;
    }
    calendar
}

/// The sample home with only `calendar`, in `slot`.
fn home(slot: SlotId, calendar: Calendar<'static>) -> DashState<'static> {
    let mut home = ui::dashboard::sample_state();
    home.slots = vec![Slot {
        id: slot,
        widget: Widget::Calendar(calendar),
    }]
    .into();
    home
}

/// The dashboard with a calendar in one slot.
struct Board {
    surface: Surface,
    app: ui::App,
    kept: Kept,
    slot: Rect,
}

fn board(slot: SlotId) -> Board {
    let (surface, app) = show(View::Dashboard);
    let kept = Kept::new(&app);
    let slot = slots(&app)[usize::from(slot.0)];
    Board {
        surface,
        app,
        kept,
        slot,
    }
}

impl Board {
    /// Says `home` at `minute` of its first day.
    fn say(&mut self, home: &DashState<'_>, minute: i64) {
        say(&self.app, &seen(home, minute), &mut self.kept);
    }

    /// The slot, as drawn.
    fn crop(&self) -> Image {
        page(&self.surface).crop(self.slot)
    }

    /// The inset of the label and the rows, and the time column's width.
    fn inset(&self) -> u16 {
        self.app
            .global::<ui::CalendarPlacement>()
            .get_inset()
            .round() as u16
    }

    fn lead(&self) -> u16 {
        self.app
            .global::<ui::CalendarText>()
            .get_lead_width()
            .round() as u16
    }

    /// Where a title starts, from the slot's left: after the inset, the time column and a step.
    fn title_x(&self) -> u16 {
        let step = self.app.global::<ui::Space>().get_s().round() as u16;
        self.inset() + self.lead() + step
    }
}

/// The rows of TODAY the widget shows for `slot`.
fn today_rows(board: &Board, slot: SlotId) -> Vec<ui::CalendarRow> {
    let text = board.app.global::<ui::CalendarText>();
    let day = text.get_today().row_data(usize::from(slot.0));
    let rows = text.get_today_rows().row_data(usize::from(slot.0));
    // The model holds blank rows after the day's own.
    let held = day.expect("the slot's day").rows as usize;
    rows.expect("the slot's rows").iter().take(held).collect()
}

/// The part of the crop from `y` for `h` px, over the width the rows have.
fn band(board: &Board, y: u16, h: u16) -> Rect {
    Rect::new(0, y, board.slot.w, h)
}

/// `n` timed events from 13:00 on, one an hour apart: more than any slot holds. Their titles
/// are in the order of the wire.
fn many(n: usize) -> &'static [Event<'static>] {
    const TITLES: [&str; 20] = [
        "Standup", "Dentist", "Plumber", "Parcel", "Piano", "Coffee", "Budget", "Review", "Bread",
        "Lamp", "Fern", "Walk", "Tea", "Swim", "Call", "Chess", "Class", "Bake", "Read", "Pack",
    ];
    kept(
        (0..n)
            .map(|k| timed(0, 13 + (k / 2) as i64, 30 * (k % 2) as i64, 20, TITLES[k]))
            .collect(),
    )
}

/// A middle slot holds 12 rows under its label and a bottom slot 1, and a row's text is in its
/// row.
pub fn a_middle_and_a_bottom_slot_hold_their_rows() -> Result<(), String> {
    let rows = ui::calendar_widget::Rows::of(&show(View::Dashboard).1);
    eq((rows.middle, rows.bottom), (12, 1))?;
    for (slot, held) in [(MIDDLE_1, 12), (BOTTOM_1, 1)] {
        let mut board = board(slot);
        board.say(&home(slot, calendar(1, 0, many(20))), 9 * 60);
        let crop = board.crop();
        // The label and the rows are in the slot, a row above its end, and nothing is under them.
        let p = page(&board.surface);
        ink_inside(&p, board.slot)?;
        for k in 0..=held {
            ink_in(&crop, band(&board, ROW * k, ROW)).ok_or(format!("row {k} is blank"))?;
        }
        let end = ROW * (held + 1);
        eq(ink_in(&crop, band(&board, end, board.slot.h - end)), None)?;
    }
    Ok(())
}

/// A title of the widest letters at its longest ends in an ellipsis inside the slot, with the
/// circle and without it, in a middle slot and a bottom slot.
pub fn the_longest_titles_elide_inside_the_slot() -> Result<(), String> {
    const WIDE: &str = "WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWW";
    assert_eq!(WIDE.len(), protocol::calendar::TITLE_MAX);
    let events = kept(vec![
        all_day(WIDE),
        tentative(all_day(WIDE)),
        timed(0, 10, 0, 60, WIDE),
        tentative(timed(0, 11, 0, 60, WIDE)),
    ]);
    // The bottom slot has a row for the first event only.
    for (slot, rows) in [(MIDDLE_1, 4u16), (BOTTOM_1, 1)] {
        let mut board = board(slot);
        board.say(&home(slot, calendar(1, 0, &events[..usize::from(rows)])), 0);
        let crop = board.crop();
        let p = page(&board.surface);
        ink_inside(&p, board.slot)?;
        let right = board.slot.w - board.inset();
        for k in 1..=rows {
            let ink = ink_in(&crop, band(&board, ROW * k, ROW)).ok_or("a blank row")?;
            if ink.right() > right {
                return Err(format!("row {k} ends at {}, past {right}", ink.right()));
            }
            // It fills its row's width: it was cut with an ellipsis, not left short.
            if ink.right() + 64 < right {
                return Err(format!("row {k} ends at {}, far from {right}", ink.right()));
            }
        }
    }
    Ok(())
}

/// A tentative event is drawn as a confirmed one is: the title starts where every title does.
pub fn a_tentative_event_looks_as_a_confirmed_one() -> Result<(), String> {
    let events = kept(vec![
        all_day("Fair"),
        tentative(all_day("Fair")),
        timed(0, 9, 0, 30, "Coffee"),
        tentative(timed(0, 10, 0, 30, "Coffee")),
    ]);
    let mut board = board(MIDDLE_1);
    board.say(&home(MIDDLE_1, calendar(1, 0, events)), 0);
    let crop = board.crop();
    let row = |k: u16| band(&board, ROW * k, ROW);
    // The rows: the label, two all-day rows, then the timed ones. The times differ.
    eq(crop.drawing(row(1)), crop.drawing(row(2)))?;
    let title = |k: u16| Rect::new(board.title_x(), row(k).y, 300, ROW);
    eq(crop.drawing(title(3)), crop.drawing(title(4)))
}

/// An event that began on an earlier day has nothing in the time column and its end after the
/// title, in the 12-hour form of the home, right after a short title.
pub fn an_event_that_began_earlier_has_its_end_after_the_title() -> Result<(), String> {
    let events = kept(vec![all_day("Shift"), timed(-1, 22, 0, 12 * 60, "Shift")]);
    let mut board = board(MIDDLE_1);
    board.say(&home(MIDDLE_1, calendar(1, 0, events)), 0);
    let rows = today_rows(&board, MIDDLE_1);
    let line = rows.get(1).ok_or("no row")?;
    eq(
        (
            line.lead.as_str(),
            line.title.as_str(),
            line.suffix.as_str(),
        ),
        ("", "Shift", " until 10:00 am"),
    )?;
    let crop = board.crop();
    let (plain, later) = (band(&board, ROW, ROW), band(&board, ROW * 2, ROW));
    let title = ink_in(&crop, plain).ok_or("no title")?;
    let column = Rect::new(0, later.y, board.title_x() - 8, ROW);
    eq(ink_in(&crop, column), None)?;
    // The title is the same, and the words follow it a space on, not at the slot's edge.
    let same = |r: Rect| Rect::new(title.x, r.y, title.w, r.h);
    eq(crop.drawing(same(plain)), crop.drawing(same(later)))?;
    let after = Rect::new(
        title.right() + 1,
        later.y,
        board.slot.w - title.right(),
        ROW,
    );
    let words = ink_in(&crop, after).ok_or("no words")?;
    if words.x < title.right() || words.x - title.right() >= 24 {
        return Err(format!(
            "title ends at {}, words at {}",
            title.right(),
            words.x
        ));
    }
    // They end where the text does: not at the slot's right edge.
    if words.right() + 64 >= board.slot.w {
        return Err(format!(
            "words end at {} of {}",
            words.right(),
            board.slot.w
        ));
    }
    Ok(())
}

/// A long title of an event that began earlier is cut short with an ellipsis and the words after
/// it stay whole, as they are after a short title.
pub fn a_long_title_is_cut_short_before_the_words_after_it() -> Result<(), String> {
    const WIDE: &str = "WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWW";
    let events = kept(vec![
        timed(-1, 21, 0, 13 * 60, WIDE),
        timed(-1, 22, 0, 12 * 60, "Shift"),
    ]);
    let mut board = board(MIDDLE_1);
    board.say(&home(MIDDLE_1, calendar(1, 0, events)), 0);
    let crop = board.crop();
    let (long, short) = (band(&board, ROW, ROW), band(&board, ROW * 2, ROW));
    let (long, short) = (
        ink_in(&crop, long).ok_or("no long row")?,
        ink_in(&crop, short).ok_or("no short row")?,
    );
    let right = board.slot.w - board.inset();
    eq(long.right() <= right, true)?;
    // It fills the row up to the words' end.
    eq(long.right() + 24 > right, true)?;
    // The last 150 px of each are the words' end, drawn the same.
    let both = |ink: Rect, k: u16| Rect::new(ink.right() - 150, ROW * k, 150, ROW);
    eq(crop.drawing(both(long, 1)), crop.drawing(both(short, 2)))
}

/// Nothing is drawn past a bottom slot's edge, though a long title and the words after it
/// leave it little room.
pub fn a_bottom_slot_draws_nothing_past_its_edge() -> Result<(), String> {
    const WIDE: &str = "WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWW";
    let events = kept(vec![timed(-1, 21, 0, 13 * 60, WIDE)]);
    let mut board = board(BOTTOM_1);
    board.say(&home(BOTTOM_1, calendar(1, 0, events)), 0);
    ink_inside(&page(&board.surface), board.slot)?;
    Ok(())
}

/// The time column fits the widest time a 12-hour home writes, and the titles start after it.
pub fn the_lead_column_fits_a_12_hour_time() -> Result<(), String> {
    let events = kept(vec![
        // Began yesterday at 22:00 and ends at 10:00 today.
        timed(-1, 22, 0, 12 * 60, "Night shift"),
        timed(0, 12, 45, 30, "Lunch"),
        timed(0, 22, 45, 30, "Late call"),
    ]);
    let mut board = board(MIDDLE_1);
    board.say(&home(MIDDLE_1, calendar(1, 0, events)), 9 * 60);
    let crop = board.crop();
    let (inset, lead, title_x) = (board.inset(), board.lead(), board.title_x());
    for (k, text) in [(2, "12:45 pm"), (3, "10:45 pm")] {
        let row = band(&board, ROW * k, ROW);
        let width = board.app.body_width(text);
        if f32::from(lead) < width {
            return Err(format!("{text} is {width} px in a column of {lead}"));
        }
        let time = ink_in(&crop, Rect::new(0, row.y, title_x - 8, ROW)).ok_or("no time")?;
        // Not cut short: its ink is as wide as the text, give or take its side bearings.
        if f32::from(time.w) + 6.0 < width {
            return Err(format!("{text} is cut: ink {} of {width}", time.w));
        }
        if time.right() > inset + lead {
            return Err(format!("{text} ends at {}, past the column", time.right()));
        }
        let title = ink_in(
            &crop,
            Rect::new(title_x - 8, row.y, board.slot.w - title_x, ROW),
        );
        let title = title.ok_or("no title")?;
        eq(title.x >= title_x, true)?;
    }
    Ok(())
}

/// A day with nothing says so under its label, and with nothing tomorrow either it draws its
/// quote at the foot of the slot, wrapped, just over its author. Each of the quotes fits its
/// three lines whole, with no ellipsis: text that runs on after a quote that was cut short would
/// not change what is drawn, and after a whole one it does.
pub fn an_empty_day_says_so_and_draws_its_quote_at_the_foot() -> Result<(), String> {
    /// Body Large's line pitch.
    const PITCH: u16 = 64;
    let mut board = board(MIDDLE_1);
    let lines = board
        .app
        .global::<ui::CalendarPlacement>()
        .get_quote_lines() as u16;
    eq(lines, 3)?;
    // The author's row ends the slot, and the quote's lines end 8 px over it.
    let author = band(&board, board.slot.h - ROW, ROW);
    let quote = band(&board, author.y - 8 - lines * PITCH, lines * PITCH);
    let mut heights = Vec::new();
    for date in 0..8 {
        let home = home(MIDDLE_1, calendar(1, date, kept(Vec::new())));
        board.say(&home, i64::from(date) * 24 * 60 + 12 * 60);
        let crop = board.crop();
        ink_inside(&page(&board.surface), board.slot)?;
        // The line under the label, then nothing down to the quote.
        let line = ink_in(&crop, band(&board, ROW, ROW)).ok_or("no line")?;
        eq((date, line.x >= board.inset()), (date, true))?;
        eq(
            ink_in(&crop, band(&board, 2 * ROW, quote.y - 2 * ROW)),
            None,
        )?;
        let by = ink_in(&crop, author).ok_or("no author")?;
        eq((date, by.x >= board.inset()), (date, true))?;
        // The quote's last line is the one over the author, however short the quote.
        let text = ink_in(&crop, quote).ok_or("no quote")?;
        eq(
            (
                date,
                text.right() <= board.slot.w - board.inset(),
                text.bottom() + PITCH > quote.bottom(),
            ),
            (date, true, true),
        )?;
        heights.push(text.h);
        // The quote is whole: a longer text changes the lines, as it would not if the quote
        // ended in an ellipsis.
        let days = board.app.global::<ui::CalendarText>().get_today();
        let mut day = days.row_data(2).ok_or("no day for the slot")?;
        eq(day.quote_shown, true)?;
        day.quote = format!(
            "{} And on it goes, and on, and on, for another line.",
            day.quote
        )
        .into();
        days.set_row_data(2, day);
        eq(
            (date, crop.crop(quote) == board.crop().crop(quote)),
            (date, false),
        )?;
    }
    // The shortest quote is one line, and the longest fill three.
    let (least, most) = (heights.iter().min().unwrap(), heights.iter().max().unwrap());
    eq((*least > 0, *least <= PITCH), (true, true))?;
    eq((*most > 2 * PITCH, *most <= lines * PITCH), (true, true))
}

/// A day that goes from 3 rows to 5 and back updates only the calendar's slot, with TOMORROW
/// under it or not.
pub fn a_day_that_gains_and_loses_rows_updates_only_the_slot() -> Result<(), String> {
    let slot = MIDDLE_1;
    for days in [1, 2] {
        let (surface, app) = Surface::tracking(E1003, || {
            let app = ui::app();
            app.set_view(View::Dashboard);
            app.show().unwrap();
            app
        });
        let mut kept = Kept::new(&app);
        let place = slots(&app)[usize::from(slot.0)];
        let mut say_rows = |n: usize| {
            let home = home(slot, calendar(days, 0, many(n)));
            say(&app, &seen(&home, 9 * 60), &mut kept);
        };
        say_rows(3);
        surface.settle();
        eq(surface.changed_areas(), vec![])?;
        for n in [5, 3, 5] {
            say_rows(n);
            let areas = surface.changed_areas();
            eq(areas.is_empty(), false)?;
            for area in areas {
                eq((days, area, place.holds(area)), (days, area, true))?;
            }
            surface.settle();
        }
    }
    Ok(())
}

/// The sample home with calendars in the middle row's first two slots.
fn two_calendars() -> DashState<'static> {
    let mut home = ui::dashboard::sample_state();
    let slot = |id| Slot {
        id,
        widget: Widget::Calendar(calendar(1, 0, many(3))),
    };
    home.slots = vec![slot(MIDDLE_1), slot(MIDDLE_2)].into();
    home
}

/// Each calendar slot is one control: its drawn box is the label's row, and a tap anywhere in
/// the slot asks for that slot's page, once. No tap box overlaps another, and a slot with no
/// calendar to show has no control.
pub fn a_calendar_widget_is_one_control_over_its_slot() -> Result<(), String> {
    let mut board = board(MIDDLE_1);
    board.say(&two_calendars(), 9 * 60);
    let asked = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let log = asked.clone();
    board
        .app
        .global::<ui::PageEvents>()
        .on_open_calendar(move |slot| log.borrow_mut().push(slot));
    let places = slots(&board.app);
    let controls = ui::controls(&board.app);
    eq(controls.len(), 2)?;
    let inset = board.inset();
    for ((control, place), slot) in controls.iter().zip(&places[2..4]).zip(2..) {
        eq(
            control.drawn,
            Rect::new(place.x + inset, place.y, place.w - 2 * inset, ROW),
        )?;
        // The label, the middle of the slot, and its last pixel.
        for (x, y) in [
            (place.x + 40, place.y + 20),
            (place.x + place.w / 2, place.y + place.h / 2),
            (place.right() - 2, place.bottom() - 2),
        ] {
            asked.borrow_mut().clear();
            board.surface.tap(x, y);
            eq((x, y, asked.borrow().clone()), (x, y, vec![slot]))?;
        }
    }
    eq(controls[0].tap.intersects(&controls[1].tap), false)?;
    // The clock's slot, above, has no control.
    asked.borrow_mut().clear();
    board.surface.tap(places[0].x + 40, places[0].y + 40);
    eq(asked.borrow().clone(), vec![])?;
    // A calendar with nothing to show (no state) has no control.
    eq(ui::controls(&self::board(MIDDLE_1).app).len(), 0)
}

/// A tap on a calendar widget opens its page and a tap on Close closes it. The open page looks
/// again for a new state or at its own time, and closes once idle for long or when its slot has
/// no calendar left; nothing opens without a clock or a calendar.
pub fn an_open_page_follows_taps_the_state_the_clock_and_the_idle_time() -> Result<(), String> {
    use std::time::{Duration, Instant};
    use ui::navigation::{Draw, IDLE_CLOSE, Navigation};
    let mut board = board(MIDDLE_1);
    let home = two_calendars();
    let mut bare = two_calendars();
    bare.slots = Vec::new().into();
    let nine = 9 * 60;
    board.say(&home, nine);
    let dashboard = page(&board.surface);
    let mut navigation = Navigation::new(&board.app, 0);
    let open = |app: &ui::App, slot| app.global::<ui::PageEvents>().invoke_open_calendar(slot);
    let at = |minute: i64| Some(UtcSeconds(minute * 60));
    let start = Instant::now();
    let s = |seconds| start + Duration::from_secs(seconds);
    let centre = |r: Rect| (r.x + r.w / 2, r.y + r.h / 2);

    open(&board.app, 2);
    eq(
        navigation.step(Some(&home), None, s(0), None, false, &mut |_| false),
        Draw::Dashboard,
    )?;
    // The clock's slot.
    open(&board.app, 0);
    eq(
        navigation.step(Some(&home), at(nine), s(0), None, false, &mut |_| false),
        Draw::Dashboard,
    )?;

    let (x, y) = centre(slots(&board.app)[3]);
    board.surface.tap(x, y);
    eq(
        navigation.step(Some(&home), at(nine), s(0), None, false, &mut |_| false),
        Draw::Opened,
    )?;
    navigation.show(&board.app, None, &Default::default());
    // The now line next moves in five minutes.
    eq(
        navigation.wait(Some(UtcMillis(nine * 60_000)), s(0)),
        Some(Duration::from_secs(300)),
    )?;
    eq(
        navigation.step(Some(&home), at(nine + 4), s(240), None, false, &mut |_| {
            false
        }),
        Draw::Same,
    )?;
    eq(
        navigation.step(Some(&home), at(nine + 5), s(300), None, false, &mut |_| {
            false
        }),
        Draw::Changed,
    )?;
    eq(
        navigation.step(Some(&home), at(nine + 5), s(300), None, true, &mut |_| {
            false
        }),
        Draw::Same,
    )?;
    // Close is the page's only control.
    let controls = ui::controls(&board.app);
    eq(controls.len(), 1)?;
    let (x, y) = centre(controls[0].drawn);
    board.surface.tap(x, y);
    eq(
        navigation.step(Some(&home), at(nine + 5), s(300), None, false, &mut |_| {
            false
        }),
        Draw::Closed,
    )?;
    eq(navigation.wait(None, s(300)), None)?;
    // The dashboard comes back as it was.
    board.app.set_view(View::Dashboard);
    board.say(&home, nine);
    eq(page(&board.surface) == dashboard, true)?;

    open(&board.app, 2);
    eq(
        navigation.step(Some(&home), at(nine), s(400), None, false, &mut |_| false),
        Draw::Opened,
    )?;
    eq(
        navigation.step(Some(&bare), at(nine), s(400), None, true, &mut |_| false),
        Draw::Closed,
    )?;

    open(&board.app, 2);
    eq(
        navigation.step(Some(&home), at(nine), s(400), None, false, &mut |_| false),
        Draw::Opened,
    )?;
    navigation.touched(s(500));
    eq(
        navigation.wait(None, s(600)),
        Some(IDLE_CLOSE - Duration::from_secs(100)),
    )?;
    let idle = 500 + IDLE_CLOSE.as_secs();
    eq(
        navigation.step(Some(&home), at(nine), s(idle - 1), None, false, &mut |_| {
            false
        }),
        Draw::Same,
    )?;
    eq(
        navigation.step(Some(&home), at(nine), s(idle), None, false, &mut |_| false),
        Draw::Closed,
    )?;
    eq(
        navigation.step(Some(&home), at(nine), s(idle), None, false, &mut |_| false),
        Draw::Dashboard,
    )
}
