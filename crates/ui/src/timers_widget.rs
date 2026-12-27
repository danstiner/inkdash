//! The timers widget's rows: what each of the state's timers reads now, given to the app when
//! it differs.

use localepack::Strings;
use slint::{ComponentHandle, ModelRc, VecModel};

use crate::dashboard::Seen;
use crate::slots::Layout;
use crate::timers::{self, Phase};
use crate::{App, TimerRow, TimerRows, WidgetKind};

/// The rows as the app was last given them.
#[derive(Default)]
pub struct Rows {
    rows: Vec<TimerRow>,
    stale: bool,
}

impl Rows {
    /// Takes what the timers read at `seen.now`, none when `layout` has no timers widget or
    /// before a state and a clock reading, and says whether that differs from what it held.
    pub fn update(&mut self, seen: &Seen, layout: &Layout, pack: Option<Strings<'_>>) -> bool {
        let state = seen.state.filter(|_| on(layout));
        let rows: Vec<TimerRow> = match (state, seen.now) {
            (Some(state), Some(now)) => timers::rows(state.timers, now.seconds(), pack)
                .map(|row| {
                    let (first, second, lines) = row.left.pieces();
                    TimerRow {
                        name: row.name.into(),
                        first: first.into(),
                        second: second.into(),
                        lines,
                        finished: row.phase == Phase::Finished,
                    }
                })
                .collect(),
            _ => Vec::new(),
        };
        let changed = rows != self.rows;
        if changed {
            (self.rows, self.stale) = (rows, true);
        }
        changed
    }

    /// Gives the app the rows `update` kept since the last time, and brings the page back to
    /// the last one when the timers no longer reach it.
    pub fn apply(&mut self, app: &App) {
        if !std::mem::take(&mut self.stale) {
            return;
        }
        let say = app.global::<TimerRows>();
        say.set_rows(ModelRc::new(VecModel::from(self.rows.clone())));
        if say.get_page() > say.get_pages() {
            say.set_page(say.get_pages());
        }
    }
}

/// Whether `layout` draws the timers in some slot.
pub fn on(layout: &Layout) -> bool {
    layout.widgets.contains(&WidgetKind::Timers)
}
