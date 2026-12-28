//! The timers widget's rows: what each of the state's timers reads now, given to the app when
//! it differs, and the requests its marks make: pause or resume, and dismiss. A mark waits,
//! shown pressed, until its request ends; the timer changes with the state the add-on sends.

use std::cell::Cell;
use std::rc::Rc;

use localepack::Strings;
use protocol::RequestKind;
use slint::{ComponentHandle, Model, ModelRc, VecModel};

use crate::dashboard::Seen;
use crate::timers::{self, Phase};
use crate::{App, TimerRow, TimerRows};

/// A tap on a row's mark, by the row's place in the rows as drawn.
#[derive(Clone, Copy)]
enum Ask {
    Toggle(usize),
    Dismiss(usize),
}

/// The rows as the app was last given them.
pub struct Shown {
    rows: Vec<TimerRow>,
    /// Each row's timer.
    ids: Vec<u16>,
    dirty: bool,
    tapped: Rc<Cell<Option<Ask>>>,
    /// The tap this poll's `update` serves.
    asked: Option<Ask>,
    /// The request under way.
    pending: Option<RequestKind>,
}

impl Shown {
    /// Listens to the taps on `app`'s marks.
    pub fn new(app: &App) -> Self {
        let tapped = Rc::new(Cell::new(None));
        let say = app.global::<TimerRows>();
        let hear = |ask: fn(usize) -> Ask| {
            let tapped = Rc::clone(&tapped);
            move |row: i32| tapped.set(usize::try_from(row).ok().map(ask))
        };
        say.on_toggled(hear(Ask::Toggle));
        say.on_dismissed(hear(Ask::Dismiss));
        Shown {
            rows: Vec::new(),
            ids: Vec::new(),
            dirty: false,
            tapped,
            asked: None,
            pending: None,
        }
    }

    /// Takes the tap since the last call for this poll's `update`, and says whether there was
    /// one. Every poll calls it, so a tap whose poll made no `update` is dropped by the next.
    pub fn asked(&mut self) -> bool {
        self.asked = self.tapped.take();
        self.asked.is_some()
    }

    /// The request of `kind` ended, by its response or without one: the mark that waited lets
    /// go, whatever the result. Says whether one did, which the next `update` shows.
    pub fn ended(&mut self, kind: RequestKind) -> bool {
        let let_go = self.pending == Some(kind);
        if let_go {
            self.pending = None;
        }
        let_go
    }

    /// Serves what a tap asked with `request`, which says whether it could be made, then takes
    /// what the timers read at `seen.now`, none when they are not `drawn` (the dashboard has no
    /// timers widget and no cooking page is open) or before a state and a clock reading. Says
    /// whether that differs from what it held.
    pub fn update(
        &mut self,
        seen: &Seen,
        drawn: bool,
        pack: Option<Strings<'_>>,
        request: &mut impl FnMut(RequestKind) -> bool,
    ) -> bool {
        // The tap was on the rows as drawn, which are the rows as kept until now.
        if let Some(ask) = self.asked.take()
            && self.pending.is_none()
        {
            let (Ask::Toggle(row) | Ask::Dismiss(row)) = ask;
            let kind = self.ids.get(row).map(|&id| match ask {
                Ask::Dismiss(_) => RequestKind::Dismiss { id },
                Ask::Toggle(_) if self.rows[row].paused => RequestKind::Resume { id },
                Ask::Toggle(_) => RequestKind::Pause { id },
            });
            self.pending = kind.filter(|&kind| request(kind));
        }
        let at = seen.state.zip(seen.now).filter(|_| drawn);
        let timers = at
            .into_iter()
            .flat_map(|(state, now)| timers::rows(state.timers, now.seconds(), pack));
        let (mut rows, mut ids) = (Vec::new(), Vec::new());
        for row in timers {
            let id = row.id;
            let (first, second, lines) = row.left.pieces();
            let toggling = [RequestKind::Pause { id }, RequestKind::Resume { id }];
            rows.push(TimerRow {
                name: row.name.into(),
                first: first.into(),
                second: second.into(),
                lines,
                paused: row.phase == Phase::Paused,
                finished: row.phase == Phase::Finished,
                toggling: self.pending.is_some_and(|kind| toggling.contains(&kind)),
                dismissing: self.pending == Some(RequestKind::Dismiss { id }),
            });
            ids.push(id);
        }
        let changed = rows != self.rows;
        if changed {
            (self.rows, self.dirty) = (rows, true);
        }
        self.ids = ids;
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
