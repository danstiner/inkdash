//! Presses: every control's pressed look waits in the controller's memory, so a touch only
//! starts the ink. A press uses the fast table; its release is driven in full on the real one.
//! Page updates take their turn between them.

use std::collections::VecDeque;
use std::time::Duration;

use crate::{ControlBox, Controller, Look, Panel, Rect, Update, Waveform};

/// A control that shows a press: where a touch lands, and its look.
///
/// Controls with a look never overlap, so each one's area of the controller's memory is its own.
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
    /// Whether it is the pressed look, not the release, that the controller's memory
    /// holds; `None` at first, and once an update goes over it while it is held.
    memory: Option<bool>,
    /// An update goes over its area, so its looks are out of date: it takes no touch and is
    /// not prepared.
    stale: bool,
    /// The pressed look, not the release, is on the panel or on its way there.
    panel: bool,
    press: Option<Press>,
}

impl Slot {
    fn new(control: Control) -> Self {
        let release = control.look.release;
        let (memory, stale, panel, press) = (None, false, false, None);
        Slot {
            control,
            release,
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
    /// See `bare()`: how many controls had no look.
    bare: (usize, usize),
}

/// The two frames a load reads: the kept one, and the pressed one.
#[derive(Clone, Copy)]
struct Frames<'a> {
    shown: &'a [u16],
    pressed: &'a [u16],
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
            done: VecDeque::with_capacity(KEPT),
            bare: (0, 0),
        }
    }

    /// The controls on screen once every update given so far is shown, by their boxes. One
    /// whose boxes are as before, with no update over its area, stays as it is, prepared or
    /// pressed. `look` is asked for any other, which lays its pressed look into the pressed
    /// frame: with a look it is loaded, after the updates over it; with none it takes no
    /// press. One that was pressed is released to the kept frame.
    ///
    /// A new control whose drawn box, on the grid, overlaps one that stays or one placed
    /// before it is not asked: it has no look. Stale slots do not count; a new control waits, unloaded, for a stale one it overlaps that is still pressed on the panel. Looks are laid down
    /// at their own places, so overlapping ones would spoil each other.
    ///
    /// Give a change's updates first, then its controls: an update marks the controls it goes
    /// over out of date, and this takes their looks again.
    pub fn set_controls(
        &mut self,
        boxes: &[ControlBox],
        mut look: impl FnMut(&ControlBox) -> Option<Look>,
    ) {
        let mut old: Vec<Option<Slot>> = std::mem::take(&mut self.slots)
            .into_iter()
            .map(Some)
            .collect();
        // Where each slot that stays has gone, among the boxes.
        let mut moved = vec![None; old.len()];
        let mut placed: Vec<Option<Slot>> = boxes.iter().map(|_| None).collect();
        let mut taken = Vec::new();
        for (b, &boxes) in boxes.iter().enumerate() {
            let same = |s: &Slot| !s.stale && s.control.boxes == boxes;
            if let Some(i) = old.iter().position(|s| s.as_ref().is_some_and(same)) {
                moved[i] = Some(b);
                placed[b] = old[i].take();
                taken.push(boxes.drawn.aligned(&self.panel));
            }
        }
        self.bare = (0, 0);
        for (b, &boxes) in boxes.iter().enumerate() {
            if placed[b].is_some() {
                continue;
            }
            let area = boxes.drawn.aligned(&self.panel);
            if taken.iter().any(|t| t.intersects(&area)) {
                self.bare.0 += 1;
            } else if let Some(look) = look(&boxes) {
                taken.push(area);
                placed[b] = Some(Slot::new(Control { boxes, look }));
            } else {
                self.bare.1 += 1;
            }
        }
        let place: Vec<usize> = placed
            .iter()
            .scan(0, |n, s| {
                let at = *n;
                *n += usize::from(s.is_some());
                Some(at)
            })
            .collect();
        self.slots = placed.into_iter().flatten().collect();
        // One that is gone while pressed stays until its release, out of date.
        for (i, s) in old.into_iter().enumerate() {
            if let Some(s) = s.filter(|s| s.panel) {
                moved[i] = Some(self.slots.len());
                self.slots.push(Slot { stale: true, ..s });
            } else if let Some(b) = moved[i] {
                moved[i] = Some(place[b]);
            }
        }
        self.held = self.held.and_then(|i| moved[i]);
        if let Some(Running::Press(i)) = self.running {
            self.running = moved[i].map(Running::Press);
        }
    }

    /// Of the last `set_controls`, how many controls have no look: the first count overlap a
    /// control placed before them, the second had nothing to redraw when pressed.
    pub fn bare(&self) -> (usize, usize) {
        self.bare
    }

    /// Queues `update`: it is shown on the real table once no press or release waits, and
    /// again in GC16 for `clear_ghost`. It waits for the release of a pressed control it
    /// goes over. Every control it goes over is out of date and takes no touch until the
    /// next `set_controls`, which must follow. A press there whose ink has not started is
    /// forgotten.
    ///
    /// Its levels are read from the kept frame when it is loaded, so an earlier DU update can
    /// read a grey that a later change made. So a GC16 update makes every queued update it
    /// meets GC16. That is enough because every pixel a change alters lies inside one of its
    /// update areas, and because a caller gives all of a change's updates before the next
    /// `step`: an update already loaded is never touched.
    ///
    /// Over a held control it makes the release GC16, and each queued update that meets the
    /// control: the release shows the kept frame, which already has their changes.
    ///
    /// An update that holds queued ones replaces them, and one that a queued update holds is
    /// dropped into it, with the stronger waveform and the `clear_ghost` of either. Promotion
    /// over a replacing update's larger area is conservative.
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

    /// Whether a stale control that overlaps control `i`'s area is still pressed on the panel:
    /// its release will load and show over the overlap, so nothing of `i` goes into memory yet.
    fn behind(&self, i: usize) -> bool {
        let area = self.slots[i].control.look.area;
        let held = |(j, s): (usize, &Slot)| j != i && s.stale && s.panel && s.under(&area);
        self.slots.iter().enumerate().any(held)
    }

    /// The control to show next: a press before a release, then whichever has waited longest.
    /// A press waits for an update over it.
    fn next_show(&self) -> Option<usize> {
        let waiting = (0..self.slots.len()).filter_map(|i| {
            let (s, press) = (&self.slots[i], self.wants(i));
            let p = s.press.as_ref()?;
            let since = if press { p.timing.touch } else { p.timing.lift };
            let free = !press || !(self.under_update(i) || self.behind(i));
            (s.panel != press && free).then_some((!press, since, i))
        });
        waiting.min().map(|(.., i)| i)
    }

    /// A control whose next look is not in memory, the held control first. A pressed look is
    /// not loaded while it is out of date or an update is still to be shown over it.
    fn to_prepare(&self) -> Option<usize> {
        let waits = |i: usize| self.slots[i].memory == Some(!self.slots[i].panel);
        let may = |i: usize| {
            let s = &self.slots[i];
            s.panel || !(s.stale || self.under_update(i) || self.behind(i))
        };
        let mut all = self.held.into_iter().chain(0..self.slots.len());
        all.find(|&i| may(i) && !waits(i))
    }

    /// Loads control `i`'s box: its pressed look from the pressed frame, or the page as it is
    /// from the kept frame.
    fn load<C: Controller>(
        &mut self,
        c: &mut C,
        i: usize,
        press: bool,
        frames: Frames,
    ) -> Result<bool, C::Error> {
        let area = self.slots[i].control.look.area;
        let from = if press { frames.pressed } else { frames.shown };
        c.load(area, self.panel.screen(), from)?;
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
    /// `shown` is the kept frame's levels, which every update and release loads; `pressed` the
    /// pressed frame's, from which a press loads its look.
    pub fn step<C: Controller>(
        &mut self,
        c: &mut C,
        shown: &[u16],
        pressed: &[u16],
    ) -> Result<bool, C::Error> {
        let frames = Frames { shown, pressed };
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
                return self.load(c, i, press, frames);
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
            return self.load(c, i, !self.slots[i].panel, frames);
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

    /// Appends the presses that have finished since the last call to `out`, oldest first. The
    /// queue keeps its buffer, so this allocates only if `out` has to grow.
    pub fn drain_timings(&mut self, out: &mut Vec<PressTiming>) {
        out.extend(self.done.drain(..).rev());
    }

    /// `drain_timings` into a new `Vec`.
    pub fn timings(&mut self) -> Vec<PressTiming> {
        let mut out = Vec::new();
        self.drain_timings(&mut out);
        out
    }
}
