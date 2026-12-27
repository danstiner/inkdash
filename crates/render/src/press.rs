//! Presses: every control's pressed look waits in the controller's memory, so a touch only
//! starts the ink. A press uses the fast table; its release is DU on the real one, as the box
//! is black and white from the press. Page updates take their turn between them.

use std::collections::VecDeque;
use std::time::Duration;

use crate::{ControlBox, Controller, DuAreas, Look, Panel, Rect, Update, Waveform};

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
    /// DU, or GC16 once a GC16 update went over it while held (or its box could not be made
    /// black and white).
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
        let release = Waveform::Du;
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
    /// `set_controls`' working lists, kept so a page turn allocates nothing.
    scratch: Scratch,
    held: Option<usize>,
    /// The table the controller has on.
    fast: bool,
    running: Option<Running>,
    /// Waiting for their turn, oldest first.
    updates: VecDeque<Update>,
    /// The one update waiting is the whole screen, and its levels are in memory already.
    loaded: bool,
    /// The shows still to send for the update whose levels are in memory.
    shows: VecDeque<(Rect, Waveform)>,
    done: VecDeque<PressTiming>,
    /// See `bare()`: how many controls had no look.
    bare: (usize, usize),
    /// What the panel shows with DU since it last had a GC16.
    du: DuAreas,
    /// The press whose ink started in the last `step`: its control and the box that is black and
    /// white from now (`take_inked`).
    inked: Option<(usize, Rect)>,
}

/// The lists `set_controls` builds, each made at start with room for `MAX_CONTROLS`.
struct Scratch {
    old: Vec<Option<Slot>>,
    moved: Vec<Option<usize>>,
    placed: Vec<Option<Slot>>,
    taken: Vec<Rect>,
    place: Vec<usize>,
}

/// The two frames a load reads: the kept one, and the pressed one.
#[derive(Clone, Copy)]
struct Frames<'a> {
    shown: &'a [u16],
    pressed: &'a [u16],
}

/// `timings` keeps the newest presses, this many.
pub const KEPT: usize = 32;

/// Updates waiting at once. A change gives one update for each area its pixels differ in, and
/// the pipeline sends the whole screen once they cover half of it, so a page's controls and
/// text areas bound it: the busiest page has 32 controls. At the cap the queue becomes one
/// whole-screen GC16 update (`Scheduler::update`), which shows every pixel any of them would.
pub(crate) const MAX_UPDATES: usize = 32;

/// Controls at once, stale ones held over for their release included: the busiest page has 32,
/// doubled for a page change beside a press on the last. Past it a new control gets no look
/// and counts in `bare`; one pressed on the panel always keeps its slot.
const MAX_CONTROLS: usize = 64;

/// The shows of the one update in memory: its waveform, and a ghost-clearing GC16. `step`
/// sends both before it loads another.
pub(crate) const MAX_SHOWS: usize = 2;

impl Scratch {
    fn empty() -> Self {
        Self {
            old: Vec::new(),
            moved: Vec::new(),
            placed: Vec::new(),
            taken: Vec::new(),
            place: Vec::new(),
        }
    }
}

impl Scheduler {
    pub fn new(panel: Panel) -> Self {
        Self {
            panel,
            slots: Vec::with_capacity(MAX_CONTROLS),
            scratch: Scratch {
                old: Vec::with_capacity(MAX_CONTROLS),
                moved: Vec::with_capacity(MAX_CONTROLS),
                placed: Vec::with_capacity(MAX_CONTROLS),
                taken: Vec::with_capacity(MAX_CONTROLS),
                place: Vec::with_capacity(MAX_CONTROLS),
            },
            held: None,
            fast: false,
            running: None,
            updates: VecDeque::with_capacity(MAX_UPDATES),
            loaded: false,
            shows: VecDeque::with_capacity(MAX_SHOWS),
            done: VecDeque::with_capacity(KEPT),
            bare: (0, 0),
            du: DuAreas::new(&panel),
            inked: None,
        }
    }

