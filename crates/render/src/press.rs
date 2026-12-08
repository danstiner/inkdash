//! Presses: every control's pressed look waits in the controller's memory, so a touch only
//! starts the ink. A press uses the fast table; its release is driven in full on the real one.

use std::time::Duration;

use crate::{ControlBox, Controller, Look, Panel, Waveform};

/// A control that shows a press: where a touch lands, and its two looks.
#[derive(Debug, PartialEq, Eq)]
pub struct Control {
    pub boxes: ControlBox,
    pub look: Look,
}

struct Slot {
    control: Control,
    /// GC16 when a pixel the press changed ends grey.
    release: Waveform,
    /// Whether it is the pressed look, not the normal one, that the controller's memory holds,
    /// and that the panel shows or is being driven to.
    memory: bool,
    panel: bool,
    press: Option<Press>,
}

/// From the touch until the release starts.
struct Press {
    touch: Duration,
    lift: Duration,
    /// The pressed look's waveform has run in full.
    shown: bool,
}

/// The waveform that is running.
enum Running {
    Press(usize),
    Release,
}

/// Decides what the controller does next, one command at a time and never while it is busy.
pub struct Scheduler {
    top: u8,
    slots: Vec<Slot>,
    held: Option<usize>,
    /// The table the controller has on.
    fast: bool,
    running: Option<Running>,
}

impl Scheduler {
    pub fn new(panel: Panel) -> Self {
        Self {
            top: panel.levels - 1,
            slots: Vec::new(),
            held: None,
            fast: false,
            running: None,
        }
    }

    /// What is on screen now. The controller's memory holds every normal look and the real
    /// table is on, as `send` leaves them. A press still on its way is forgotten.
    pub fn set_controls(&mut self, controls: Vec<Control>) {
        let top = self.top;
        let slot = |control: Control| {
            let look = &control.look;
            let mut changed = look
                .normal
                .iter()
                .zip(&look.pressed)
                .filter(|(n, p)| n != p);
            let grey = changed.any(|(n, _)| *n != 0 && *n != top);
            let release = if grey { Waveform::Gc16 } else { Waveform::Du };
            let (memory, panel, press) = (false, false, None);
            Slot {
                control,
                release,
                memory,
                panel,
                press,
            }
        };
        self.slots = controls.into_iter().map(slot).collect();
        (self.held, self.fast, self.running) = (None, false, None);
    }

    /// The first control whose tap box holds `at`, now pressed. One still held is cancelled.
    pub fn touch(&mut self, at: (u16, u16), now: Duration) -> Option<usize> {
        self.cancel(now);
        let holds = |s: &Slot| s.control.boxes.tap.contains(at.0, at.1);
        let i = self.slots.iter().position(holds)?;
        let (touch, lift, shown) = (now, now, false);
        let press = Press { touch, lift, shown };
        // Touched again before its release starts, a control stays pressed: one press.
        self.slots[i].press.get_or_insert(press);
        self.held = Some(i);
        Some(i)
    }

    /// The finger lifted: a tap.
    pub fn lift(&mut self, now: Duration) {
        if let Some(p) = self.held.take().and_then(|i| self.slots[i].press.as_mut()) {
            p.lift = now;
        }
    }

    /// Released with no tap. The ink is the same.
    pub fn cancel(&mut self, now: Duration) {
        self.lift(now);
    }

    /// Whether control `i` should look pressed. A press is shown in full even after the
    /// finger lifts.
    fn wants(&self, i: usize) -> bool {
        let press = self.slots[i].press.as_ref();
        press.is_some_and(|p| self.held == Some(i) || !p.shown)
    }

    /// The control to show next: a press before a release, then whichever has waited longest.
    fn next_show(&self) -> Option<usize> {
        let waiting = (0..self.slots.len()).filter_map(|i| {
            let (s, press) = (&self.slots[i], self.wants(i));
            let p = s.press.as_ref()?;
            let since = if press { p.touch } else { p.lift };
            (s.panel != press).then_some((!press, since, i))
        });
        waiting.min().map(|(.., i)| i)
    }

    /// A control whose next look is not in memory, the held control first.
    fn to_prepare(&self) -> Option<usize> {
        let mut all = self.held.into_iter().chain(0..self.slots.len());
        all.find(|&i| self.slots[i].memory == self.slots[i].panel)
    }

    fn load<C: Controller>(&mut self, c: &mut C, i: usize, press: bool) -> Result<bool, C::Error> {
        let s = &mut self.slots[i];
        let look = &s.control.look;
        c.load(look.area, if press { &look.pressed } else { &look.normal })?;
        s.memory = press;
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
        if let Some(Running::Press(i)) = self.running.take()
            && let Some(p) = &mut self.slots[i].press
        {
            p.shown = true;
        }

        if let Some(i) = self.next_show() {
            // A press is on the fast table, a release on the real one.
            let press = self.wants(i);
            if self.fast != press {
                return self.table(c, press);
            }
            if self.slots[i].memory != press {
                return self.load(c, i, press);
            }
            let s = &mut self.slots[i];
            let waveform = if press { Waveform::Du } else { s.release };
            c.show(s.control.look.area, waveform)?;
            s.panel = press;
            self.running = Some(if press {
                Running::Press(i)
            } else {
                s.press = None;
                Running::Release
            });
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

    /// Nothing is pressed or on its way, every pressed look waits in memory and the fast
    /// table is on.
    pub fn settled(&self) -> bool {
        let idle = self.running.is_none() && self.slots.iter().all(|s| s.press.is_none());
        idle && self.fast && self.to_prepare().is_none()
    }
}
