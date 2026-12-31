//! The actions widget's switches: a tap asks the add-on for the other state, and the button
//! shows that state, and takes no press, until the request ends. `dashboard::show` gives the
//! widget its buttons.

use std::cell::Cell;
use std::rc::Rc;

use protocol::RequestKind;
use slint::ComponentHandle;

use crate::{ActionButtons, App};

pub struct Shown {
    /// The switch tapped since the last poll, by its id, and the state it was not drawn in: the
    /// tap was on the widget as drawn, which a newer state may no longer be.
    tapped: Rc<Cell<Option<(u32, bool)>>>,
    asked: Option<(u32, bool)>,
    /// The switch whose request has not ended, and the state asked for.
    pending: Option<(u32, bool)>,
}

impl Shown {
    /// Listens to `app`'s switches.
    pub fn new(app: &App) -> Self {
        let tapped = Rc::new(Cell::new(None));
        let heard = Rc::clone(&tapped);
        app.global::<ActionButtons>()
            .on_switched(move |id, on| heard.set(Some((id as u32, on))));
        Shown {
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

    /// The request of `kind` ended, by its response or without one: the switch that waited
    /// lets go, whatever the result. Says whether one did, which the next `apply` shows.
    pub fn ended(&mut self, kind: RequestKind) -> bool {
        matches!(kind, RequestKind::SetSwitch { .. }) && self.pending.take().is_some()
    }

    /// Serves the tap: asks for the state the tapped switch was not drawn in, with `request`,
    /// which says whether it could be made. Returns whether a switch now waits.
    pub fn update(&mut self, request: &mut impl FnMut(RequestKind) -> bool) -> bool {
        let Some((id, on)) = self.asked.take().filter(|_| self.pending.is_none()) else {
            return false;
        };
        if request(RequestKind::SetSwitch { id, on }) {
            self.pending = Some((id, on));
        }
        self.pending.is_some()
    }

    /// Gives `app` the switch that waits, or none.
    pub fn apply(&self, app: &App) {
        let say = app.global::<ActionButtons>();
        let (id, on) = self.pending.unwrap_or_default();
        say.set_pending(self.pending.is_some());
        say.set_pending_id(id as i32);
        say.set_pending_on(on);
    }
}
