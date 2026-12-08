//! Presses: every control's pressed look waits in the controller's memory, so a touch only
//! starts the ink. A press uses the fast table; its release is driven in full on the real one.

use std::collections::VecDeque;
use std::time::Duration;

use crate::{ControlBox, Controller, Look, Panel, Rect, Waveform};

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
    /// GC16 when a pixel the press changed ends grey.
    release: Waveform,
    /// The controls whose looks differ from this one's where their areas meet. Of such a
    /// pair only one can wait in memory, or be pressed, at a time.
    clash: Vec<usize>,
    /// Whether it is the pressed look, not the normal one, that the controller's memory
    /// holds; `None` once a load for a control it clashes with has gone over the area.
    memory: Option<bool>,
    /// The pressed look, not the normal one, is on the panel or on its way there.
    panel: bool,
    press: Option<Press>,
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
    top: u8,
    slots: Vec<Slot>,
    held: Option<usize>,
    /// The table the controller has on.
    fast: bool,
    running: Option<Running>,
    done: VecDeque<PressTiming>,
}

/// `timings` keeps the newest presses, this many.
const KEPT: usize = 32;

impl Scheduler {
    pub fn new(panel: Panel) -> Self {
        Self {
            top: panel.levels - 1,
            slots: Vec::new(),
            held: None,
            fast: false,
            running: None,
            done: VecDeque::new(),
        }
    }

    /// What is on screen now. The controller's memory holds every normal look and the real
    /// table is on, as `send` leaves them. A press still on its way is forgotten.
    pub fn set_controls(&mut self, controls: Vec<Control>) {
        // Two controls clash unless each one's looks leave the other's area as it is.
        let clash = |a: &Look, b: &Look| {
            let same = |la: &[u8], lb: &[u8]| agree(a.area, la, b.area, lb);
            let pressed = same(&a.pressed, &b.normal) && same(&a.normal, &b.pressed);
            !(pressed && same(&a.normal, &b.normal))
        };
        let looks: Vec<&Look> = controls.iter().map(|c| &c.look).collect();
        let others = |i: usize| (0..looks.len()).filter(move |&j| j != i);
        let clashes = |i: usize| others(i).filter(|&j| clash(looks[i], looks[j])).collect();
        let clashes: Vec<Vec<usize>> = (0..looks.len()).map(clashes).collect();
        let top = self.top;
        let slot = |(control, clash): (Control, Vec<usize>)| {
            let look = &control.look;
            let mut changed = look
                .normal
                .iter()
                .zip(&look.pressed)
                .filter(|(n, p)| n != p);
            let grey = changed.any(|(n, _)| *n != 0 && *n != top);
            let release = if grey { Waveform::Gc16 } else { Waveform::Du };
            let (memory, panel, press) = (Some(false), false, None);
            Slot {
                control,
                release,
                clash,
                memory,
                panel,
                press,
            }
        };
        self.slots = controls.into_iter().zip(clashes).map(slot).collect();
        (self.held, self.fast, self.running) = (None, false, None);
    }

    /// The first control whose tap box holds `at`, now pressed. One still held is cancelled.
    pub fn touch(&mut self, at: (u16, u16), now: Duration) -> Option<usize> {
        self.cancel(now);
        let holds = |s: &Slot| s.control.boxes.tap.contains(at.0, at.1);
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

    /// The control to show next: a press before a release, then whichever has waited longest.
    /// A press waits while a control it clashes with is pressed.
    fn next_show(&self) -> Option<usize> {
        let waiting = (0..self.slots.len()).filter_map(|i| {
            let (s, press) = (&self.slots[i], self.wants(i));
            let p = s.press.as_ref()?;
            let since = if press { p.timing.touch } else { p.timing.lift };
            let free = !press || !s.clash.iter().any(|&j| self.slots[j].panel);
            (s.panel != press && free).then_some((!press, since, i))
        });
        waiting.min().map(|(.., i)| i)
    }

    /// A control whose next look is not in memory and can go there without spoiling one
    /// that is, the held control first.
    fn to_prepare(&self) -> Option<usize> {
        let waits = |i: usize| self.slots[i].memory == Some(!self.slots[i].panel);
        let mut all = self.held.into_iter().chain(0..self.slots.len());
        all.find(|&i| !waits(i) && !self.slots[i].clash.iter().any(|&j| waits(j)))
    }

    fn load<C: Controller>(&mut self, c: &mut C, i: usize, press: bool) -> Result<bool, C::Error> {
        let look = &self.slots[i].control.look;
        c.load(look.area, if press { &look.pressed } else { &look.normal })?;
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
    pub fn step<C: Controller>(&mut self, c: &mut C) -> Result<bool, C::Error> {
        if c.busy() {
            return Ok(false);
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
                return self.load(c, i, press);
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

        // A held control's release is made ready: the real table, then its normal look.
        if self.fast && self.held.is_some_and(|i| self.slots[i].panel) {
            return self.table(c, false);
        }
        if let Some(i) = self.to_prepare() {
            return self.load(c, i, !self.slots[i].panel);
        }
        // Between presses the fast table waits.
        if !self.fast && self.slots.iter().all(|s| s.press.is_none()) {
            return self.table(c, true);
        }
        Ok(false)
    }

    /// Nothing is pressed or on its way, every pressed look that can wait in memory does,
    /// and the fast table is on.
    pub fn settled(&self) -> bool {
        let idle = self.running.is_none() && self.slots.iter().all(|s| s.press.is_none());
        idle && self.fast && self.to_prepare().is_none()
    }

    /// The presses that have finished since the last call, oldest first.
    pub fn timings(&mut self) -> Vec<PressTiming> {
        std::mem::take(&mut self.done).into_iter().rev().collect()
    }
}

/// Whether the levels of two areas are the same where the areas meet.
fn agree(a: Rect, la: &[u8], b: Rect, lb: &[u8]) -> bool {
    let (x, right) = (a.x.max(b.x), a.right().min(b.right()));
    let n = usize::from(right.saturating_sub(x));
    (a.y.max(b.y)..a.bottom().min(b.bottom())).all(|y| {
        let start = |r: Rect| usize::from(y - r.y) * usize::from(r.w) + usize::from(x - r.x);
        n == 0 || la[start(a)..start(a) + n] == lb[start(b)..start(b) + n]
    })
}
