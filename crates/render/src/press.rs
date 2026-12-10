//! Presses: every control's pressed look waits in the controller's memory, so a touch only
//! starts the ink. A press uses the fast table; its release is driven in full on the real one.
//! Page updates take their turn between them.

use std::collections::VecDeque;
use std::time::Duration;

use crate::{ControlBox, Controller, Look, Panel, Rect, Update, Waveform, ends_grey};

/// A control that shows a press: where a touch lands, and its two looks.
///
/// Two looks' areas can overlap only where the controls sit side by side with less than 15 px
/// between their drawn boxes. If the looks differ in the shared part, only one of the two
/// waits in memory: the other is loaded at its touch, so its ink starts a load later, and
/// neither is pressed until the other's release has started.
#[derive(Debug, PartialEq, Eq)]
pub struct Control {
    pub boxes: ControlBox,
    pub look: Look,
}

/// One press, on the controller's clock.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PressTiming {
    /// Its place, when it was touched, among the controls that have a look.
    pub control: usize,
    /// When the touch was reported.
    pub touch: Duration,
    /// When the pressed look's waveform started, and when `step` first found it had run:
    /// later than the waveform's end if `step` is called late.
    pub ink: Duration,
    pub shown: Duration,
    pub lift: Duration,
    /// The same for the release.
    pub release_ink: Duration,
    pub released: Duration,
    /// Spent switching tables once one of its looks was the next to show. A switch made
    /// ahead, while it was held or between presses, is not counted.
    pub switching: Duration,
    /// Lifted as a tap, not cancelled.
    pub tapped: bool,
}

struct Slot {
    control: Control,
    /// GC16 when a pixel the press changed ends grey, or an update went over it while held.
    release: Waveform,
    /// The controls whose looks differ from this one's where their areas meet. Of such a
    /// pair only one can wait in memory, or be pressed, at a time.
    clash: Vec<usize>,
    /// Whether it is the pressed look, not the release, that the controller's memory
    /// holds; `None` at first, once a load for a control it clashes with has gone over the
    /// area, and once an update goes over it while it is held.
    memory: Option<bool>,
    /// An update goes over its area, so its looks are out of date: it takes no touch and is
    /// not prepared.
    stale: bool,
    /// The pressed look, not the release, is on the panel or on its way there.
    panel: bool,
    press: Option<Press>,
}

impl Slot {
    fn new(control: Control, top: u8) -> Self {
        let look = &control.look;
        let tops = Panel::flat(top);
        let mut pairs = look.normal.iter().zip(&look.pressed);
        let grey = pairs.any(|(n, p)| ends_grey(n ^ p, *n, tops) != 0);
        let release = if grey { Waveform::Gc16 } else { Waveform::Du };
        let (clash, memory, stale, panel, press) = (Vec::new(), None, false, false, None);
        Slot {
            control,
            release,
            clash,
            memory,
            stale,
            panel,
            press,
        }
    }

    fn under(&self, area: &Rect) -> bool {
        self.control.look.area.intersects(area)
    }
}

/// From the touch until the release starts.
struct Press {
    timing: PressTiming,
    /// The pressed look's waveform has run in full.
    shown: bool,
}

/// The waveform that is running.
enum Running {
    Press(usize),
    Release(PressTiming),
}

/// Decides what the controller does next, one command at a time and never while it is busy.
pub struct Scheduler {
    panel: Panel,
    slots: Vec<Slot>,
    held: Option<usize>,
    /// The table the controller has on.
    fast: bool,
    running: Option<Running>,
    /// Waiting for their turn, oldest first.
    updates: VecDeque<Update>,
    /// The shows still to send for the update whose levels are in memory.
    shows: VecDeque<(Rect, Waveform)>,
    done: VecDeque<PressTiming>,
}

/// `timings` keeps the newest presses, this many.
const KEPT: usize = 32;

impl Scheduler {
    pub fn new(panel: Panel) -> Self {
        Self {
            panel,
            slots: Vec::new(),
            held: None,
            fast: false,
            running: None,
            updates: VecDeque::new(),
            shows: VecDeque::new(),
            done: VecDeque::new(),
        }
    }

