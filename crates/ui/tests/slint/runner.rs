//! The whole loop on the model controller: touch reports in, the panel's commands out.

use std::time::Duration;

use golden::{Image, eq};
use render::model::{Command, Model};
use render::{Controller, E1003, Event, Frame, Rect, Runner, Surface, Waveform, Zones};
use slint::ComponentHandle;
use ui::View;

use crate::{centre, taps_of};

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// A runner on the model, and a finger.
struct Rig {
    r: Runner<ui::App, Model>,
    /// Where the finger is down, and when it was last reported.
    finger: Option<(u16, u16)>,
    reported: Duration,
    events: Vec<Event>,
}

/// `set` puts the app in its first state. Returns once the first page is shown and prepared.
fn rig(set: impl FnOnce(&ui::App)) -> Result<Rig, String> {
    let make = move || {
        let app = ui::app();
        set(&app);
        app.show().unwrap();
        app
    };
    let r = Runner::new(E1003, ui::INK_BLEED, make, ui::controls, Model::new(E1003));
    Ok(Rig {
        r: r.map_err(|e| format!("{e:?}"))?,
        finger: None,
        reported: Duration::ZERO,
        events: Vec::new(),
    })
}

impl Rig {
    fn now(&mut self) -> Duration {
        self.r.controller().now()
    }

    /// One turn of a device's loop: a step, or with nothing to do a ms of listening. A finger
    /// that is down reports every 10 ms.
    fn turn(&mut self) -> Result<(), String> {
        let step = self.r.step().map_err(|e| format!("{e:?}"))?;
        self.events.extend(step.event);
        if step.sent || step.event.is_some() {
            return Ok(());
        }
        self.r.controller().wait(ms(1));
        let now = self.now();
        match self.finger {
            Some(at) if now - self.reported >= ms(10) => {
                self.reported = now;
                self.r.report(1, Some(at), now);
            }
            _ => self.r.quiet(ms(1)),
        }
        Ok(())
    }

    fn run(&mut self, by: u64) -> Result<(), String> {
        let end = self.now() + ms(by);
        while self.now() < end {
            self.turn()?;
        }
        Ok(())
    }

    fn settle(&mut self) -> Result<(), String> {
        for _ in 0..100_000 {
            if self.r.settled() {
                return Ok(());
            }
            self.turn()?;
        }
        Err("never settled".into())
    }

    /// The finger goes down at `at`, or moves there.
    fn touch(&mut self, at: (u16, u16)) {
        (self.finger, self.reported) = (Some(at), self.now());
        self.r.report(1, Some(at), self.reported);
    }

    fn lift(&mut self) {
        let now = self.now();
        self.finger = None;
        self.r.report(0, None, now);
    }

    /// A touch at `at`, held 300 ms, and on until settled. Returns the commands of the first
    /// turn after the touch, and where the panel then differed from `calm`.
    fn tap(
        &mut self,
        at: (u16, u16),
        calm: &Frame,
    ) -> Result<(Vec<Command>, Option<Rect>), String> {
        self.r.controller().log.clear();
        let start = self.now();
        self.touch(at);
        self.turn()?;
        let model = self.r.controller();
        let sent: Vec<Command> = model.log.iter().map(|(_, c)| *c).collect();
        // Sent at the report, and back 13 ms later.
        eq((model.log[0].0, model.now()), (start, start + ms(13)))?;
        let pressed = Image::of(&model.panel).changed_from(&Image::of(calm));
        self.run(300)?;
        self.lift();
        self.settle()?;
        Ok((sent, pressed))
    }

    /// The panel shows `calm`, driven in full.
    fn shows(&mut self, calm: &Frame) -> Result<(), String> {
        let model = self.r.controller();
        eq(
            (model.panel.levels == calm.levels, model.under_driven()),
            (true, 0),
        )
    }
}

/// A new app after `set`, drawn whole.
fn fresh(set: impl FnOnce(&ui::App)) -> Frame {
    let (surface, app) = Surface::new(E1003, ui::app);
    set(&app);
    app.show().unwrap();
    surface.render(&Zones::default())
}

pub fn every_gallery_control_presses_and_taps_on_the_model() -> Result<(), String> {
    let mut seen = 0;
    for &(name, view) in ui::views() {
        let mut rig = rig(|app| app.set_view(view))?;
        let (taps, calm) = (taps_of(rig.r.next()), fresh(|app| app.set_view(view)));
        rig.shows(&calm)?;
        for c in ui::controls(rig.r.next()) {
            taps.borrow_mut().clear();
            let (sent, pressed) = rig.tap(centre(c.tap), &calm)?;
            // One command, the pressed look, which is inside the drawn box.
            let inside = pressed.is_some_and(|p| c.drawn.holds(p));
            eq((name, sent.len(), inside), (name, 1, true))?;
            eq(matches!(sent[0], Command::Show(_, Waveform::Du)), true)?;
            eq((name, taps.borrow().len()), (name, 1))?;
            rig.shows(&calm)?;
            seen += 1;
        }
    }
    // As many as tests/slint/looks.rs finds.
    eq(seen, 14)
}

pub fn a_tap_in_a_gutter_goes_to_the_nearer_control() -> Result<(), String> {
    let mut rig = rig(|app| app.show_touch_sizes())?;
    let (taps, calm) = (taps_of(rig.r.next()), fresh(|app| app.show_touch_sizes()));
    // The two buttons end at 144 and start at 216, and their tap boxes meet at 180.
    for (x, who, drawn) in [
        (179, "reach-left", Rect::new(36, 1260, 108, 108)),
        (180, "reach-right", Rect::new(216, 1260, 108, 108)),
    ] {
        taps.borrow_mut().clear();
        let (sent, pressed) = rig.tap((x, 1314), &calm)?;
        let inside = pressed.is_some_and(|p| drawn.holds(p));
        eq(
            (sent.len(), inside, taps.borrow().clone()),
            (1, true, vec![who.to_string()]),
        )?;
    }
    // A target is no control, but a tap reaches it: it flips, and flips back.
    let (x, y, w, h) = ui::target_rect(0);
    let target = Rect::new(x, y, w, h);
    for inked in [true, false] {
        rig.touch(centre(target));
        rig.run(50)?;
        rig.lift();
        rig.settle()?;
        let changed = Image::of(&rig.r.controller().panel).changed_from(&Image::of(&calm));
        eq(changed.is_some_and(|c| target.holds(c)), inked)?;
    }
    rig.shows(&calm)
}

pub fn a_press_that_strays_fires_nothing() -> Result<(), String> {
    let mut rig = rig(|app| app.set_view(View::Buttons))?;
    let (taps, calm) = (
        taps_of(rig.r.next()),
        fresh(|app| app.set_view(View::Buttons)),
    );
    let tap = ui::controls(rig.r.next())[3].tap;
    let (x, y) = centre(tap);
    // Past the slop, still on the button. Then 5 px, but out of its tap box.
    let edge = tap.bottom() - 2;
    for (from, to) in [((x, y), (x + 40, y)), ((x, edge), (x, edge + 5))] {
        rig.touch(from);
        rig.run(250)?;
        eq(rig.r.controller().panel.levels == calm.levels, false)?;
        rig.touch(to);
        rig.run(50)?;
        rig.lift();
        rig.settle()?;
        rig.shows(&calm)?;
    }
    let (first, second) = (Event::Down((x, y)), Event::Down((x, edge)));
    let events = vec![first, Event::Strayed, Event::Up, second, Event::Up];
    eq((rig.events, taps.borrow().len()), (events, 0))
}
