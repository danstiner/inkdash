//! The loop between the touch controller and the panel's: reports become gestures, a touch
//! presses a control, a tap reaches the component, and what that changes goes to the panel.

use std::collections::VecDeque;
use std::time::Duration;

use crate::du::{MAX_DU_AREAS, merge_through};
use crate::pipeline::{BW_BOXES, covers_whole};
use crate::press::{MAX_SHOWS, MAX_UPDATES};
use crate::{ControlBox, Controller, Event, Frame, Gestures, Panel, Pipeline, PressTiming, Rect};
use crate::{Scheduler, Update, Waveform, Zones};

/// Past this many areas, after joining, a cleanup is one GC16 of the whole screen: each is a
/// flash and a wait. Four are the clock's block and a few pressed controls.
const CLEANUP_AREAS: usize = 4;

/// Areas a cleanup gathers at most: every box, DU area, waiting update and waiting show.
const CLEANUP_ROOM: usize = BW_BOXES + MAX_DU_AREAS + MAX_UPDATES + MAX_SHOWS;

/// What `Runner::clean_up` sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cleanup {
    /// This many GC16 updates, each over an area.
    Areas(usize),
    Whole,
}

/// A finger that moves this far, in px, no longer taps; this far along one axis, it swipes.
const SLOP: u16 = 36;
const SWIPE: u16 = 144;

/// Events waiting for `step`: a report gives at most one, `quiet` one, and the firmware reads
/// at most its I/O queue's 128 reports between steps, so 129 hold every one it can give.
const EVENTS: usize = 129;

/// A fixed backlog of events, made at start. When full, the oldest is dropped and counted: a
/// press has already started and a lift already ended it in the scheduler, so what is lost is
/// only what the component would have been told.
struct Events {
    items: VecDeque<Event>,
    dropped: u32,
}

impl Events {
    fn new() -> Self {
        Self {
            items: VecDeque::with_capacity(EVENTS),
            dropped: 0,
        }
    }

    fn push(&mut self, event: Event) {
        if self.items.len() == EVENTS {
            self.items.pop_front();
            self.dropped += 1;
        }
        self.items.push_back(event);
    }

    fn pop(&mut self) -> Option<Event> {
        self.items.pop_front()
    }
}

/// What a step did. With neither, there is nothing to do until a touch report comes or the
/// panel's controller is free: wait for a report, as long as you like once `settled`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Step {
    /// A command went to the panel's controller.
    pub sent: bool,
    /// The oldest event not yet given out.
    pub event: Option<Event>,
}

/// One component on one panel. Feed it `report` and `quiet`, and call `step` in between.
pub struct Runner<T, C: Controller> {
    panel: Panel,
    pipeline: Pipeline<T>,
    controls: fn(&T) -> Vec<ControlBox>,
    cuts: fn(&T) -> Vec<Rect>,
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
    events: Events,
    looks: usize,
    /// The areas of a cleanup, in a buffer made at start.
    cleaning: Vec<Rect>,
    /// How long the first render took.
    first_render: Duration,
    /// A change was drawn since the controls were last listed and their looks taken.
    unprepared: bool,
}

impl<T, C: Controller> Runner<T, C> {
    /// Draws the first page, in GC16, and prepares its controls: it returns once the panel
    /// shows the page. `make` and `bleed` are `Pipeline::new`'s; `controls` lists the
    /// controls that take a press now, and `cuts` the areas drawn black and white, which every
    /// frame is drawn through.
    pub fn new(
        panel: Panel,
        bleed: u16,
        make: impl FnOnce() -> T,
        controls: fn(&T) -> Vec<ControlBox>,
        cuts: fn(&T) -> Vec<Rect>,
        mut controller: C,
    ) -> Result<Self, C::Error> {
        // The scheduler starts from the real table.
        controller.fast_table(false)?;
        let mut pipeline = Pipeline::new(panel, bleed, make);
        let mut scheduler = Scheduler::new(panel);
        let cut = cuts(pipeline.next());
        let began = std::time::Instant::now();
        let first = pipeline.first(&Zones {
            pictures: &[],
            cut: &cut,
        });
        let first_render = began.elapsed();
        scheduler.update(first);
        let mut runner = Self {
            panel,
            pipeline,
            controls,
            cuts,
            controller,
            scheduler,
            gestures: Gestures::new(SLOP, SWIPE),
            boxes: Vec::new(),
            within: None,
            left: false,
            listened: Duration::ZERO,
            events: Events::new(),
            looks: 0,
            cleaning: Vec::with_capacity(CLEANUP_ROOM),
            first_render,
            unprepared: false,
        };
        runner.change(|_| {});
        while !runner.settled() {
            if !runner.step()?.sent {
                runner.controller.wait()?;
            }
        }
        Ok(runner)
    }

