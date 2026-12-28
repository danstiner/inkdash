//! The timers widget, drawn in a middle slot of the dashboard.

use golden::eq;
use protocol::overview::MIDDLE_3;
use protocol::{DashState, RequestKind, Timer, TimerState, UtcSeconds, Widget};
use render::Rect;
use slint::ComponentHandle;
use ui::View;

use crate::dashboard::slots;
use crate::{Kept, ink_in, page, say, show};

/// The sample home's first minute, when every timer below is read.
const NOW: UtcSeconds = UtcSeconds(0);

const fn timer(id: u16, name: &'static str, left_s: i64) -> Timer<'static> {
    let ends = UtcSeconds(NOW.0 + left_s);
    Timer {
        id,
        name,
        state: TimerState::Running { ends },
    }
}

/// The sample state with `timers` in the third middle slot.
fn state<'a>(timers: &'a [Timer<'static>]) -> DashState<'a> {
    let mut state = ui::dashboard::sample_state();
    let slot = protocol::Slot {
        id: MIDDLE_3,
        widget: Widget::Timers,
    };
    state.slots = vec![slot].into();
    state.timers = Some(timers.into());
    state
}

/// The dashboard with `timers` in the third middle slot, and that slot.
fn drawn(timers: &[Timer<'static>]) -> (render::Surface, ui::App, Rect) {
    let (surface, app) = show(View::Dashboard);
    say(
        &app,
        &crate::clock::seen(&state(timers), 0),
        &mut Kept::new(&app),
    );
    let slot = slots(&app)[usize::from(MIDDLE_3.0)];
    (surface, app, slot)
}

pub fn three_rows_fill_the_slot_and_a_fourth_brings_the_pager() -> Result<(), String> {
    const TIMERS: [Timer; 4] = [
        timer(1, "Pasta", 12 * 60),
        timer(2, "Roast", 91 * 60),
        timer(3, "Rice", -65),
        timer(4, "Bread", 45),
    ];
    let (surface, app, slot) = drawn(&TIMERS[..3]);
    let unit = app.global::<ui::Size>().get_timer_row() as u16;
    let row = |k: u16| Rect::new(slot.x, slot.y + k * unit, slot.w, unit);
    let under = Rect::new(slot.x, row(3).y, slot.w, slot.h - 3 * unit);
    let p = page(&surface);
    // The finished row is black to its corner, and the one before it is not.
    let corner = |r: Rect| p.at(r.x.into(), r.y.into());
    eq((corner(row(2)), corner(row(1))), (0, 255))?;
    // Nothing under three rows: the pager is drawn only when there is a second page.
    eq(ink_in(&p, under), None)?;
    let below = |app: &ui::App| {
        let controls = ui::controls(app);
        let below = controls.iter().filter(|c| c.drawn.y >= under.y);
        below.map(|c| c.drawn).collect::<Vec<_>>()
    };
    eq(below(&app).len(), 0)?;

    let (surface, app, _) = drawn(&TIMERS);
    let first = page(&surface);
    ink_in(&first, under).ok_or("no pager")?;
    // Only down is a control on the first page. Its box stays under the rows: the finished
    // row over it is black to its last line.
    let pager = below(&app);
    eq(pager.len(), 1)?;
    let (x, _) = crate::centre(pager[0]);
    eq(first.at(x.into(), (row(3).y - 1).into()), 0)?;
    // It turns to the fourth timer alone.
    crate::tap_last(&surface, pager[0]);
    let second = page(&surface);
    eq(ink_in(&second, row(1)), None)?;
    eq(ink_in(&second, row(0)).is_some(), true)
}

pub fn a_mark_requests_its_change_and_waits_pressed_until_the_request_ends() -> Result<(), String> {
    let paused = Timer {
        id: 2,
        name: "Rice",
        state: TimerState::Paused { left_s: 300 },
    };
    let timers = [timer(1, "Pasta", 12 * 60), paused, timer(3, "Roast", -65)];
    let state = state(&timers);
    let seen = crate::clock::seen(&state, 0);
    let (surface, app) = show(View::Dashboard);
    let mut kept = Kept::new(&app);
    say(&app, &seen, &mut kept);
    let slot = slots(&app)[usize::from(MIDDLE_3.0)];
    let unit = app.global::<ui::Size>().get_timer_row() as u16;
    // The mark of `row` that is `nth` from the right: its dismiss, then its pause or resume.
    let mark = |row: u16, nth: u16| {
        let controls = ui::controls(&app);
        let mut marks: Vec<Rect> = controls.iter().map(|c| c.drawn).collect();
        marks.retain(|m| (m.y - slot.y) / unit == row);
        marks.sort_by_key(|m| std::cmp::Reverse(m.x));
        marks.get(usize::from(nth)).copied()
    };
    let mut asked = Vec::new();
    let mut poll = |kept: &mut Kept| {
        kept.timers.asked();
        let mut request = |kind| {
            asked.push(kind);
            true
        };
        kept.timers.update(&seen, true, None, &mut request);
        kept.timers.apply(&app);
        asked.clone()
    };
    let corner = |r: Rect| page(&surface).at(r.x.into(), r.y.into());

    // A finished timer can only be dismissed.
    eq(mark(2, 1), None)?;
    let pause = mark(0, 1).ok_or("no pause mark")?;
    crate::tap_last(&surface, pause);
    eq(poll(&mut kept), vec![RequestKind::Pause { id: 1 }])?;
    // It waits pressed and is no control, and no other mark asks until its request ends.
    eq((corner(pause), mark(0, 1)), (0, None))?;
    let resume = mark(1, 1).ok_or("no resume mark")?;
    crate::tap_last(&surface, resume);
    eq(poll(&mut kept).len(), 1)?;
    eq(kept.timers.ended(RequestKind::Pause { id: 1 }), true)?;
    poll(&mut kept);
    eq((corner(pause), mark(0, 1)), (255, Some(pause)))?;

    crate::tap_last(&surface, resume);
    eq(poll(&mut kept)[1], RequestKind::Resume { id: 2 })?;
    kept.timers.ended(RequestKind::Resume { id: 2 });
    poll(&mut kept);
    crate::tap_last(&surface, mark(2, 0).ok_or("no dismiss mark")?);
    eq(poll(&mut kept)[2], RequestKind::Dismiss { id: 3 })
}

pub fn a_cooking_page_has_the_timers_where_the_third_middle_slot_has_them() -> Result<(), String> {
    let timers = [timer(1, "Pasta", 12 * 60), timer(3, "Roast", -65)];
    let (surface, app, slot) = drawn(&timers);
    let seen = |app: &ui::App| {
        let marks: Vec<Rect> = ui::controls(app).iter().map(|c| c.drawn).collect();
        let marks: Vec<Rect> = marks.into_iter().filter(|m| slot.holds(*m)).collect();
        (ink_in(&page(&surface), slot), marks)
    };
    let dashboard = seen(&app);
    eq(dashboard.1.len(), 3)?;
    app.set_view(View::CookbookPage);
    eq(seen(&app), dashboard)
}
