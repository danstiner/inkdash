//! The loop between the touch controller and the panel's: reports become gestures, a touch
//! presses a control, a tap reaches the component, and what that changes goes to the panel.

use std::collections::VecDeque;
use std::time::Duration;

use crate::{ControlBox, Controller, Event, Frame, Gestures, LookStore, Panel, Pipeline};
use crate::{PressTiming, Rect};
use crate::{Scheduler, Update, Zones};

/// A finger that moves this far, in px, no longer taps; this far along one axis, it swipes.
const SLOP: u16 = 36;
const SWIPE: u16 = 144;

/// What a step did. With neither, there is nothing to do until a touch report comes or the
/// panel's controller is free: wait for a report, as long as you like once `settled`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Step {
    /// A command went to the panel's controller.
    pub sent: bool,
    /// The oldest event not yet given out.
    pub event: Option<Event>,
}

/// The long-lived buffers a `Runner` keeps, which it never grows. The caller makes them,
/// wherever it wants them: on the desktop, plain `Vec`s.
pub struct Buffers {
    /// The kept frame, `Frame::words` of them.
    pub frame: Vec<u16>,
    /// The store for the looks, `LOOK_WORDS` of them.
    pub looks: Vec<u16>,
    /// Where a release's levels are gathered, `Panel::look_words` of them.
    pub release: Vec<u16>,
    /// The levels of the updates waiting, `Scheduler::stage` of them.
    pub stage: Vec<u16>,
}

impl Buffers {
    /// Plain `Vec`s of the sizes `panel` needs.
    pub fn new(panel: Panel) -> Self {
        Self {
            frame: vec![0; Frame::words(panel)],
            looks: vec![0; crate::LOOK_WORDS],
            release: vec![0; panel.look_words()],
            stage: vec![0; Scheduler::stage(panel)],
        }
    }
}

/// One component on one panel. Feed it `report` and `quiet`, and call `step` in between.
pub struct Runner<T, C: Controller> {
    panel: Panel,
    pipeline: Pipeline<T>,
    controls: fn(&T) -> Vec<ControlBox>,
    controller: C,
    scheduler: Scheduler,
    gestures: Gestures,
    /// The controls on screen once every update is shown.
    boxes: Vec<ControlBox>,
    /// The tap box the finger went down in.
    within: Option<Rect>,
    /// The finger has left that box: its lift is no tap.
    left: bool,
    /// How long the touch controller has been listened to: the gestures' clock, so a step
    /// that took long, with nobody listening, ends no touch.
    listened: Duration,
    events: VecDeque<Event>,
    looks: usize,
}

impl<T, C: Controller> Runner<T, C> {
    /// Draws the first page, in GC16, and prepares its controls: it returns once the panel
    /// shows the page. `make` and `bleed` are `Pipeline::new`'s; `controls` lists the
    /// controls that take a press now.
    pub fn new(
        panel: Panel,
        bleed: u16,
        make: impl FnOnce() -> T,
        controls: fn(&T) -> Vec<ControlBox>,
        controller: C,
    ) -> Result<Self, C::Error> {
        let buffers = Buffers::new(panel);
        Self::with_buffers(panel, bleed, buffers, make, controls, controller)
    }

    /// `new`, keeping what it keeps in `buffers`.
    pub fn with_buffers(
        panel: Panel,
        bleed: u16,
        buffers: Buffers,
        make: impl FnOnce() -> T,
        controls: fn(&T) -> Vec<ControlBox>,
        mut controller: C,
    ) -> Result<Self, C::Error> {
        // The scheduler starts from the real table.
        controller.fast_table(false)?;
        let frame = Frame::from_words(panel, buffers.frame);
        let mut pipeline = Pipeline::with_frame(panel, bleed, frame, make);
        let store = LookStore::new(buffers.looks);
        let mut scheduler = Scheduler::with_store(panel, store, buffers.release, buffers.stage);
        let first = pipeline.first(&Zones::default());
        scheduler.update(first, &pipeline.shown().levels);
        let mut runner = Self {
            panel,
            pipeline,
            controls,
            controller,
            scheduler,
            gestures: Gestures::new(SLOP, SWIPE),
            boxes: Vec::new(),
            within: None,
            left: false,
            listened: Duration::ZERO,
            events: VecDeque::new(),
            looks: 0,
        };
        runner.change(|_| {});
        while !runner.settled() {
            if !runner
                .scheduler
                .step(&mut runner.controller, &runner.pipeline.shown().levels)?
            {
                runner.controller.wait()?;
            }
        }
        Ok(runner)
    }

    /// The component. Change it through `change`.
    pub fn next(&self) -> &T {
        self.pipeline.next()
    }

    pub fn controller(&mut self) -> &mut C {
        &mut self.controller
    }

    /// The pipeline's kept frame, with no control pressed.
    pub fn shown(&self) -> &Frame {
        self.pipeline.shown()
    }

