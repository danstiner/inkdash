//! Presses: every control's pressed look waits in the controller's memory, so a touch only
//! starts the ink. A press uses the fast table; its release is driven in full on the real one.
//! Page updates take their turn between them.

use std::collections::VecDeque;
use std::time::Duration;

use crate::{ControlBox, Controller, Frame, LOOK_WORDS, LookStore, MAX_LOOKS, Panel, Rect};
use crate::{Update, Waveform, ends_grey};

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

/// A control that shows a press: where a touch lands, and its look in the store.
///
/// Two looks' areas can overlap only where the controls sit side by side with less than 15 px
/// between their drawn boxes. If the frame shown differs from a look in the shared part, only
/// one of the two waits in memory: the other is loaded at its touch, so its ink starts a load
/// later, and neither is pressed until the other's release has started.
#[derive(Clone, Copy)]
struct Slot {
    boxes: ControlBox,
    /// Its look's id in the store, and the area the look covers.
    look: usize,
    area: Rect,
    /// GC16 when a pixel the press changed ends grey.
    release: Waveform,
    /// The controls whose looks differ from this one's where their areas meet. Of such a
    /// pair only one can wait in memory, or be pressed, at a time: a bit for each slot.
    clash: u16,
    /// Whether it is the pressed look, not the normal one, that the controller's memory
    /// holds; `None` at first, and once a load for a control it clashes with has gone over
    /// the area.
    memory: Option<bool>,
    /// An update goes over its area, so its looks are out of date: it takes no touch and is
    /// not prepared.
    stale: bool,
    /// The pressed look, not the normal one, is on the panel or on its way there.
    panel: bool,
    press: Option<Press>,
}

impl Slot {
    fn new(boxes: ControlBox, look: usize, area: Rect) -> Self {
        let (release, clash, memory, stale, panel, press) =
            (Waveform::Du, 0, None, false, false, None);
        Slot {
            boxes,
            look,
            area,
            release,
            clash,
            memory,
            stale,
            panel,
            press,
        }
    }

    fn under(&self, area: &Rect) -> bool {
        self.area.intersects(area)
    }
}

/// From the touch until the release starts.
#[derive(Clone, Copy)]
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
    updates: VecDeque<Queued>,
    /// The levels of the area updates waiting, end to end, and how many words are used.
    stage: Vec<u16>,
    staged: usize,
    /// The shows still to send for the update whose levels are in memory.
    shows: VecDeque<(Rect, Waveform)>,
    done: VecDeque<PressTiming>,
    looks: LookStore,
    /// A release's levels, gathered from the kept frame.
    release: Vec<u16>,
}

/// An update waiting: where its area's levels are in the stage, none for a whole screen's.
struct Queued {
    update: Update,
    at: usize,
    words: usize,
}

/// `timings` keeps the newest presses, this many.
const KEPT: usize = 32;

/// The updates that can wait. More are sent as one whole screen.
const WAITING: usize = 16;

impl Scheduler {
    pub fn new(panel: Panel) -> Self {
        let release = vec![0; panel.look_words()];
        let (looks, stage) = (
            LookStore::new(vec![0; LOOK_WORDS]),
            vec![0; Self::stage(panel)],
        );
        Self::with_store(panel, looks, release, stage)
    }

    /// The words that hold the updates of one change: they cover less than half the screen.
    pub fn stage(panel: Panel) -> usize {
        Frame::words(panel) / 2
    }

    /// `new`, with the store for the looks, `Panel::look_words` words to gather a release in
    /// and `stage` words for the updates waiting, which the caller made and which are never
    /// grown.
    pub fn with_store(panel: Panel, looks: LookStore, release: Vec<u16>, stage: Vec<u16>) -> Self {
        assert!(
            release.len() >= panel.look_words() && stage.len() >= Self::stage(panel),
            "a buffer too short"
        );
        Self {
            panel,
            slots: Vec::with_capacity(MAX_LOOKS),
            held: None,
            fast: false,
            running: None,
            updates: VecDeque::with_capacity(WAITING),
            stage,
            staged: 0,
            shows: VecDeque::with_capacity(2),
            done: VecDeque::with_capacity(KEPT),
            looks,
            release,
        }
    }

    /// As new, in the same buffers.
    pub fn reset(&mut self) {
        let (looks, release) = (
            std::mem::take(&mut self.looks),
            std::mem::take(&mut self.release),
        );
        let stage = std::mem::take(&mut self.stage);
        *self = Self::with_store(self.panel, looks, release, stage);
        self.looks.clear();
    }