    /// The controls on screen once every update given so far is shown, by their boxes. One
    /// whose boxes are as before, with no update over its area, stays as it is, prepared or
    /// pressed. `look` is asked for any other: with a look it is loaded, after the updates
    /// over it; with none it takes no press. One that was pressed is released to the kept
    /// frame.
    ///
    /// Give a change's updates first, then its controls: an update marks the controls it goes
    /// over out of date, and this takes their looks again.
    pub fn set_controls(
        &mut self,
        boxes: &[ControlBox],
        mut look: impl FnMut(&ControlBox) -> Option<Look>,
    ) {
        let old = std::mem::take(&mut self.slots).into_iter().map(Some);
        let mut old: Vec<Option<Slot>> = old.collect();
        // Where each slot that stays has gone.
        let mut moved = vec![None; old.len()];
        for &boxes in boxes {
            let same = |s: &Slot| !s.stale && s.control.boxes == boxes;
            let slot = match old.iter().position(|s| s.as_ref().is_some_and(same)) {
                Some(i) => {
                    moved[i] = Some(self.slots.len());
                    old[i].take()
                }
                None => {
                    let top = self.panel.levels - 1;
                    look(&boxes).map(|look| Slot::new(Control { boxes, look }, top))
                }
            };
            self.slots.extend(slot);
        }
        // One that is gone while pressed stays until its release, out of date.
        for (i, s) in old.into_iter().enumerate() {
            if let Some(s) = s.filter(|s| s.panel) {
                moved[i] = Some(self.slots.len());
                self.slots.push(Slot { stale: true, ..s });
            }
        }
        self.held = self.held.and_then(|i| moved[i]);
        if let Some(Running::Press(i)) = self.running {
            self.running = moved[i].map(Running::Press);
        }
        // Two controls clash unless each one's looks leave the other's area as it is.
        let panel = self.panel;
        let clash = |a: &Look, b: &Look| {
            let same = |la: &[u16], lb: &[u16]| agree(&panel, (a.area, la), (b.area, lb));
            let pressed = same(&a.pressed, &b.normal) && same(&a.normal, &b.pressed);
            !(pressed && same(&a.normal, &b.normal))
        };
        let looks: Vec<&Look> = self.slots.iter().map(|s| &s.control.look).collect();
        let others = |i: usize| (0..looks.len()).filter(move |&j| j != i);
        let clashes = |i: usize| others(i).filter(|&j| clash(looks[i], looks[j])).collect();
        let clashes: Vec<Vec<usize>> = (0..looks.len()).map(clashes).collect();
        for (s, clash) in self.slots.iter_mut().zip(clashes) {
            s.clash = clash;
        }
    }

    /// Queues `update`: it is shown on the real table once no press or release waits, and
    /// again in GC16 for `clear_ghost`. It waits for the release of a pressed control it
    /// goes over. Every control it goes over is out of date and takes no touch until the
    /// next `set_controls`, which must follow. A press there whose ink has not started is
    /// forgotten.
    ///
    /// An update carries no levels. They are read from the kept frame when it is loaded, so
    /// they are as new as every update given so far, not as of this call. A queued update's
    /// own changes may then lie beside a grey that a later update made, and in DU it would
    /// drive that grey. So an update in GC16 makes every queued update it meets GC16. This
    /// is enough because every changed pixel lies inside some update's area. An update
    /// already loaded is never touched: it has read its levels and is on its way out.
    ///
    /// Over a held control, the release shows the kept frame, which already has every queued
    /// update's change. The release is then GC16, and so is any update queued earlier that
    /// meets the control.
    ///
    /// An update that holds queued ones replaces them, and one that a queued update holds is
    /// dropped into it. The waveform is the stronger of the two, and `clear_ghost` of either
    /// stays. Promotion over a replacing update's larger area is conservative: it may make a
    /// queued update GC16 that a smaller area would have left in DU, never the reverse.
    pub fn update(&mut self, mut update: Update) {
        for (i, s) in self.slots.iter_mut().enumerate() {
            if s.under(&update.area) {
                s.stale = true;
                // Held: this update changed the frame its release shows, so the release in
                // memory is out of date. The press left pixels under-driven on the fast table
                // and a DU release skips unchanged pixels, so only GC16 settles them.
                if s.panel {
                    s.memory = None;
                    s.release = Waveform::Gc16;
                    let area = s.control.look.area;
                    for u in self.updates.iter_mut().filter(|u| u.area.intersects(&area)) {
                        u.waveform = Waveform::Gc16;
                    }
                }
                if !s.panel && s.press.take().is_some() && self.held == Some(i) {
                    self.held = None;
                }
            }
        }
        let held = self.updates.iter().position(|q| q.area.holds(update.area));
        if let Some(q) = held.map(|i| &mut self.updates[i]) {
            q.clear_ghost |= update.clear_ghost;
            q.waveform = q.waveform.max(update.waveform);
        } else {
            self.updates.retain(|q| {
                let inside = update.area.holds(q.area);
                if inside {
                    update.clear_ghost |= q.clear_ghost;
                    update.waveform = update.waveform.max(q.waveform);
                }
                !inside
            });
        }
        if update.waveform == Waveform::Gc16 {
            for q in self
                .updates
                .iter_mut()
                .filter(|q| q.area.intersects(&update.area))
            {
                q.waveform = Waveform::Gc16;
            }
        }
        if held.is_none() {
            self.updates.push_back(update);
        }
    }