    /// A raw report, stamped with when it was read: no fingers is a lift. A touch presses the
    /// control whose tap box it lands in. Straying, a second finger or leaving that box
    /// releases the control, and the lift is then no tap.
    ///
    /// A touch is pressed on the controls as they are now. One that goes down before `step`
    /// has given out a tap ahead of it is pressed as if it came before that tap; its own tap
    /// still reaches the component after it. Calling `step` after each report avoids that.
    pub fn report(&mut self, fingers: u8, raw: Option<(u16, u16)>, at: Duration) {
        let on = raw.and_then(|raw| self.panel.touch.to_screen(&self.panel, raw));
        let event = self.gestures.report(fingers, on, self.listened);
        self.note(event, at);
        let outside = |tap: Rect| on.is_some_and(|(x, y)| !tap.contains(x, y));
        if fingers > 0 && !self.left && self.within.is_some_and(outside) {
            self.left = true;
            self.scheduler.cancel(at);
        }
    }

    /// The touch controller was listened to for `listened` and sent nothing: call it when a
    /// wait for a report ran out, not when one came. After 100 ms of that a touch has lifted,
    /// and the lift is stamped now, up to 100 ms after the finger left.
    pub fn quiet(&mut self, listened: Duration) {
        self.listened += listened;
        let (event, now) = (self.gestures.quiet(self.listened), self.controller.now());
        self.note(event, now);
    }

    fn note(&mut self, event: Option<Event>, at: Duration) {
        let Some(event) = event else {
            return;
        };
        let event = match event {
            Event::Down((x, y)) => {
                self.scheduler.touch((x, y), at);
                let taps = self.boxes.iter().map(|c| c.tap);
                (self.within, self.left) = (taps.into_iter().find(|t| t.contains(x, y)), false);
                Event::Down((x, y))
            }
            Event::Tap(_) if self.left => Event::Up,
            Event::Tap(on) => {
                self.scheduler.lift(at);
                Event::Tap(on)
            }
            other => {
                self.scheduler.cancel(at);
                other
            }
        };
        self.events.push_back(event);
    }

    /// A state change: its updates take their turn on the panel, and the looks of the
    /// controls they go over, or that are new, are taken again.
    pub fn change(&mut self, change: impl FnOnce(&T)) {
        self.apply(change, false);
    }

    /// `change`, with each of its updates cleared of ghosts by a second GC16.
    pub fn change_clearing(&mut self, change: impl FnOnce(&T)) {
        self.apply(change, true);
    }

    /// `change` for a redraw: the whole screen is drawn once and sent as one GC16 update.
    pub fn redraw(&mut self, change: impl FnOnce(&T)) {
        self.apply_redraw(change, false);
    }

    /// `redraw`, cleared of ghosts by a second GC16.
    pub fn redraw_clearing(&mut self, change: impl FnOnce(&T)) {
        self.apply_redraw(change, true);
    }

    fn apply(&mut self, change: impl FnOnce(&T), clear_ghost: bool) {
        let updates = self.pipeline.advance(change, &Zones::default());
        self.give(&updates, clear_ghost);
        self.prepare();
    }

    fn apply_redraw(&mut self, change: impl FnOnce(&T), clear_ghost: bool) {
        let updates = self.pipeline.redraw(change, &Zones::default());
        self.give(&updates, clear_ghost);
        self.prepare();
    }

    fn give(&mut self, updates: &[Update], clear_ghost: bool) {
        for &update in updates {
            let shown = &self.pipeline.shown().levels;
            self.scheduler.update(
                Update {
                    clear_ghost,
                    ..update
                },
                shown,
            );
        }
    }

    /// The panel may be out of step with the component, after a command failed: the whole
    /// screen is drawn and sent again as GC16, and the controls are prepared again. A press
    /// in progress is dropped.
    pub fn refresh(&mut self) -> Result<(), C::Error> {
        self.controller.wait()?;
        self.controller.fast_table(false)?;
        self.scheduler.reset();
        let first = self.pipeline.first(&Zones::default());
        self.scheduler.update(first, &self.pipeline.shown().levels);
        (self.within, self.left) = (None, false);
        self.prepare();
        Ok(())
    }

    fn prepare(&mut self) {
        self.boxes = (self.controls)(self.pipeline.next());
        let scheduler = &mut self.scheduler;
        self.pipeline
            .prepare(scheduler, &self.boxes, &mut self.looks);
    }

    /// One step: a command to the panel's controller, if it is free and one is due, then the
    /// oldest event not yet given out. A `Tap` has reached the component, and what it changed
    /// is on its way, by the time it is returned.
    pub fn step(&mut self) -> Result<Step, C::Error> {
        // The ink first: a press or a release starts before anything is drawn.
        let sent = self
            .scheduler
            .step(&mut self.controller, &self.pipeline.shown().levels)?;
        let event = self.events.pop_front();
        if let Some(Event::Tap((x, y))) = event {
            self.pipeline.tap(x, y);
            self.change(|_| {});
        }
        Ok(Step { sent, event })
    }

    /// No event waits, and the panel shows the component with every control prepared.
    pub fn settled(&self) -> bool {
        self.events.is_empty() && self.scheduler.settled()
    }

    /// The presses that have finished since the last call, oldest first.
    pub fn timings(&mut self) -> impl Iterator<Item = PressTiming> + '_ {
        self.scheduler.timings()
    }

    /// How many looks have been taken.
    #[doc(hidden)]
    pub fn looks(&self) -> usize {
        self.looks
    }
}