    /// The controls on screen once every update given so far is shown, by their boxes. One
    /// whose boxes are as before, with no update over its area, stays as it is, prepared or
    /// pressed. `look` is asked for any other, with the words to write its pressed levels in,
    /// and returns the area they cover (`LookStore::make` takes it): with a look it is
    /// loaded, after the updates over it; with none it takes no press. One that was pressed is
    /// released as it was. `shown` is the kept frame's levels, which every release shows.
    ///
    /// Give a change's updates first, then its controls. A pressed control that is gone with
    /// no update over it would be released, in its old look, over the new one.
    pub fn set_controls(
        &mut self,
        boxes: &[ControlBox],
        shown: &[u16],
        mut look: impl FnMut(&ControlBox, &mut [u16]) -> Option<Rect>,
    ) {
        // Controls past the store's looks have none.
        let boxes = &boxes[..boxes.len().min(MAX_LOOKS)];
        let mut old = [None; MAX_LOOKS];
        for (old, slot) in old.iter_mut().zip(self.slots.drain(..)) {
            *old = Some(slot);
        }
        // The old slot each box keeps, if any: the first that is as it was and not yet kept.
        let mut kept = [None; MAX_LOOKS];
        for (k, boxes) in boxes.iter().enumerate() {
            let same = |s: &Option<Slot>| s.is_some_and(|s| !s.stale && s.boxes == *boxes);
            kept[k] = (0..MAX_LOOKS).find(|&i| same(&old[i]) && !kept[..k].contains(&Some(i)));
        }
        // Looks no box keeps give their room back, those of a control still pressed excepted.
        for (i, s) in old.iter().enumerate() {
            if let Some(s) = s.filter(|s| !s.panel && !kept.contains(&Some(i))) {
                self.looks.free(s.look);
            }
        }
        // Where each slot that stays has gone.
        let mut moved = [None; MAX_LOOKS];
        for (&boxes, at) in boxes.iter().zip(kept) {
            let slot = match at {
                Some(i) => {
                    moved[i] = Some(self.slots.len());
                    old[i].take()
                }
                None => self.new_slot(boxes, shown, &mut look),
            };
            self.slots.extend(slot);
        }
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
        // Two controls clash unless the frame shown, over where their areas meet, is what each
        // one's pressed look shows there too.
        let (panel, looks) = (self.panel, &self.looks);
        let pressed = |s: &Slot| looks.get(s.look).map_or(&[][..], |l| l.pressed);
        let still = |a: &Slot, b: &Slot| {
            let both = a.area.overlap(&b.area);
            both.is_none_or(|both| {
                let mine = |s: &Slot| same(&panel, both, (s.area, pressed(s)), shown);
                mine(a) && mine(b)
            })
        };
        let mut clash = [0_u16; MAX_LOOKS];
        for (i, a) in self.slots.iter().enumerate() {
            for (j, b) in self.slots.iter().enumerate() {
                clash[i] |= u16::from(i != j && !still(a, b)) << j;
            }
        }
        for (s, clash) in self.slots.iter_mut().zip(clash) {
            s.clash = clash;
        }
    }

    /// A slot for `boxes` with the look `look` makes, or none where it makes none.
    fn new_slot(
        &mut self,
        boxes: ControlBox,
        shown: &[u16],
        look: &mut impl FnMut(&ControlBox, &mut [u16]) -> Option<Rect>,
    ) -> Option<Slot> {
        let id = self.looks.make(|out| look(&boxes, out))?;
        let held = self.looks.get(id)?;
        let (area, panel) = (held.area, self.panel);
        // Released, the pressed pixels go back to the frame shown: grey if one ends grey.
        let tops = Panel::flat(panel.levels - 1);
        let rows = (area.y..).zip(held.pressed.chunks(area.words()));
        let grey = rows.into_iter().any(|(y, row)| {
            let was = &shown[panel.words_at(panel.screen(), area.x, y, area.w)];
            (row.iter().zip(was)).any(|(p, n)| ends_grey(n ^ p, *n, tops) != 0)
        });
        let mut slot = Slot::new(boxes, id, area);
        slot.release = if grey { Waveform::Gc16 } else { Waveform::Du };
        Some(slot)
    }

    /// Queues `update`: it is shown on the real table once no press or release waits, and
    /// again in GC16 for `clear_ghost`. It waits for the release of a pressed control it
    /// goes over. Every control it goes over is out of date and takes no touch until the
    /// next `set_controls`, which must follow. A press there whose ink has not started is
    /// forgotten.
    pub fn update(&mut self, update: Update, shown: &[u16]) {
        let screen = self.panel.screen();
        let words = if update.area == screen {
            0
        } else {
            update.area.words() * usize::from(update.area.h)
        };
        // Too many waiting, or no room for its levels: one update of the whole screen, which
        // reads the frame when it is loaded, goes in place of them all.
        let full = self.updates.len() == WAITING || self.staged + words > self.stage.len();
        let ghost = update.clear_ghost || self.updates.iter().any(|q| q.update.clear_ghost);
        let (update, words) = if full {
            self.updates.clear();
            self.staged = 0;
            let whole = Update {
                area: screen,
                waveform: Waveform::Gc16,
                clear_ghost: ghost,
            };
            (whole, 0)
        } else {
            (update, words)
        };
        for (i, s) in self.slots.iter_mut().enumerate() {
            if s.under(&update.area) {
                s.stale = true;
                // Released, a control shows the frame as it is then, which this update may
                // have changed to grey.
                s.release = Waveform::Gc16;
                if !s.panel && s.press.take().is_some() && self.held == Some(i) {
                    self.held = None;
                }
            }
        }
        let at = self.staged;
        let rows = self.stage[at..at + words].chunks_mut(update.area.words());
        for (row, y) in rows.zip(update.area.y..) {
            let from = self.panel.words_at(screen, update.area.x, y, update.area.w);
            row.copy_from_slice(&shown[from]);
        }
        self.staged += words;
        self.updates.push_back(Queued { update, at, words });
    }

