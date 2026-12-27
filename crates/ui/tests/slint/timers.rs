//! The timers widget, drawn in a middle slot of the dashboard.

use golden::eq;
use protocol::overview::MIDDLE_3;
use protocol::{Timer, TimerState, UtcSeconds, Widget};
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

/// The dashboard with `timers` in the third middle slot, and that slot.
fn drawn(timers: &[Timer<'static>]) -> (render::Surface, ui::App, Rect) {
    let (surface, app) = show(View::Dashboard);
    let mut state = ui::dashboard::sample_state();
    let slot = protocol::Slot {
        id: MIDDLE_3,
        widget: Widget::Timers,
    };
    state.slots = vec![slot].into();
    state.timers = Some(timers.into());
    say(&app, &crate::clock::seen(&state, 0), &mut Kept::new(&app));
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
    eq(ui::controls(&app).len(), 0)?;

    let (surface, app, _) = drawn(&TIMERS);
    let first = page(&surface);
    ink_in(&first, under).ok_or("no pager")?;
    // Only down is a control on the first page. Its box stays under the rows: the finished
    // row over it is black to its last line.
    let controls = ui::controls(&app);
    eq(controls.len(), 1)?;
    let (x, _) = crate::centre(controls[0].drawn);
    eq(first.at(x.into(), (row(3).y - 1).into()), 0)?;
    // It turns to the fourth timer alone.
    crate::tap_last(&surface, controls[0].drawn);
    let second = page(&surface);
    eq(ink_in(&second, row(1)), None)?;
    eq(ink_in(&second, row(0)).is_some(), true)
}