    /// The first control whose tap box holds `at`, now pressed. One still held is cancelled.
    pub fn touch(&mut self, at: (u16, u16), now: Duration) -> Option<usize> {
        self.cancel(now);
        let holds = |s: &Slot| !s.stale && s.control.boxes.tap.contains(at.0, at.1);
        let i = self.slots.iter().position(holds)?;
        let (control, touch) = (i, now);
        let timing = PressTiming {
            control,
            touch,
            ..Default::default()
        };
        // Touched again before its release starts, a control stays pressed: one press.
        let shown = false;
        self.slots[i].press.get_or_insert(Press { timing, shown });
        self.held = Some(i);
        Some(i)
    }

    /// The finger lifted: a tap.
    pub fn lift(&mut self, now: Duration) {
        self.let_go(now, true);
    }

    /// Released with no tap. The ink is the same.
    pub fn cancel(&mut self, now: Duration) {
        self.let_go(now, false);
    }

    fn let_go(&mut self, now: Duration, tapped: bool) {
        if let Some(p) = self.held.take().and_then(|i| self.slots[i].press.as_mut()) {
            (p.timing.lift, p.timing.tapped) = (now, tapped);
        }
    }

    /// Whether control `i` should look pressed. A press is shown in full even after the
    /// finger lifts.
    fn wants(&self, i: usize) -> bool {
        let press = self.slots[i].press.as_ref();
        press.is_some_and(|p| self.held == Some(i) || !p.shown)
    }

    /// Whether an update still to be shown goes over control `i`'s area.
    fn under_update(&self, i: usize) -> bool {
        self.updates.iter().any(|u| self.slots[i].under(&u.area))
    }

    /// The control to show next: a press before a release, then whichever has waited longest.
    /// A press waits while a control it clashes with is pressed, and for an update over it.
    fn next_show(&self) -> Option<usize> {
        let waiting = (0..self.slots.len()).filter_map(|i| {
            let (s, press) = (&self.slots[i], self.wants(i));
            let p = s.press.as_ref()?;
            let since = if press { p.timing.touch } else { p.timing.lift };
            let clash = s.clash.iter().any(|&j| self.slots[j].panel);
            let free = !press || !(clash || self.under_update(i));
            (s.panel != press && free).then_some((!press, since, i))
        });
        waiting.min().map(|(.., i)| i)
    }

    /// A control whose next look is not in memory and can go there without spoiling one
    /// that is, the held control first. A pressed look is not loaded while it is out of date
    /// or an update is still to be shown over it.
    fn to_prepare(&self) -> Option<usize> {
        let waits = |i: usize| self.slots[i].memory == Some(!self.slots[i].panel);
        let may = |i: usize| {
            let s = &self.slots[i];
            s.panel || !(s.stale || self.under_update(i))
        };
        let free = |i: usize| !self.slots[i].clash.iter().any(|&j| waits(j));
        let mut all = self.held.into_iter().chain(0..self.slots.len());
        all.find(|&i| may(i) && !waits(i) && free(i))
    }

    fn load<C: Controller>(
        &mut self,
        c: &mut C,
        i: usize,
        press: bool,
        shown: &[u16],
    ) -> Result<bool, C::Error> {
        let look = &self.slots[i].control.look;
        if press {
            c.load(look.area, look.area, &look.pressed)?;
        } else {
            // A release shows the page as it is when the finger lifts.
            c.load(look.area, self.panel.screen(), shown)?;
        }
        for j in self.slots[i].clash.clone() {
            self.slots[j].memory = None;
        }
        self.slots[i].memory = Some(press);
        Ok(true)
    }

