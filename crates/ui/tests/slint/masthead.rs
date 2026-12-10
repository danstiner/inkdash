use golden::{Image, eq};
use protocol::{
    Clock, Context, DashState, Day, LayoutId, Locale, Slot, TimeFormat, TimeZone, UtcMillis,
    Widget, home,
};
use render::{Rect, Surface, Waveform, Zones};
use slint::ComponentHandle;
use ui::View;
use ui::dashboard::{Heard, Seen, show as say};

use crate::dashboard::slots;
use crate::looks::pipeline;
use crate::{MARGIN, SPAN, cell, ink_inside, page, show, sized, whole};

const HOUR: i64 = 3_600_000;
/// An invented Wednesday's start, in a home an hour ahead of UTC.
const WEDNESDAY: i64 = 1_790_722_800_000;

/// An invented home on that Wednesday.
fn wednesday() -> DashState<'static> {
    let day = |starts, weekday, date| Day {
        starts: UtcMillis(starts),
        weekday,
        date,
    };
    let clock = Clock {
        today: day(WEDNESDAY, "Wednesday", "30 September"),
        tomorrow: day(WEDNESDAY + 24 * HOUR, "Thursday", "1 October"),
    };
    DashState {
        context: Context {
            now: UtcMillis(WEDNESDAY),
            tz: TimeZone {
                offset_s: 3_600,
                next: None,
            },
        },
        layout: LayoutId::HOME,
        slots: vec![Slot {
            id: home::TOP_1,
            widget: Widget::Clock(clock),
        }]
        .into(),
        locale: Some(Locale {
            time: TimeFormat {
                with_weekday: "{E} {HH}:{mm}",
                ..TimeFormat::FALLBACK
            },
            weekdays: ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"],
            digits: None,
        }),
    }
}

/// That home `now` after the Wednesday's start, the add-on last heard at 21:40 on the Tuesday.
fn seen<'a>(state: &'a DashState<'a>, heard: Heard, now: i64) -> Seen<'a> {
    Seen {
        state: Some(state),
        heard,
        last_heard: Some(UtcMillis(WEDNESDAY - 140 * 60_000)),
        now: Some(UtcMillis(WEDNESDAY + now)),
    }
}

/// The rows of the weekday, the date and the line of a masthead in `b`, by the tokens.
fn rows(app: &ui::App, b: Rect) -> [Rect; 3] {
    let (t, gap) = (app.global::<ui::Type>(), app.global::<ui::Space>().get_s());
    let (head, title, body) = (t.get_headline(), t.get_title(), t.get_body_emphasized());
    let date = head.line_pitch;
    let places = [
        (0.0, head.box_height),
        (date, title.box_height),
        (date + title.line_pitch + gap, body.box_height),
    ];
    places.map(|(y, h)| Rect::new(b.x, b.y + y as u16, b.w, h as u16))
}

/// View::SizedWidgets with the masthead in box 0, saying `seen`.
fn masthead_in(size: (u16, u16), seen: &Seen) -> (Surface, ui::App) {
    let (surface, app) = sized(View::SizedWidgets, size);
    app.set_probe_widget("masthead".into());
    say(&app, seen);
    (surface, app)
}

/// Top 1's size, a card's, and a smaller box that is too short for the line.
const SIZES: [(u16, u16); 3] = [(SPAN, 1052), (404, 224), (272, 168)];

/// A masthead of `size` with only part `k` of its text, and that part's row. The rows
/// overlap, so each is measured alone.
fn part(size: (u16, u16), k: usize) -> (Image, Rect) {
    let (surface, app) = masthead_in(size, &Seen::default());
    let text = |part: usize, text: &str| if part == k { text } else { "" }.into();
    let shown = app.global::<ui::MastheadText>();
    shown.set_weekday(text(0, "Wednesday"));
    shown.set_date(text(1, "30 September"));
    shown.set_line(text(2, "Last updated Tue 21:40"));
    (page(&surface), rows(&app, cell(size, 0))[k])
}