    /// The first control whose tap box holds `at`, now pressed. One still held is cancelled.
    pub fn touch(&mut self, at: (u16, u16), now: Duration) -> Option<usize> {
        self.cancel(now);
        let holds = |s: &Slot| !s.stale && s.boxes.tap.contains(at.0, at.1);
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

    /// The slots whose looks clash with slot `i`'s.
    fn clashing(&self, i: usize) -> impl Iterator<Item = usize> + use<> {
        let mask = self.slots[i].clash;
        (0..MAX_LOOKS).filter(move |j| mask >> j & 1 == 1)
    }

    /// Whether control `i` should look pressed. A press is shown in full even after the
    /// finger lifts.
    fn wants(&self, i: usize) -> bool {
        let press = self.slots[i].press.as_ref();
        press.is_some_and(|p| self.held == Some(i) || !p.shown)
    }

    /// Whether an update still to be shown goes over control `i`'s area.
    fn under_update(&self, i: usize) -> bool {
        self.updates
            .iter()
            .any(|q| self.slots[i].under(&q.update.area))
    }

    /// The control to show next: a press before a release, then whichever has waited longest.
    /// A press waits while a control it clashes with is pressed, and for an update over it.
    fn next_show(&self) -> Option<usize> {
        let waiting = (0..self.slots.len()).filter_map(|i| {
            let (s, press) = (&self.slots[i], self.wants(i));
            let p = s.press.as_ref()?;
            let since = if press { p.timing.touch } else { p.timing.lift };
            let clash = self.clashing(i).any(|j| self.slots[j].panel);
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
        let free = |i: usize| !self.clashing(i).any(waits);
        let mut all = self.held.into_iter().chain(0..self.slots.len());
        all.find(|&i| may(i) && !waits(i) && free(i))
    }

    /// Loads control `i`'s pressed look, or, for its release, the frame shown over its area.
    fn load<C: Controller>(
        &mut self,
        c: &mut C,
        i: usize,
        press: bool,
        shown: &[u16],
    ) -> Result<bool, C::Error> {
        let (area, id) = (self.slots[i].area, self.slots[i].look);
        match self.looks.get(id).filter(|_| press) {
            Some(look) => c.load(area, look.pressed)?,
            None => {
                let screen = self.panel.screen();
                let rows = self
                    .release
                    .chunks_mut(area.words())
                    .zip(area.y..area.bottom());
                for (row, y) in rows {
                    row.copy_from_slice(&shown[self.panel.words_at(screen, area.x, y, area.w)]);
                }
                c.load(area, &self.release[..area.words() * usize::from(area.h)])?;
            }
        }
        let mask = self.slots[i].clash;
        for (j, s) in self.slots.iter_mut().enumerate() {
            if mask >> j & 1 == 1 {
                s.memory = None;
            }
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
    /// `shown` is the kept frame's levels, which an update of the whole screen loads.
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
            c.show(s.area, waveform)?;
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

        // A held control's release is made ready: the real table, then its normal look.
        if self.fast && self.held.is_some_and(|i| self.slots[i].panel) {
            return self.table(c, false);
        }
        // The oldest update, once no control under it is pressed. Nothing comes between its
        // load and its shows.
        let pressed = |q: &Queued| {
            self.slots
                .iter()
                .any(|s| s.panel && s.under(&q.update.area))
        };
        if let Some(q) = self.updates.front().filter(|q| !pressed(q)) {
            if self.fast {
                return self.table(c, false);
            }
            let u = q.update;
            c.load(
                u.area,
                if q.words == 0 {
                    shown
                } else {
                    &self.stage[q.at..q.at + q.words]
                },
            )?;
            let ghost = u.clear_ghost.then_some(Waveform::Gc16);
            let shows = [Some(u.waveform), ghost].into_iter().flatten();
            self.shows.extend(shows.map(|waveform| (u.area, waveform)));
            self.updates.pop_front();
            if self.updates.is_empty() {
                self.staged = 0;
            }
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
    pub fn timings(&mut self) -> impl Iterator<Item = PressTiming> + '_ {
        self.done.drain(..).rev()
    }
}

/// Whether `levels`, the packed levels of `area`, are the frame shown's over `within`, which
/// the area holds.
fn same(panel: &Panel, within: Rect, (area, levels): (Rect, &[u16]), shown: &[u16]) -> bool {
    let screen = panel.screen();
    (within.y..within.bottom()).all(|y| {
        let (w, x) = (within.w, within.x);
        levels[panel.words_at(area, x, y, w)] == shown[panel.words_at(screen, x, y, w)]
    })
}