    fn table<C: Controller>(&mut self, c: &mut C, fast: bool) -> Result<bool, C::Error> {
        c.fast_table(fast)?;
        self.fast = fast;
        Ok(true)
    }

    /// The next thing for the controller, if it is free: one table switch, load or show.
    /// Returns whether it did anything.
    ///
    /// `shown` is the kept frame's levels, which a whole-screen update and every release load.
    pub fn step<C: Controller>(&mut self, c: &mut C, shown: &[u16]) -> Result<bool, C::Error> {
        if c.busy() {
            return Ok(false);
        }
        if let Some((area, waveform)) = self.shows.pop_front() {
            c.show(area, waveform)?;
            return Ok(true);
        }
        let now = c.now();
        match self.running.take() {
            Some(Running::Press(i)) => {
                if let Some(p) = &mut self.slots[i].press {
                    (p.timing.shown, p.shown) = (now, true);
                }
            }
            Some(Running::Release(timing)) => {
                self.done.truncate(KEPT - 1);
                self.done.push_front(PressTiming {
                    released: now,
                    ..timing
                });
            }
            None => {}
        }

        if let Some(i) = self.next_show() {
            // A press is on the fast table, a release on the real one.
            let press = self.wants(i);
            if self.fast != press {
                self.table(c, press)?;
                if let Some(p) = &mut self.slots[i].press {
                    p.timing.switching += c.now() - now;
                }
                return Ok(true);
            }
            if self.slots[i].memory != Some(press) {
                return self.load(c, i, press, shown);
            }
            let s = &mut self.slots[i];
            // `next_show` gives only a control with a press.
            let Some(p) = &mut s.press else {
                return Ok(false);
            };
            let waveform = if press { Waveform::Du } else { s.release };
            c.show(s.control.look.area, waveform)?;
            s.panel = press;
            if press {
                p.timing.ink = c.now();
                self.running = Some(Running::Press(i));
            } else {
                // The release ends the press: its timing goes with the waveform.
                p.timing.release_ink = c.now();
                self.running = s.press.take().map(|p| Running::Release(p.timing));
            }
            return Ok(true);
        }

        // A held control's release is made ready: the real table, then the frame under it.
        if self.fast && self.held.is_some_and(|i| self.slots[i].panel) {
            return self.table(c, false);
        }
        // The oldest update, once no control under it is pressed. Nothing comes between its
        // load and its shows.
        let pressed = |u: &Update| self.slots.iter().any(|s| s.panel && s.under(&u.area));
        if let Some(u) = self.updates.front().filter(|u| !pressed(u)) {
            if self.fast {
                return self.table(c, false);
            }
            c.load(u.area, self.panel.screen(), shown)?;
            let ghost = u.clear_ghost.then_some(Waveform::Gc16);
            let shows = [Some(u.waveform), ghost].into_iter().flatten();
            self.shows.extend(shows.map(|waveform| (u.area, waveform)));
            self.updates.pop_front();
            return Ok(true);
        }
        if let Some(i) = self.to_prepare() {
            return self.load(c, i, !self.slots[i].panel, shown);
        }
        // Between presses the fast table waits.
        if !self.fast && self.slots.iter().all(|s| s.press.is_none()) {
            return self.table(c, true);
        }
        Ok(false)
    }

    /// Nothing is pressed or on its way, every update is shown, every pressed look that can
    /// wait in memory does, and the fast table is on.
    pub fn settled(&self) -> bool {
        let idle = self.running.is_none() && self.slots.iter().all(|s| s.press.is_none());
        idle && self.updates.is_empty() && self.fast && self.to_prepare().is_none()
    }

    /// The presses that have finished since the last call, oldest first.
    pub fn timings(&mut self) -> Vec<PressTiming> {
        std::mem::take(&mut self.done).into_iter().rev().collect()
    }
}

/// Whether the packed levels of two areas are the same where the areas meet.
fn agree(panel: &Panel, (a, la): (Rect, &[u16]), (b, lb): (Rect, &[u16])) -> bool {
    let Some(both) = a.overlap(&b) else {
        return true;
    };
    let row = |area: Rect, y: u16| panel.words_at(area, both.x, y, both.w);
    (both.y..both.bottom()).all(|y| la[row(a, y)] == lb[row(b, y)])
}
