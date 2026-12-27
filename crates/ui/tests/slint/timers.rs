//! The timers widget, drawn in a middle slot of the dashboard.

use golden::{Image, eq};
use protocol::overview::MIDDLE_3;
use protocol::{Timer, TimerState, UtcSeconds, Widget};
use render::Rect;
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

/// Row `k` of the page that shows, in `slot`.
fn row(slot: Rect, k: u16) -> Rect {
    Rect::new(slot.x, slot.y + k * 256, slot.w, 256)
}

pub fn three_rows_fill_the_slot_and_a_fourth_brings_the_pager() -> Result<(), String> {
    const TIMERS: [Timer; 4] = [
        timer(1, "Rice", -65),
        timer(2, "Pasta", 12 * 60),
        timer(3, "Roast", 91 * 60),
        timer(4, "Bread", 45),
    ];
    let (surface, app, slot) = drawn(&TIMERS[..3]);
    let p = page(&surface);
    golden::write_png("target/tmp/timers-three.png".as_ref(), &p).map_err(|e| e.to_string())?;
    // A finished row is black from edge to edge, and the rows after it are not.
    let corners = |r: Rect| {
        [
            p.at(r.x.into(), r.y.into()),
            p.at((r.right() - 1).into(), (r.bottom() - 1).into()),
        ]
    };
    eq(corners(row(slot, 0)), [0, 0])?;
    eq(corners(row(slot, 1)), [255, 255])?;
    // Nothing under three rows: the pager is drawn only when there is a second page.
    let under = Rect::new(slot.x, slot.y + 3 * 256, slot.w, slot.h - 3 * 256);
    eq(ink_in(&p, under), None)?;
    eq(ui::controls(&app).len(), 0)?;

    let (surface, app, slot) = drawn(&TIMERS);
    let first = page(&surface);
    golden::write_png("target/tmp/timers-four.png".as_ref(), &first).map_err(|e| e.to_string())?;
    let under = Rect::new(slot.x, slot.y + 3 * 256, slot.w, slot.h - 3 * 256);
    let pager = ink_in(&first, under).ok_or("no pager")?;
    eq(under.holds(pager), true)?;
    // Only down is a control on the first page, and it shows the fourth timer alone.
    let controls = ui::controls(&app);
    eq(controls.len(), 1)?;
    crate::tap_last(&surface, controls[0].drawn);
    let second = page(&surface);
    golden::write_png("target/tmp/timers-second.png".as_ref(), &second)
        .map_err(|e| e.to_string())?;
    eq(ink_in(&second, row(slot, 1)), None)?;
    eq(Image::crop(&second, row(slot, 0)).ink().is_some(), true)
}
