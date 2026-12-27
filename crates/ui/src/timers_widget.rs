//! The timers widget's rows: what each of the state's timers reads now, given to the app when
//! it differs.

use localepack::Strings;
use slint::{ComponentHandle, Model, ModelRc, VecModel};

use crate::dashboard::Seen;
use crate::slots::Layout;
use crate::timers::{self, Phase};
use crate::{App, TimerRow, TimerRows};

/// The rows as the app was last given them.
#[derive(Default)]
pub struct Shown {
    rows: Vec<TimerRow>,
    dirty: bool,
}

impl Shown {
    /// Takes what the timers read at `seen.now`, none when `layout` has no timers widget or
    /// before a state and a clock reading, and says whether that differs from what it held.
    pub fn update(&mut self, seen: &Seen, layout: &Layout, pack: Option<Strings<'_>>) -> bool {
        let at = seen.state.zip(seen.now).filter(|_| layout.has_timers());
        let rows: Vec<TimerRow> = at
            .into_iter()
            .flat_map(|(state, now)| timers::rows(state.timers, now.seconds(), pack))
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
            .collect();
        let changed = rows != self.rows;
        if changed {
            (self.rows, self.dirty) = (rows, true);
        }
        changed
    }

    /// Gives the app the rows `update` kept since the last time: only those that differ, while
    /// their count stands.
    pub fn apply(&mut self, app: &App) {
        if !std::mem::take(&mut self.dirty) {
            return;
        }
        let say = app.global::<TimerRows>();
        let model = say.get_rows();
        if model.row_count() != self.rows.len() {
            say.set_rows(ModelRc::new(VecModel::from(self.rows.clone())));
            return;
        }
        for (at, row) in self.rows.iter().enumerate() {
            if model.row_data(at).as_ref() != Some(row) {
                model.set_row_data(at, row.clone());
            }
        }
    }
}