    /// How long the first render took, as `new` measured it.
    pub fn first_render(&self) -> Duration {
        self.first_render
    }

    /// The component. Change it through `change`.
    pub fn next(&self) -> &T {
        self.pipeline.next()
    }

    pub fn controller(&mut self) -> &mut C {
        &mut self.controller
    }

    /// What the panel shows with DU since it last had a GC16.
    pub fn du_areas(&self) -> &crate::DuAreas {
        self.scheduler.du_areas()
    }

    /// The boxes of the controls whose press was shown since the last whole-screen draw: the
    /// kept frame is black and white in them, as the panel is.
    pub fn black_and_white_boxes(&self) -> &[Rect] {
        self.pipeline.black_and_white_boxes()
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
        // A touch presses the controls as they are now, so their looks cannot wait for `step`.
        if fingers > 0 {
            self.prepare();
        }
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
    /// and the lift is stamped now, up to 100 ms after the finger left. On the device the I/O
    /// thread listens throughout; only the UI's waits count here, the cautious side.
    pub fn quiet(&mut self, listened: Duration) {
        self.listened += listened;
        let (event, now) = (self.gestures.quiet(self.listened), self.controller.now());
        self.note(event, now);
    }

    /// Ends the touch that is down, if any, with no tap: a pressed control is released, as when
    /// the touch strays. For a caller that stops handing reports over while a finger may rest
    /// on a control, whose press would otherwise never end.
    pub fn end_touch(&mut self) {
        if self.gestures.forget() {
            let now = self.controller.now();
            self.note(Some(Event::Up), now);
        }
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
        self.events.push(event);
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
        change(self.pipeline.next());
        // A box whose control has gone or moved, and is not pressed, is drawn antialiased again.
        let controls = (self.controls)(self.pipeline.next());
        let scheduler = &self.scheduler;
        let kept = |b: &Rect| controls.iter().any(|c| c.drawn.holds(*b)) || scheduler.inked(b);
        self.pipeline.drop_boxes(kept);
        let cut = (self.cuts)(self.pipeline.next());
        let zones = Zones {
            pictures: &[],
            cut: &cut,
        };
        for update in self.pipeline.advance(|_| {}, &zones) {
            self.send(update, clear_ghost);
        }
        self.unprepared = true;
    }

    fn apply_redraw(&mut self, change: impl FnOnce(&T), clear_ghost: bool) {
        change(self.pipeline.next());
        let cut = (self.cuts)(self.pipeline.next());
        let zones = Zones {
            pictures: &[],
            cut: &cut,
        };
        // The turn's rows go to the panel as they are drawn, if it takes them.
        let (updates, loaded) = if self.scheduler.open() && !self.controller.busy() {
            let (pipeline, controller) = (&mut self.pipeline, &mut self.controller);
            controller.stream(|rows| pipeline.redraw_with(|_| {}, &zones, rows))
        } else {
            (self.pipeline.redraw(|_| {}, &zones), false)
        };
        let screen = self.panel.screen();
        for update in updates {
            if loaded && update.area == screen {
                self.scheduler.update_loaded(Update {
                    clear_ghost,
                    ..update
                });
            } else {
                self.send(update, clear_ghost);
            }
        }
        self.unprepared = true;
    }

    fn send(&mut self, update: Update, clear_ghost: bool) {
        self.scheduler.update(Update {
            clear_ghost,
            ..update
        });
    }

    /// Restores everything that is not antialiased. The black and white boxes end and are drawn
    /// as the page is; then every box, every area shown with DU since its last GC16 and every
    /// update still waiting is joined, and sent as GC16. Areas that meet a rect of `join` are
    /// one update, however far apart their pixels: the clock's digits and its names, which
    /// start where their text first differs. The whole screen is sent when `du_areas`
    /// overflowed, more than four areas remain or they cover half of it.
    ///
    /// Call it right after the change that is due then, so one pass shows both. Once its
    /// updates are shown, `du_areas` and `black_and_white_boxes` are empty and the kept frame is
    /// the page antialiased in every box, unless a press was inked meanwhile: that press lists
    /// its box and its area again. It keeps no store of its own beyond one made at start.
    pub fn clean_up(&mut self, join: &[Rect]) -> Cleanup {
        let cut = (self.cuts)(self.pipeline.next());
        let zones = Zones {
            pictures: &[],
            cut: &cut,
        };
        let mut areas = std::mem::take(&mut self.cleaning);
        self.pipeline.release_boxes(&zones, &mut areas);
        let du = self.scheduler.du_areas();
        let whole = du.whole();
        areas.extend_from_slice(du.areas());
        self.scheduler.pending_areas(&mut areas);
        for a in areas.iter_mut() {
            *a = a.aligned(&self.panel);
        }
        merge_through(&mut areas, join);
        let covered = areas.iter().map(|a| u32::from(a.w) * u32::from(a.h)).sum();
        let whole = whole || areas.len() > CLEANUP_AREAS || covers_whole(&self.panel, covered);
        let gc16 = |area| Update {
            area,
            waveform: Waveform::Gc16,
            clear_ghost: false,
        };
        let done = if whole {
            self.scheduler.update(gc16(self.panel.screen()));
            Cleanup::Whole
        } else {
            for area in &areas {
                self.scheduler.update(gc16(*area));
            }
            Cleanup::Areas(areas.len())
        };
        areas.clear();
        self.cleaning = areas;
        self.unprepared = true;
        done
    }

    /// The panel may be out of step with the component, after a command failed: the whole
    /// screen is drawn and sent again as GC16, and the controls are prepared again. A press
    /// in progress is dropped.
    pub fn refresh(&mut self) -> Result<(), C::Error> {
        self.controller.wait()?;
        self.controller.fast_table(false)?;
        self.scheduler = Scheduler::new(self.panel);
        let cut = (self.cuts)(self.pipeline.next());
        let zones = Zones {
            pictures: &[],
            cut: &cut,
        };
        self.scheduler.update(self.pipeline.first(&zones));
        (self.within, self.left) = (None, false);
        self.unprepared = true;
        Ok(())
    }

    /// Takes the looks a change left to take.
    fn prepare(&mut self) {
        if !std::mem::take(&mut self.unprepared) {
            return;
        }
        self.boxes = (self.controls)(self.pipeline.next());
        let (pipeline, looks) = (&mut self.pipeline, &mut self.looks);
        self.scheduler.set_controls(&self.boxes, |boxes| {
            *looks += 1;
            pipeline.looks(&[*boxes]).pop().flatten()
        });
    }

    /// One step: a command to the panel's controller, if it is free and one is due, then the
    /// oldest event not yet given out. A `Tap` has reached the component, and what it changed
    /// is on its way, by the time it is returned.
    pub fn step(&mut self) -> Result<Step, C::Error> {
        // The ink first: a press or a release starts before anything is drawn.
        let (shown, pressed) = (
            &self.pipeline.shown().levels,
            &self.pipeline.pressed().levels,
        );
        let sent = self.scheduler.step(&mut self.controller, shown, pressed)?;
        // The panel shows a control's box black and white from its press's ink, so the kept
        // frame does from then; before it, a press that is forgotten changes nothing.
        if let Some((i, area)) = self.scheduler.take_inked()
            && !self.pipeline.black_and_white(area)
        {
            self.scheduler.release_in_gc16(i);
        }
        let event = self.events.pop();
        if let Some(Event::Tap((x, y))) = event {
            self.pipeline.tap(x, y);
            self.change(|_| {});
        }
        // The looks of a change wait for its updates' commands, so the ink runs while they
        // are drawn: a page's looks take as long as the page.
        if !self.scheduler.waiting() {
            self.prepare();
        }
        Ok(Step { sent, event })
    }

    /// Whether a touch is down.
    pub fn touching(&self) -> bool {
        self.gestures.touching()
    }

    /// No event waits, and the panel shows the component with every control prepared.
    pub fn settled(&self) -> bool {
        self.events.items.is_empty() && !self.unprepared && self.scheduler.settled()
    }

    /// The presses that have finished since the last call, oldest first.
    pub fn timings(&mut self) -> Vec<PressTiming> {
        self.scheduler.timings()
    }

    /// `timings`, appended to `out` with no allocation of its own.
    pub fn drain_timings(&mut self, out: &mut Vec<PressTiming>) {
        self.scheduler.drain_timings(out);
    }

    /// Of the controls now on screen, how many have no look and show no press: the first
    /// count overlap another control placed before them, the second had nothing to redraw.
    pub fn bare(&self) -> (usize, usize) {
        self.scheduler.bare()
    }

    /// How many events were dropped because `step` fell behind the reports.
    pub fn dropped_events(&self) -> u32 {
        self.events.dropped
    }

    /// How many looks have been taken.
    #[doc(hidden)]
    pub fn looks(&self) -> usize {
        self.looks
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_backlog_drops_the_oldest_and_counts_it() {
        let mut e = Events::new();
        let room = e.items.capacity();
        for n in 0..EVENTS as u16 + 3 {
            e.push(Event::Down((n, 0)));
        }
        assert_eq!(e.dropped, 3);
        assert_eq!(e.items.len(), EVENTS);
        assert_eq!(e.items.capacity(), room);
        assert_eq!(e.pop(), Some(Event::Down((3, 0))));
    }
}