    /// The areas of the panel shown with DU since they last had a GC16, as `step` sent them.
    pub fn du_areas(&self) -> &DuAreas {
        &self.du
    }

    /// Appends to `out` the area of every update still to be shown, those loaded included: a
    /// DU one among them is recorded in `du_areas` only once it is shown.
    pub(crate) fn pending_areas(&self, out: &mut Vec<Rect>) {
        out.extend(self.updates.iter().map(|u| u.area));
        out.extend(self.shows.iter().map(|(area, _)| *area));
    }

    /// The press whose ink `step` started, once: its control, and the box of it that is black
    /// and white from now on, which the caller makes the kept frame (`Pipeline::black_and_white`)
    /// before the next `step` or any draw. A press forgotten before its ink never gives one.
    pub fn take_inked(&mut self) -> Option<(usize, Rect)> {
        self.inked.take()
    }

    /// Whether a control still pressed on the panel inked `area`: its box stays black and white
    /// until the release, whatever the page now draws there.
    pub fn inked(&self, area: &Rect) -> bool {
        let inked = |s: &Slot| {
            let look = s.control.look.area;
            s.panel && s.control.boxes.drawn.overlap(&look).as_ref() == Some(area)
        };
        self.slots.iter().any(inked)
    }

    /// Control `i`'s release is GC16: its box could not be made black and white, so the kept
    /// frame it shows may hold greys.
    pub fn release_in_gc16(&mut self, i: usize) {
        self.slots[i].release = Waveform::Gc16;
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
        let all = boxes;
        let Scratch {
            mut old,
            mut moved,
            mut placed,
            mut taken,
            mut place,
        } = std::mem::replace(&mut self.scratch, Scratch::empty());
        old.extend(self.slots.drain(..).map(Some));
        // Where each slot that stays has gone, among the boxes.
        moved.extend(old.iter().map(|_| None));
        // Controls past the cap are not looked at: they are the last of the page, and the
        // slots of controls pressed on the panel, held over below, come first.
        let boxes = &boxes[..boxes.len().min(MAX_CONTROLS)];
        placed.extend(boxes.iter().map(|_| None));
        for (b, &boxes) in boxes.iter().enumerate() {
            let same = |s: &Slot| !s.stale && s.control.boxes == boxes;
            if let Some(i) = old.iter().position(|s| s.as_ref().is_some_and(same)) {
                moved[i] = Some(b);
                placed[b] = old[i].take();
                taken.push(boxes.drawn.aligned(&self.panel));
            }
        }
        // A pressed control that is gone stays until its release, so its slot is kept.
        let held_over = old.iter().flatten().filter(|s| s.panel).count();
        let mut room = MAX_CONTROLS - held_over - placed.iter().flatten().count();
        self.bare = (0, 0);
        for (b, &boxes) in boxes.iter().enumerate() {
            if placed[b].is_some() {
                continue;
            }
            let area = boxes.drawn.aligned(&self.panel);
            if taken.iter().any(|t| t.intersects(&area)) {
                self.bare.0 += 1;
            } else if room > 0
                && let Some(look) = look(&boxes)
            {
                room -= 1;
                taken.push(area);
                placed[b] = Some(Slot::new(Control { boxes, look }));
            } else {
                self.bare.1 += 1;
            }
        }
        self.bare.1 += all.len() - boxes.len();
        place.extend(placed.iter().scan(0, |n, s| {
            let at = *n;
            *n += usize::from(s.is_some());
            Some(at)
        }));
        self.slots.extend(placed.drain(..).flatten());
        // One that is gone while pressed stays until its release, out of date.
        for (i, s) in old.drain(..).enumerate() {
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
        moved.clear();
        taken.clear();
        place.clear();
        self.scratch = Scratch {
            old,
            moved,
            placed,
            taken,
            place,
        };
    }

    /// Of the last `set_controls`, how many controls have no look: the first count overlap a
    /// control placed before them, the second had nothing to redraw when pressed.
    pub fn bare(&self) -> (usize, usize) {
        self.bare
    }

    /// Queues `update`: it is shown on the real table once no press or release waits, and
    /// again in GC16 for `clear_ghost`. It waits for the release of a pressed control it
    /// goes over, unless it is that release (`releases`). Every control it goes over is out
    /// of date and takes no touch until the next `set_controls`, which must follow. A press
    /// there whose ink has not started is forgotten.
    ///
    /// Its levels are read from the kept frame when it is loaded, so an earlier DU update can
    /// read a grey that a later change made. So a GC16 update makes every queued update it
    /// meets GC16. That is enough because every pixel a change alters lies inside one of its
    /// update areas, and because a caller gives all of a change's updates before the next
    /// `step`: an update already loaded is never touched.
    ///
    /// A GC16 update over a held control makes the release GC16, and each queued update that
    /// meets the control: the release shows the kept frame, which already has their changes. A
    /// DU one leaves the release DU, as the kept frame is black and white over the box.
    ///
    /// An update that holds queued ones replaces them, and one that a queued update holds is
    /// dropped into it, with the stronger waveform and the `clear_ghost` of either. Promotion
    /// over a replacing update's larger area is conservative.
    ///
    /// At `MAX_UPDATES` waiting, an update no queued one holds becomes the whole screen in GC16,
    /// which then replaces them all and keeps their `clear_ghost`. Nothing is dropped: the
    /// whole screen is loaded from the kept frame when its turn comes, so it shows every
    /// pixel the updates it replaces would, and controls under it are marked out of date as
    /// under any update.
    pub fn update(&mut self, update: Update) {
        self.loaded = false;
        self.queue(update);
    }

    /// Whether a stream may put a turn into the controller's memory now: no update has been
    /// loaded and still waits for its shows, which a load would spoil.
    pub fn open(&self) -> bool {
        self.shows.is_empty()
    }

    /// Whether an update still waits for a command of its own: its load, or a show.
    pub fn waiting(&self) -> bool {
        !(self.updates.is_empty() && self.shows.is_empty())
    }

    /// `update` for the whole screen, whose levels a stream has put into the controller's memory
    /// already, as `Controller::stream` says: its load is skipped when its turn comes. Give it
    /// right after the stream, with no `step` between. Any other update given after it makes
    /// the load happen as it did, from the kept frame as it is by then.
    pub fn update_loaded(&mut self, update: Update) {
        let screen = self.panel.screen();
        self.loaded = false;
        let queued = self.queue(update);
        self.loaded = queued && self.updates.back().is_some_and(|u| u.area == screen);
    }

    /// Queues `update` as `update` says, and returns whether it is a queue entry of its own.
    fn queue(&mut self, mut update: Update) -> bool {
        let absorbed = self.updates.iter().any(|q| q.area.holds(update.area));
        if self.updates.len() == MAX_UPDATES && !absorbed {
            update.area = self.panel.screen();
            update.waveform = Waveform::Gc16;
        }
        for (i, s) in self.slots.iter_mut().enumerate() {
            if s.under(&update.area) {
                s.stale = true;
                // Held: this update changed the frame its release shows, so the release in
                // memory is out of date. A DU update ends black and white in the box, which a
                // DU release shows; one that may end grey needs a GC16 release.
                if s.panel {
                    s.memory = None;
                    if update.waveform == Waveform::Gc16 {
                        s.release = Waveform::Gc16;
                        let area = s.control.look.area;
                        for u in self.updates.iter_mut().filter(|u| u.area.intersects(&area)) {
                            u.waveform = Waveform::Gc16;
                        }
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
        held.is_none()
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

    /// Whether `update` is the release of every control pressed under it: none is still to
    /// look pressed, and a GC16 over a control's whole area shows the page there as its
    /// release would.
    fn releases(&self, update: &Update) -> bool {
        let gc16 = update.waveform == Waveform::Gc16;
        let pressed = |i: &usize| self.slots[*i].panel && self.slots[*i].under(&update.area);
        (0..self.slots.len())
            .filter(pressed)
            .all(|i| gc16 && !self.wants(i) && update.area.holds(self.slots[i].control.look.area))
    }

    /// The control to show next: a press before a release, then whichever has waited longest.
    /// A press waits for an update over it, and a release for the oldest update when that
    /// is its release.
    fn next_show(&self) -> Option<usize> {
        let front = self.updates.front();
        let waiting = (0..self.slots.len()).filter_map(|i| {
            let (s, press) = (&self.slots[i], self.wants(i));
            let p = s.press.as_ref()?;
            let since = if press { p.timing.touch } else { p.timing.lift };
            let free = if press {
                !(self.under_update(i) || self.behind(i))
            } else {
                !front.is_some_and(|u| s.under(&u.area) && self.releases(u))
            };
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
        c.load_look(area, self.panel.screen(), from)?;
        self.slots[i].memory = Some(press);
        Ok(true)
    }

    /// `area` was sent to the panel with `waveform`.
    fn shown(&mut self, area: Rect, waveform: Waveform) {
        match waveform {
            Waveform::Du => self.du.du(area),
            Waveform::Gc16 => self.du.gc16(area),
        }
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
            self.shown(area, waveform);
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
            let (area, drawn) = (s.control.look.area, s.control.boxes.drawn);
            c.show(area, waveform)?;
            s.panel = press;
            if press {
                p.timing.ink = c.now();
                self.running = Some(Running::Press(i));
                self.inked = drawn.overlap(&area).map(|b| (i, b));
            } else {
                // The release ends the press: its timing goes with the waveform.
                p.timing.release_ink = c.now();
                self.running = s.press.take().map(|p| Running::Release(p.timing));
            }
            self.shown(area, waveform);
            return Ok(true);
        }

        // A held control's release is made ready: the real table, then the frame under it.
        if self.fast && self.held.is_some_and(|i| self.slots[i].panel) {
            return self.table(c, false);
        }
        // The oldest update, once no control under it is pressed but those it releases.
        // Nothing comes between its load and its shows.
        if let Some(u) = self.updates.front().filter(|u| self.releases(u)) {
            if self.fast {
                return self.table(c, false);
            }
            // Its ink ends the presses under it: the last one's timing goes with the waveform.
            let area = u.area;
            for s in self.slots.iter_mut().filter(|s| s.panel && s.under(&area)) {
                s.panel = false;
                if let Some(mut p) = s.press.take() {
                    p.timing.release_ink = now;
                    self.running = Some(Running::Release(p.timing));
                }
            }
            let Some(u) = self.updates.front() else {
                return Ok(false);
            };
            // A streamed whole update is the only one waiting; its levels are in memory.
            let loaded = std::mem::take(&mut self.loaded) && self.updates.len() == 1;
            if !loaded {
                c.load(u.area, self.panel.screen(), shown)?;
            }
            let ghost = u.clear_ghost.then_some(Waveform::Gc16);
            let shows = [Some(u.waveform), ghost].into_iter().flatten();
            debug_assert!(self.shows.is_empty());
            self.shows.extend(shows.map(|waveform| (u.area, waveform)));
            self.updates.pop_front();
            // With nothing to load, its first show is this step's command.
            if loaded && let Some((area, waveform)) = self.shows.pop_front() {
                c.show(area, waveform)?;
                self.shown(area, waveform);
            }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::E1003;

    fn small(n: u16) -> Update {
        let (x, y) = (n % 40 * 16, n / 40 * 16);
        Update {
            area: Rect::new(x, y, 8, 8).aligned(&E1003),
            waveform: Waveform::Du,
            clear_ghost: false,
        }
    }

    #[test]
    fn many_updates_merge_instead_of_growing() {
        let mut s = Scheduler::new(E1003);
        let room = s.updates.capacity();
        let mut given = Vec::new();
        for n in 0..500 {
            let u = small(n);
            given.push(u.area);
            s.update(u);
            assert!(s.updates.len() <= MAX_UPDATES);
        }
        assert_eq!(s.updates.capacity(), room);
        // No pixel is lost: every area given is held by one still queued, in a waveform that
        // shows grey.
        for area in given {
            assert!(s.updates.iter().any(|q| q.area.holds(area)));
        }
        assert!(s.updates.iter().any(|q| q.waveform == Waveform::Gc16));
    }

    #[test]
    fn the_overflow_is_one_whole_screen_gc16_that_keeps_the_ghost_clearing() {
        let mut s = Scheduler::new(E1003);
        for n in 0..MAX_UPDATES as u16 {
            let clear_ghost = n == 3;
            s.update(Update {
                clear_ghost,
                ..small(n)
            });
        }
        assert_eq!(s.updates.len(), MAX_UPDATES);
        s.update(small(MAX_UPDATES as u16));
        assert_eq!(s.updates.len(), 1);
        let q = &s.updates[0];
        assert_eq!(q.area, E1003.screen());
        assert_eq!(q.waveform, Waveform::Gc16);
        assert!(q.clear_ghost);
    }

    #[test]
    fn an_update_a_queued_one_holds_is_absorbed_at_the_cap() {
        let mut s = Scheduler::new(E1003);
        for n in 0..MAX_UPDATES as u16 {
            s.update(small(n));
        }
        s.update(small(5));
        assert_eq!(s.updates.len(), MAX_UPDATES);
        assert_ne!(s.updates[0].area, E1003.screen());
    }

    #[test]
    fn the_overflow_goes_over_a_control_like_any_update() {
        let mut s = Scheduler::new(E1003);
        let drawn = Rect::new(100, 100, 200, 80);
        let tap = Rect::new(84, 84, 232, 112);
        let look = Look {
            area: drawn.aligned(&E1003),
        };
        s.set_controls(&[ControlBox { drawn, tap }], |_| Some(look));
        for n in 0..=MAX_UPDATES as u16 {
            s.update(small(n));
        }
        // The control is far from every small update, so it keeps its look until the
        // whole-screen update goes over it, which is when it goes out of date.
        assert!(s.slots[0].stale);
    }

    #[test]
    fn controls_past_the_cap_get_no_look_and_are_counted() {
        let mut s = Scheduler::new(E1003);
        let room = s.slots.capacity();
        let boxes: Vec<ControlBox> = (0..MAX_CONTROLS as u16 + 6)
            .map(|i| {
                let drawn = Rect::new(i % 10 * 100, i / 10 * 100, 60, 60);
                ControlBox { drawn, tap: drawn }
            })
            .collect();
        s.set_controls(&boxes, |b| {
            let area = b.drawn.aligned(&E1003);
            Some(Look { area })
        });
        assert_eq!(s.slots.len(), MAX_CONTROLS);
        assert_eq!(s.slots.capacity(), room);
        assert_eq!(s.bare(), (0, 6));
    }

    #[test]
    fn a_control_pressed_on_the_panel_keeps_its_slot_at_the_cap() {
        let mut s = Scheduler::new(E1003);
        let page = |dx: u16, n: u16| -> Vec<ControlBox> {
            (0..n)
                .map(|i| {
                    let drawn = Rect::new(dx + i % 10 * 100, i / 10 * 100, 60, 60);
                    ControlBox { drawn, tap: drawn }
                })
                .collect()
        };
        let look = |b: &ControlBox| {
            Some(Look {
                area: b.drawn.aligned(&E1003),
            })
        };
        s.set_controls(&page(0, MAX_CONTROLS as u16), look);
        s.slots[0].panel = true;
        // A page of as many new controls: the pressed one is held over, so one fewer fits.
        s.set_controls(&page(40, MAX_CONTROLS as u16), look);
        assert_eq!(s.slots.len(), MAX_CONTROLS);
        assert!(s.slots.iter().any(|s| s.panel && s.stale));
        assert_eq!(s.bare().1, 1);
    }
}