pub fn the_masthead_fits_its_slot_at_three_sizes() -> Result<(), String> {
    let mut cut = 0;
    for (size, k) in SIZES.into_iter().flat_map(|s| [0, 1, 2].map(|k| (s, k))) {
        // How wide the part's ink is where nothing cuts it.
        let (uncut, row) = part((1200, 1052), k);
        let natural = uncut.crop(row).ink().ok_or("a part is empty")?.w;
        let (p, row) = part(size, k);
        let b = cell(size, 0);
        // A part the box is too short for is not drawn at all.
        if !b.holds(row) {
            eq(p.ink(), None)?;
            continue;
        }
        ink_inside(&p, b)?;
        let ink = p.crop(row).ink().ok_or("a part is empty")?;
        if natural <= size.0 {
            eq(ink.w, natural)?;
            continue;
        }
        // Cut short, it ends in an ellipsis: its last columns hold only low dots.
        let end = Rect::new(row.x + ink.right() - 8, row.y, 8, row.h);
        let dots = p.crop(end).ink().ok_or("no ink at the end")?;
        eq(ink.w < natural && dots.h * 4 < row.h, true)?;
        cut += 1;
    }
    // "Wednesday" at a card's width, and it and "30 September" in the small box.
    eq(cut, 3)
}

pub fn the_line_moves_nothing_above_it() -> Result<(), String> {
    let state = wednesday();
    for size in SIZES {
        let (surface, app) = masthead_in(size, &seen(&state, Heard::Online, 9 * HOUR));
        let before = page(&surface);
        say(&app, &seen(&state, Heard::Lost, 9 * HOUR));
        let line = rows(&app, cell(size, 0))[2];
        match page(&surface).changed_from(&before) {
            Some(changed) => eq(line.holds(changed), true)?,
            None => eq(cell(size, 0).holds(line), false)?,
        }
    }
    Ok(())
}

/// What the dashboard sends when what it has seen goes from `from` to `to`, all of it GC16,
/// and the masthead's rows in Top 1.
fn sent(from: &Seen, to: &Seen) -> Result<(Vec<Rect>, [Rect; 3]), String> {
    let mut p = pipeline(View::Dashboard);
    say(p.next(), from);
    p.first(&Zones::default());
    let updates = p.advance(|app| say(app, to), &Zones::default());
    eq(
        !updates.is_empty() && updates.iter().all(|u| u.waveform == Waveform::Gc16),
        true,
    )?;
    let areas = updates.into_iter().map(|u| u.area).collect();
    Ok((areas, rows(p.next(), slots(p.next())[0])))
}

pub fn a_new_day_redraws_only_the_masthead() -> Result<(), String> {
    let state = wednesday();
    let (wednesday, thursday) = (9 * HOUR, 33 * HOUR);
    let (areas, rows) = sent(
        &seen(&state, Heard::Online, wednesday),
        &seen(&state, Heard::Online, thursday),
    )?;
    // The weekday and the date, and no more of Top 1 than their rows.
    let names = rows[0].union(&rows[1]);
    eq(areas.iter().all(|a| names.holds(*a)), true)
}

pub fn the_line_redraws_only_itself() -> Result<(), String> {
    let state = wednesday();
    let (areas, rows) = sent(
        &seen(&state, Heard::Online, 9 * HOUR),
        &seen(&state, Heard::Lost, 9 * HOUR),
    )?;
    eq(areas.iter().all(|a| rows[2].holds(*a)), true)
}

pub fn top_1_shows_the_masthead_and_the_rest_stand_in() -> Result<(), String> {
    eq(ui::dashboard::WIDGETS[0], "masthead")?;
    let (surface, app) = show(View::Dashboard);
    let state = wednesday();
    say(&app, &seen(&state, Heard::Lost, 9 * HOUR));
    let (p, slots) = (page(&surface), slots(&app));
    eq(slots[0], Rect::new(MARGIN, MARGIN, SPAN, 1052))?;
    // The masthead draws its three rows from the slot's top, and no outline.
    let rows = rows(&app, slots[0]);
    let ink = ink_inside(&p, slots[0])?;
    eq(rows.iter().all(|r| p.crop(*r).ink().is_some()), true)?;
    eq(ink.bottom() <= rows[2].bottom() - slots[0].y, true)?;
    for s in &slots[1..] {
        eq(ink_inside(&p, *s)?, whole(*s))?;
    }
    Ok(())
}
