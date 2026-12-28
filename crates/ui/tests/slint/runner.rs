//! The whole loop on the model controller: touch reports in, the panel's commands out.

use std::time::Duration;

use golden::{Image, eq};
use protocol::{DashState, UtcSeconds};
use render::model::{Command, Model};
use render::{Controller, E1003, Event, Frame, Rect, Runner, Surface, Waveform, Zones};
use slint::{ComponentHandle, Model as _};
use ui::View;
use ui::dashboard::sample_state;
use ui::gallery::Gallery;

use crate::buttons::BUTTONS;
use crate::clock::seen;
use crate::navigation::{DOWN, UP};
use crate::{Kept, centre, say, taps_of};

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
    /// How many pixels the last `tap` left under-driven.
    light: usize,
    /// The oracle: each control inked since the last whole-screen draw, as its drawn box and the
    /// rect its press changed on the panel. The panel is black and white inside those, and the
    /// runner's list must hold one box for each.
    inked: Vec<(Rect, Rect)>,
}

/// `set` puts the app in its first state. Returns once the first page is shown and prepared.
fn rig(set: impl FnOnce(&ui::App)) -> Result<Rig, String> {
    let make = move || {
        let app = ui::app();
        set(&app);
        app.show().unwrap();
        app
    };
    let r = Runner::new(
        E1003,
        ui::INK_BLEED,
        make,
        ui::controls,
        ui::cuts,
        Model::new(E1003),
    );
    Ok(Rig {
        r: r.map_err(|e| format!("{e:?}"))?,
        finger: None,
        reported: Duration::ZERO,
        events: Vec::new(),
        light: 0,
        inked: Vec::new(),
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
        // Reports read during a load reach the runner after it, as on the device.
        while let Some((fingers, on, at)) = self.r.controller().read.pop_front() {
            self.r.report(fingers, on, at);
        }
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
        // The panel as it is, with the boxes pressed before this one black and white.
        let calm = self.expect(calm);
        let before = self.r.controller().panel.levels.clone();
        self.r.controller().log.clear();
        let start = self.now();
        self.touch(at);
        self.turn()?;
        let model = self.r.controller();
        let sent: Vec<Command> = model.log.iter().map(|(_, c)| *c).collect();
        // Sent at the report, and back 13 ms later.
        eq((model.log[0].0, model.now()), (start, start + ms(13)))?;
        let pressed = Image::of(&model.panel).changed_from(&Image::of(&calm));
        let held = model.panel.levels.clone();
        // The control's press is inked: noted, and its box listed.
        let control = ui::controls(self.r.next()).into_iter();
        if let Some((c, p)) = control
            .into_iter()
            .find(|c| c.tap.contains(at.0, at.1))
            .zip(pressed)
        {
            eq(c.drawn.holds(p), true)?;
            if !self.inked.iter().any(|(d, _)| *d == c.drawn) {
                self.inked.push((c.drawn, p));
            }
        }
        self.run(300)?;
        self.lift();
        self.settle()?;
        // What the release leaves under-driven: the pixels the press drove that it keeps.
        let after = self.expect(&calm).levels;
        self.light = kept_by_the_release(&before, &held, &after);
        self.lists_what_was_inked()?;
        Ok((sent, pressed))
    }

    /// Lifts, lets `gallery` turn the page for what the touch was, and goes on until settled.
    fn lift_on(&mut self, gallery: &mut Gallery) -> Result<(), String> {
        let seen = self.events.len();
        self.lift();
        self.turn()?;
        for i in seen..self.events.len() {
            if gallery.turn(self.events[i]) {
                self.redraw(|app| gallery.apply(app));
            }
        }
        self.settle()
    }

    /// `calm` as the panel shows it: black and white where the controls inked since the last
    /// whole-screen draw changed it, and as drawn everywhere else.
    fn expect(&self, calm: &Frame) -> Frame {
        let areas: Vec<Rect> = self.inked.iter().map(|(_, changed)| *changed).collect();
        threshold(calm, &areas)
    }

    /// `expect`, with the runner's own list of boxes: for the walks, which press at random.
    fn expect_listed(&self, calm: &Frame) -> Frame {
        threshold(calm, self.r.black_and_white_boxes())
    }

    /// A page turn through the runner: every box is antialiased again.
    fn redraw(&mut self, change: impl FnOnce(&ui::App)) {
        self.inked.clear();
        self.r.redraw(change);
    }

    fn redraw_clearing(&mut self, change: impl FnOnce(&ui::App)) {
        self.inked.clear();
        self.r.redraw_clearing(change);
    }

    fn refresh(&mut self) -> Result<(), String> {
        self.inked.clear();
        self.r.refresh().map_err(|e| format!("{e:?}"))
    }

    /// The control with `drawn` is held, its press shown: the panel differs from `calm` inside
    /// it. Notes it as inked.
    fn inked_now(&mut self, drawn: Rect, calm: &Frame) -> Result<(), String> {
        let before = Image::of(&self.expect(calm));
        let changed = Image::of(&self.r.controller().panel).changed_from(&before);
        let changed = changed.filter(|c| drawn.holds(*c)).ok_or("no press")?;
        if !self.inked.iter().any(|(d, _)| *d == drawn) {
            self.inked.push((drawn, changed));
        }
        Ok(())
    }

    /// The runner lists exactly one box for each control inked: within its drawn box, and
    /// holding what its press changed.
    ///
    /// A control the page no longer has, once released, has no box: the page draws what is
    /// there as it is.
    fn lists_what_was_inked(&mut self) -> Result<(), String> {
        let controls = ui::controls(self.r.next());
        self.inked
            .retain(|(drawn, _)| controls.iter().any(|c| c.drawn == *drawn));
        let listed = self.r.black_and_white_boxes();
        eq(listed.len(), self.inked.len())
            .map_err(|e| format!("listed {listed:?}, inked {:?}: {e}", self.inked))?;
        for (drawn, changed) in &self.inked {
            let found = listed
                .iter()
                .filter(|b| drawn.holds(**b) && b.holds(*changed));
            eq(found.count(), 1)
                .map_err(|e| format!("{drawn:?} {changed:?} in {listed:?}: {e}"))?;
        }
        Ok(())
    }

    /// The panel shows `calm` with the inked controls' boxes black and white, and the runner
    /// lists exactly those.
    fn shows(&mut self, calm: &Frame) -> Result<(), String> {
        self.lists_what_was_inked()?;
        let expected = self.expect(calm);
        eq(self.r.controller().panel.levels == expected.levels, true)
    }

    /// `shows` for the walks, which take the runner's own list of boxes.
    fn shows_listed(&mut self, calm: &Frame) -> Result<(), String> {
        let expected = self.expect_listed(calm);
        eq(self.r.controller().panel.levels == expected.levels, true)
    }

    /// A page turn: every box is antialiased again, and nothing is left under-driven.
    fn turned(&mut self) -> Result<(), String> {
        eq(
            (self.r.black_and_white_boxes().len(), self.inked.len()),
            (0, 0),
        )?;
        eq(self.r.controller().under_driven(), 0)
    }
}

/// `calm` with every pixel inside `areas` made black or white.
fn threshold(calm: &Frame, areas: &[Rect]) -> Frame {
    let mut frame = Frame {
        panel: E1003,
        levels: calm.levels.clone(),
    };
    for b in areas {
        // The area on the grid, one level a byte.
        let grid = b.aligned(&E1003);
        let mut levels = E1003.unpack(grid.w, &frame.area(grid));
        for y in b.y..b.bottom() {
            for x in b.x..b.right() {
                let at = usize::from(y - grid.y) * usize::from(grid.w) + usize::from(x - grid.x);
                levels[at] = if levels[at] > 7 { 15 } else { 0 };
            }
        }
        let (packed, words) = (E1003.pack(grid.w, &levels), grid.words());
        for (row, y) in (grid.y..grid.bottom()).enumerate() {
            let span = frame.span_mut(grid.x, y, grid.w);
            span.copy_from_slice(&packed[row * words..(row + 1) * words]);
        }
    }
    frame
}

/// How many pixels `held`, a frame the panel showed with a press, drives from `before` to a
/// level that `after` keeps: a DU release does not drive them again, so they stay under-driven.
fn kept_by_the_release(before: &[u16], held: &[u16], after: &[u16]) -> usize {
    let nibbles = |w: u16| (0..4).map(move |n| w >> (4 * n) & 0xF);
    let all = before.iter().zip(held).zip(after);
    let words = all.map(|((b, h), a)| (nibbles(*b), nibbles(*h), nibbles(*a)));
    let kept = words.map(|(b, h, a)| b.zip(h).zip(a).filter(|((b, h), a)| b != h && h == a));
    kept.map(Iterator::count).sum()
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
    for &(name, view) in ui::gallery::views() {
        let mut rig = rig(|app| app.set_view(view))?;
        let (taps, calm) = (taps_of(rig.r.next()), fresh(|app| app.set_view(view)));
        rig.shows(&calm)?;
        // The pager turns the list, which changes the page: its own test taps it.
        for c in ui::controls(rig.r.next())
            .into_iter()
            .filter(|c| c.drawn != DOWN)
        {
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
    // The controls page's controls less the pager's down, plus the calendar page's Close, and
    // Up and Close on each of the cooking frame, the cookbook page and the recipe page.
    eq(seen, 17)
}

pub fn a_tap_in_a_gutter_goes_to_the_nearer_control() -> Result<(), String> {
    let mut rig = rig(|app| app.show_touch_sizes())?;
    let (taps, calm) = (taps_of(rig.r.next()), fresh(|app| app.show_touch_sizes()));
    // The two buttons end at 144 and start at 208, and their tap boxes meet at 176.
    for (x, who, drawn) in [
        (175, "reach-left", Rect::new(32, 1260, 112, 112)),
        (176, "reach-right", Rect::new(208, 1260, 112, 112)),
    ] {
        taps.borrow_mut().clear();
        let (sent, pressed) = rig.tap((x, 1316), &calm)?;
        let inside = pressed.is_some_and(|p| drawn.holds(p));
        eq(
            (sent.len(), inside, taps.borrow().clone()),
            (1, true, vec![who.to_string()]),
        )?;
    }
    // A target is no control, but a tap reaches it: it flips, and flips back.
    let (x, y, w, h) = ui::gallery::target_rect(0);
    let target = Rect::new(x, y, w, h);
    for inked in [true, false] {
        rig.touch(centre(target));
        rig.run(50)?;
        rig.lift();
        rig.settle()?;
        let calm = rig.expect(&calm);
        let changed = Image::of(&rig.r.controller().panel).changed_from(&Image::of(&calm));
        eq(changed.is_some_and(|c| target.holds(c)), inked)?;
    }
    rig.shows(&calm)
}

/// The tap box of the controls page's button `k` of `BUTTONS`.
fn button(app: &ui::App, k: usize) -> Rect {
    let drawn = BUTTONS[k].1;
    let found = ui::controls(app).into_iter().find(|c| c.drawn == drawn);
    found.expect("the button is listed").tap
}

pub fn a_press_that_strays_fires_nothing() -> Result<(), String> {
    let mut rig = rig(|app| app.set_view(View::Controls))?;
    let (taps, calm) = (
        taps_of(rig.r.next()),
        fresh(|app| app.set_view(View::Controls)),
    );
    let tap = button(rig.r.next(), 3);
    let (x, y) = centre(tap);
    let tap_drawn = BUTTONS[3].1;
    // Past the slop, still on the button. Then 5 px, but out of its tap box.
    let edge = tap.bottom() - 2;
    for (from, to) in [((x, y), (x + 40, y)), ((x, edge), (x, edge + 5))] {
        rig.touch(from);
        rig.run(250)?;
        eq(rig.r.controller().panel.levels == calm.levels, false)?;
        rig.inked_now(tap_drawn, &calm)?;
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

pub fn a_touch_during_a_long_load_is_stamped_when_it_happened() -> Result<(), String> {
    let mut rig = rig(|app| app.set_view(View::Type))?;
    // The finger goes down 200 ms from now, on a button of the page that is then loading.
    let drawn = BUTTONS[3].1;
    let on = centre(drawn);
    let down = rig.now() + ms(200);
    rig.r.controller().arriving.push_back((1, Some(on), down));
    rig.r.controller().log.clear();
    rig.redraw(|app| app.set_view(View::Controls));
    while !rig.r.controller().arriving.is_empty() {
        rig.turn()?;
    }
    let at = down;
    (rig.finger, rig.reported) = (Some(on), at);
    rig.run(1500)?;
    rig.inked_now(drawn, &fresh(|app| app.set_view(View::Controls)))?;
    rig.lift();
    rig.settle()?;
    let log = &rig.r.controller().log;
    let (shown, press) = (log[2], log[5]);
    eq(shown.1, Command::Show(E1003.screen(), Waveform::Gc16))?;
    // No look can wait under an update, so the press is the fast table, a load and a show,
    // the first commands after the update's waveform: the model faults on one sent during it.
    let Command::Show(area, Waveform::Du) = press.1 else {
        return Err(format!("{log:?}"));
    };
    eq(
        (log[3].1, log[4].1),
        (Command::Table(true), Command::Load(area)),
    )?;
    eq(drawn.aligned(&E1003).holds(area), true)?;
    let t = rig.r.timings();
    eq((t.len(), t[0].touch, t[0].ink), (1, at, press.0 + ms(13)))?;
    rig.shows(&fresh(|app| app.set_view(View::Controls)))
}

pub fn looks_wait_for_an_update_queued_behind_a_waveform() -> Result<(), String> {
    let mut rig = rig(|app| app.set_view(View::Controls))?;
    let taken = rig.r.looks();
    rig.redraw(|app| app.set_view(View::Type));
    while !rig.r.controller().busy() {
        rig.turn()?;
    }
    // That page's GC16 runs, so the next page's update can only wait: so do its looks.
    rig.redraw(|app| app.set_view(View::Controls));
    let step = rig.r.step().map_err(|e| format!("{e:?}"))?;
    eq((step.sent, rig.r.looks()), (false, taken))?;
    rig.settle()?;
    eq(rig.r.looks(), 2 * taken)
}

pub fn a_page_change_prepares_the_new_page_s_controls() -> Result<(), String> {
    let mut rig = rig(|app| app.set_view(View::Type))?;
    eq((ui::controls(rig.r.next()).len(), rig.r.looks()), (0, 0))?;
    rig.redraw(|app| app.set_view(View::Controls));
    rig.settle()?;
    let (taps, calm) = (
        taps_of(rig.r.next()),
        fresh(|app| app.set_view(View::Controls)),
    );
    rig.shows(&calm)?;
    let controls = ui::controls(rig.r.next());
    eq(rig.r.looks(), controls.len())?;
    let steady: Vec<_> = controls.iter().filter(|c| c.drawn != DOWN).collect();
    for c in &steady {
        let (sent, _) = rig.tap(centre(c.tap), &calm)?;
        eq(sent.len(), 1)?;
    }
    eq(
        (taps.borrow().len(), rig.r.looks()),
        (steady.len(), controls.len()),
    )
}

/// Looks were prepared and pressed on one page; the next page shows as drawn, and each of its
/// controls presses to its own look, not to anything the last page left in the pressed frame.
pub fn a_page_turn_after_looks_were_prepared_shows_the_new_page() -> Result<(), String> {
    let mut rig = rig(|app| app.set_view(View::Controls))?;
    let calm = fresh(|app| app.set_view(View::Controls));
    rig.tap(centre(button(rig.r.next(), 3)), &calm)?;
    for view in [
        View::Reach,
        View::Controls,
        View::ReachWidget,
        View::Controls,
    ] {
        rig.redraw(|app| app.set_view(view));
        rig.settle()?;
        let calm = fresh(|app| app.set_view(view));
        rig.turned()?;
        rig.shows(&calm)?;
        // The pressed frame holds nothing the panel could show before a press.
        eq(rig.r.shown().levels == calm.levels, true)?;
        for c in ui::controls(rig.r.next())
            .into_iter()
            .filter(|c| c.drawn != DOWN)
        {
            let (sent, pressed) = rig.tap(centre(c.tap), &calm)?;
            let inside = pressed.is_some_and(|p| c.drawn.holds(p));
            eq((view, sent.len(), inside), (view, 1, true))?;
            rig.shows(&calm)?;
        }
    }
    Ok(())
}

pub fn a_touch_read_before_the_tap_ahead_of_it_is_given_out_presses_the_old_page()
-> Result<(), String> {
    let mut rig = rig(|app| app.set_view(View::Controls))?;
    let buttons = fresh(|app| app.set_view(View::Controls));
    // Any tap turns the page.
    let app = rig.r.next().as_weak();
    rig.r
        .next()
        .on_tapped(move |_| app.unwrap().set_view(View::Type));
    let (drawn, on) = (BUTTONS[3].1, centre(BUTTONS[3].1));
    rig.touch(on);
    rig.run(300)?;
    // The lift and the next touch are read together, with no step between.
    rig.lift();
    rig.touch(on);
    rig.run(300)?;
    // The button is still pressed, as it was, and the new page waits for its release.
    let pressed = Image::of(&rig.r.controller().panel).changed_from(&Image::of(&buttons));
    eq(pressed.is_some_and(|p| drawn.holds(p)), true)?;
    rig.lift();
    rig.settle()?;
    let events = [Event::Down(on), Event::Tap(on)].repeat(2);
    eq(&rig.events, &events)?;
    rig.shows(&fresh(|app| app.set_view(View::Type)))
}

pub fn a_change_retakes_only_the_looks_it_goes_over() -> Result<(), String> {
    let page = |app: &ui::App| {
        app.set_view(View::SizedPage);
        app.set_probe_width(1872.0);
        app.set_probe_height(1404.0);
    };
    let mut rig = rig(page)?;
    let (back, close) = (ui::controls(rig.r.next())[0], ui::controls(rig.r.next())[1]);
    eq(rig.r.looks(), 2)?;
    // A shorter word for Back: the update is over Back alone.
    rig.r.controller().log.clear();
    rig.r.change(|app| app.set_probe_back("Home".into()));
    rig.settle()?;
    let now = ui::controls(rig.r.next());
    eq(
        (now[0] == back, now[1] == close, rig.r.looks()),
        (false, true, 3),
    )?;
    // Back is loaded again; Close still waits, so its press is one command.
    let loads = |c: &Command| matches!(c, Command::Load(_));
    eq(
        rig.r
            .controller()
            .log
            .iter()
            .filter(|(_, c)| loads(c))
            .count(),
        2,
    )?;
    let calm = fresh(|app| {
        page(app);
        app.set_probe_back("Home".into());
    });
    let (sent, _) = rig.tap(centre(close.tap), &calm)?;
    eq(sent.len(), 1)?;
    rig.shows(&calm)
}

pub fn a_finger_held_through_a_page_load_is_one_touch() -> Result<(), String> {
    let mut rig = rig(|app| app.set_view(View::Type))?;
    // A report every 10 ms through a load of over a second, all taken after it.
    rig.touch((900, 1300));
    let start = rig.now();
    for i in 1..=100 {
        let read = (1, Some((900, 1300)), start + ms(10 * i));
        rig.r.controller().arriving.push_back(read);
    }
    rig.redraw(|app| app.set_view(View::Controls));
    while rig.now() < start + ms(1000) {
        rig.turn()?;
    }
    rig.run(1500)?;
    rig.lift();
    rig.settle()?;
    let events = vec![Event::Down((900, 1300)), Event::Tap((900, 1300))];
    eq(&rig.events, &events)?;
    rig.shows(&fresh(|app| app.set_view(View::Controls)))
}

pub fn paging_through_every_view_ends_on_a_fresh_render() -> Result<(), String> {
    let mut gallery = Gallery::default();
    let mut rig = rig(|app| gallery.apply(app))?;
    for _ in ui::gallery::views() {
        // Two fingers, down and up.
        let now = rig.now();
        rig.r.report(2, Some((900, 700)), now);
        rig.lift_on(&mut gallery)?;
        rig.shows(&fresh(|app| gallery.apply(app)))?;
    }
    eq(gallery, Gallery::default())
}

/// The update pop-up reaches the panel with no touch, as one GC16 over its box and its shadow:
/// the firmware waits for the runner to settle on it, then restarts.
pub fn the_update_pop_up_is_one_gc16_over_its_box() -> Result<(), String> {
    let mut rig = rig(|app| ui::gallery::show(app, View::Dashboard))?;
    rig.settle()?;
    rig.r.controller().log.clear();
    ui::update_notice::show_on(&mut rig.r, None);
    rig.settle()?;
    let shows: Vec<(Rect, Waveform)> = (rig.r.controller().log.iter())
        .filter_map(|(_, c)| match *c {
            Command::Show(area, waveform) => Some((area, waveform)),
            _ => None,
        })
        .collect();
    eq(shows.len(), 1)?;
    let (area, waveform) = shows[0];
    eq(waveform, Waveform::Gc16)?;
    eq(area.holds(crate::update_notice::BOX), true)?;
    let screen = E1003.screen();
    eq(
        u32::from(area.w) * u32::from(area.h) < u32::from(screen.w) * u32::from(screen.h) / 4,
        true,
    )
}

/// The firmware's loop once the pop-up is asked for: steps, and no touch report, for up to `by`
/// ms or until the runner has settled.
fn steps_only(rig: &mut Rig, by: u64) -> Result<(), String> {
    let end = rig.now() + ms(by);
    while !rig.r.settled() && rig.now() < end {
        rig.r.step().map_err(|e| format!("{e:?}"))?;
        rig.r.controller().wait(ms(1));
    }
    Ok(())
}

/// The controls page with the pop-up over it, drawn fresh.
fn fresh_with_the_pop_up() -> Frame {
    fresh(|app| {
        app.set_view(View::Controls);
        ui::update_notice::show(app, None);
    })
}

/// A finger resting on a control when the pop-up is asked for does not hold it back: the press
/// ends with no tap, and the runner settles with no lift reported.
pub fn a_finger_on_a_control_does_not_hold_the_update_pop_up_back() -> Result<(), String> {
    let mut rig = rig(|app| app.set_view(View::Controls))?;
    let taps = taps_of(rig.r.next());
    rig.settle()?;
    rig.touch(centre(BUTTONS[3].1));
    rig.run(300)?;
    ui::update_notice::show_on(&mut rig.r, None);
    steps_only(&mut rig, 3000)?;
    eq(rig.r.settled(), true)?;
    eq(taps.borrow().len(), 0)?;
    eq(
        rig.r.controller().panel.levels == fresh_with_the_pop_up().levels,
        true,
    )
}

/// A control pressed since the last whole-screen draw is black and white in its box. The pop-up
/// over it is not: the panel shows what a fresh draw would.
pub fn the_update_pop_up_is_antialiased_over_a_control_pressed_before() -> Result<(), String> {
    let mut rig = rig(|app| app.set_view(View::Controls))?;
    let calm = fresh(|app| app.set_view(View::Controls));
    rig.tap(centre(BUTTONS[3].1), &calm)?;
    eq(rig.r.black_and_white_boxes().len(), 1)?;
    ui::update_notice::show_on(&mut rig.r, None);
    steps_only(&mut rig, 3000)?;
    eq(rig.r.settled(), true)?;
    eq(
        rig.r.controller().panel.levels == fresh_with_the_pop_up().levels,
        true,
    )
}

pub fn a_swipe_turns_the_page_and_taps_nothing() -> Result<(), String> {
    let mut gallery = Gallery::default();
    while gallery.view() != View::Controls {
        gallery.next();
    }
    let mut rig = rig(|app| gallery.apply(app))?;
    let taps = taps_of(rig.r.next());
    // From the middle of the text button: it is pressed, and released as the finger strays.
    let (x, y) = centre(BUTTONS[3].1);
    for (to, page) in [(x - 200, View::Type), (x + 200, View::Controls)] {
        rig.touch((x, y));
        rig.run(100)?;
        rig.touch((to, y));
        rig.run(100)?;
        rig.lift_on(&mut gallery)?;
        eq((gallery.view(), taps.borrow().len()), (page, 0))?;
        rig.shows(&fresh(|app| gallery.apply(app)))?;
    }
    Ok(())
}

pub fn a_refresh_sends_the_whole_screen_and_prepares_the_controls_again() -> Result<(), String> {
    let mut rig = rig(|app| app.set_view(View::Controls))?;
    let calm = fresh(|app| app.set_view(View::Controls));
    // A panel that has lost its place, and a press that was on its way.
    rig.r.controller().panel.levels.fill(0);
    rig.touch(centre(BUTTONS[3].1));
    rig.run(20)?;
    rig.r.controller().log.clear();
    rig.refresh().map_err(|e| format!("{e:?}"))?;
    rig.lift();
    rig.settle()?;
    let log = &rig.r.controller().log;
    let whole = Command::Show(E1003.screen(), Waveform::Gc16);
    eq(log.iter().filter(|(_, c)| *c == whole).count(), 1)?;
    rig.shows(&calm)?;
    let looks = rig.r.looks();
    let (sent, _) = rig.tap(centre(BUTTONS[3].1), &calm)?;
    eq((sent.len(), rig.r.looks() >= looks), (1, true))
}

pub fn a_change_can_clear_ghosts() -> Result<(), String> {
    let mut rig = rig(|app| app.set_view(View::Type))?;
    rig.r.controller().log.clear();
    rig.redraw_clearing(|app| app.set_view(View::Controls));
    rig.settle()?;
    let whole = Command::Show(E1003.screen(), Waveform::Gc16);
    let shows = rig.r.controller().log.iter().filter(|(_, c)| *c == whole);
    eq(shows.count(), 2)?;
    rig.shows(&fresh(|app| app.set_view(View::Controls)))
}

/// A seeded script of page changes, taps, strayed presses and changes under a finger, checked
/// against a twin app drawn whole.
pub fn the_kept_frame_equals_a_fresh_render_after_every_step() -> Result<(), String> {
    let mut seed = 0x2545_f491_u32;
    let mut rand = move |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (seed % n as u32) as usize
    };
    let pages = [View::Controls, View::Type];
    let mut rig = rig(|app| app.show_touch_sizes())?;
    let (twin, twin_app) = Surface::new(E1003, ui::app);
    twin_app.show_touch_sizes();
    twin_app.show().unwrap();
    let flip = |app: &ui::App, i: usize| {
        let lit = app.get_lit();
        lit.set_row_data(i, !lit.row_data(i).unwrap());
    };
    let kept = |rig: &Rig, step: usize| {
        let expected = rig.expect_listed(&twin.render(&Zones::default()));
        let same = rig.r.shown().levels == expected.levels;
        same.then_some(()).ok_or(format!("step {step}"))
    };
    for step in 0..48 {
        let controls = ui::controls(rig.r.next());
        let (x, y, w, h) = ui::gallery::target_rect(rand(32));
        let at = match controls.get(rand(controls.len() + 2)) {
            Some(c) => centre(c.tap),
            None => centre(Rect::new(x, y, w, h)),
        };
        match rand(4) {
            0 => {
                // Alternates with the touch sizes, where a tap or a flip moves pixels.
                let touch_sizes = twin_app.get_view() != View::TouchSizes;
                let view = [pages[rand(pages.len())], View::TouchSizes][usize::from(touch_sizes)];
                rig.redraw(|app| app.set_view(view));
                twin_app.set_view(view);
            }
            1 => {
                rig.touch(at);
                rig.run(10 + 10 * rand(20) as u64)?;
                rig.lift();
                // The tap reaches the component in the step that gives it out.
                rig.turn()?;
                twin.tap(at.0, at.1);
            }
            2 => {
                rig.touch(at);
                rig.run(60)?;
                rig.touch((at.0, (at.1 + 300) % 1404));
                rig.run(30)?;
                rig.lift();
                rig.turn()?;
            }
            _ => {
                let target = rand(32);
                rig.touch(at);
                rig.run(30)?;
                rig.r.change(|app| flip(app, target));
                flip(&twin_app, target);
                kept(&rig, step)?;
                rig.run(40)?;
                rig.lift();
                rig.turn()?;
                twin.tap(at.0, at.1);
            }
        }
        kept(&rig, step)?;
        rig.settle()?;
        kept(&rig, step)?;
        rig.shows_listed(&twin.render(&Zones::default()))
            .map_err(|e| format!("step {step}: {e}"))?;
    }
    Ok(())
}

/// The pages of large glyphs and bleeding ink are static, so each change is a page or layout
/// swap through `advance`.
pub fn the_kept_frame_equals_a_fresh_render_across_the_ink_heavy_pages() -> Result<(), String> {
    let states = [
        (View::Type, "overview"),
        (View::Dashboard, "overview"),
        (View::Dashboard, "test-columns"),
        (View::TouchSizes, "overview"),
        (View::Controls, "overview"),
    ];
    let mut seed = 0x9e37_79b9_u32;
    let mut rand = move |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (seed % n as u32) as usize
    };
    let mut rig = rig(|app| app.show_touch_sizes())?;
    let (twin, twin_app) = Surface::new(E1003, ui::app);
    twin_app.show_touch_sizes();
    twin_app.show().unwrap();
    // Every state in turn, then a seeded walk.
    let mut walk: Vec<usize> = (0..states.len()).collect();
    walk.extend((0..40).map(|_| rand(states.len())));
    for (step, i) in walk.into_iter().enumerate() {
        let (view, layout) = states[i];
        let show = |app: &ui::App| {
            app.set_view(view);
            app.show_layout(layout);
        };
        rig.r.change(show);
        show(&twin_app);
        if view == View::TouchSizes {
            let target = rand(32);
            let flip = |app: &ui::App| {
                let lit = app.get_lit();
                lit.set_row_data(target, !lit.row_data(target).unwrap());
            };
            rig.r.change(flip);
            flip(&twin_app);
        }
        let same = rig.r.shown().levels == twin.render(&Zones::default()).levels;
        same.then_some(()).ok_or(format!("step {step}: kept"))?;
        rig.settle()?;
        rig.shows_listed(&twin.render(&Zones::default()))
            .map_err(|e| format!("step {step}: {e}"))?;
    }
    Ok(())
}

/// The Today card, with its label and the pager, and 12 px of ink bleed: a page of its list is
/// an update inside it.
const TODAY: Rect = Rect::new(20, 236, 584, 916);

/// `Controls` with the Today list on page `n`, drawn whole.
fn fresh_today(n: i32) -> Frame {
    fresh(|app| {
        app.set_view(View::Controls);
        app.set_today_page(n);
    })
}

/// A tap on the Today pager turns the list on the panel by updates inside the card, never the
/// whole screen: 1 / 3 to 3 / 3 and back, the panel each time as a fresh page on that page.
pub fn a_page_of_the_today_list_is_a_partial_update_over_its_card() -> Result<(), String> {
    let mut rig = rig(|app| app.set_view(View::Controls))?;
    let (taps, mut calm) = (taps_of(rig.r.next()), fresh_today(1));
    rig.shows(&calm)?;
    let whole = Command::Show(E1003.screen(), Waveform::Gc16);
    for (by, n) in [(DOWN, 2), (DOWN, 3), (UP, 2), (UP, 1)] {
        let (_, pressed) = rig.tap(centre(by), &calm)?;
        eq(pressed.is_some_and(|p| by.holds(p)), true)?;
        let log = rig.r.controller().log.clone();
        let areas: Vec<Rect> = (log.iter())
            .filter_map(|(_, c)| match *c {
                Command::Load(a) | Command::Show(a, _) => Some(a),
                Command::Table(_) => None,
            })
            .collect();
        eq(log.iter().any(|(_, c)| *c == whole), false)?;
        eq(areas.iter().all(|a| TODAY.holds(*a)), true).map_err(|e| format!("to {n}: {e}"))?;
        // The list turned: some update is taller than the chevron's press.
        eq(areas.iter().any(|a| a.h > by.h), true)?;
        let after = fresh_today(n);
        let changed = Image::of(&after).changed_from(&Image::of(&calm));
        eq(changed.is_some_and(|c| TODAY.holds(c)), true)?;
        rig.shows(&after)?;
        calm = after;
    }
    let turned = ["next", "next", "previous", "previous"].map(String::from);
    eq(taps.borrow().clone(), turned.to_vec())
}

/// A tap on these pages changes no pixel of the page: only the control's own area is loaded or
/// shown, and both shows are DU, as its box is black and white from the press. The press
/// under-drives on the fast table, so the test counts the pixels that stay under-driven.
pub fn an_ordinary_tap_changes_nothing_under_the_held_control() -> Result<(), String> {
    let mut light = 0;
    let mut rig = rig(|app| app.set_view(View::Controls))?;
    let calm = fresh(|app| app.set_view(View::Controls));
    let mut released = 0;
    for c in ui::controls(rig.r.next())
        .into_iter()
        .filter(|c| c.drawn != DOWN)
    {
        rig.tap(centre(c.tap), &calm)?;
        let log = rig.r.controller().log.clone();
        let areas: Vec<Rect> = (log.iter())
            .filter_map(|(_, c)| match *c {
                Command::Load(a) | Command::Show(a, _) => Some(a),
                Command::Table(_) => None,
            })
            .collect();
        let shows: Vec<Waveform> = (log.iter())
            .filter_map(|(_, c)| match *c {
                Command::Show(_, w) => Some(w),
                _ => None,
            })
            .collect();
        eq(areas.iter().all(|a| *a == areas[0]), true)?;
        eq(shows, vec![Waveform::Du, Waveform::Du])?;
        rig.shows(&calm)?;
        // Each control's pixels are its own, so what it left adds to what the others did.
        light += rig.light;
        eq(rig.r.controller().under_driven(), light)?;
        released += 1;
    }
    eq(released, 10)?;
    // Some control's press drove a pixel its release keeps.
    eq(light > 0, true)
}

/// `view` with the clock at `minute`, drawn whole through the app's cuts.
fn fresh_through_cuts(view: View, minute: i64) -> Frame {
    let (surface, app) = Surface::new(E1003, ui::app);
    let mut kept = Kept::new(&app);
    say(&app, &seen(&sample_state(), minute), &mut kept);
    app.set_view(view);
    app.show().unwrap();
    let cut = ui::cuts(&app);
    surface.render(&Zones {
        pictures: &[],
        cut: &cut,
    })
}

/// The panel's commands since `log` was last cleared, less the table switches.
fn sent(rig: &mut Rig) -> Vec<Command> {
    let log = &rig.r.controller().log;
    let all = log.iter().map(|(_, c)| *c);
    all.filter(|c| !matches!(c, Command::Table(_))).collect()
}

/// A runner on `view`, saying minute `from`, with the clock's widest times.
fn ticking(view: View, from: i64) -> Result<(Rig, Kept), String> {
    let mut rig = rig(|app| app.set_view(view))?;
    let mut kept = Kept::new(rig.r.next());
    rig.r
        .change(|app| say(app, &seen(&sample_state(), from), &mut kept));
    rig.settle()?;
    rig.r.controller().log.clear();
    Ok((rig, kept))
}

const MINUTE: i64 = 9 * 60 + 41;

pub fn a_minute_on_the_runner_is_one_load_and_one_du_show() -> Result<(), String> {
    let (mut rig, mut kept) = ticking(View::Dashboard, MINUTE)?;
    rig.r
        .change(|app| say(app, &seen(&sample_state(), MINUTE + 1), &mut kept));
    rig.settle()?;
    let sent = sent(&mut rig);
    let [Command::Load(load), Command::Show(area, Waveform::Du)] = sent[..] else {
        return Err(format!("sent {sent:?}"));
    };
    eq(load, area)?;
    let cut = ui::cuts(rig.r.next())[0].aligned(&E1003);
    eq(cut.holds(area), true)?;
    eq(
        rig.r.controller().panel.levels == fresh_through_cuts(View::Dashboard, MINUTE + 1).levels,
        true,
    )
}

pub fn a_minute_behind_a_page_change_is_folded_into_its_gc16() -> Result<(), String> {
    let (mut rig, mut kept) = ticking(View::Controls, MINUTE)?;
    // The page change is queued, and the minute comes while it waits.
    rig.redraw(|app| app.set_view(View::Dashboard));
    rig.r
        .change(|app| say(app, &seen(&sample_state(), MINUTE + 1), &mut kept));
    rig.settle()?;
    let shows: Vec<Waveform> = sent(&mut rig)
        .iter()
        .filter_map(|c| match c {
            Command::Show(_, w) => Some(*w),
            _ => None,
        })
        .collect();
    eq(shows, vec![Waveform::Gc16])?;
    eq(
        rig.r.controller().panel.levels == fresh_through_cuts(View::Dashboard, MINUTE + 1).levels,
        true,
    )
}

pub fn a_minute_ahead_of_a_page_change_is_replaced_by_it() -> Result<(), String> {
    let (mut rig, mut kept) = ticking(View::Dashboard, MINUTE)?;
    rig.r
        .change(|app| say(app, &seen(&sample_state(), MINUTE + 1), &mut kept));
    rig.redraw(|app| app.set_view(View::Controls));
    rig.settle()?;
    let shows: Vec<Waveform> = sent(&mut rig)
        .iter()
        .filter_map(|c| match c {
            Command::Show(_, w) => Some(*w),
            _ => None,
        })
        .collect();
    eq(shows, vec![Waveform::Gc16])?;
    eq(
        rig.r.controller().panel.levels == fresh_through_cuts(View::Controls, MINUTE + 1).levels,
        true,
    )
}

/// `sample_state` with the clock's days named `today` and `tomorrow`, as (weekday, date).
fn named(
    today: (&'static str, &'static str),
    tomorrow: (&'static str, &'static str),
) -> DashState<'static> {
    use protocol::{Clock, Day, Slot, Widget, overview};
    let day = |starts, (weekday, date)| Day {
        starts: UtcSeconds(starts),
        weekday,
        date,
    };
    let mut home = sample_state();
    home.slots = vec![Slot {
        id: overview::TOP_1,
        widget: Widget::Clock(Clock {
            today: day(0, today),
            tomorrow: day(86_400, tomorrow),
        }),
    }]
    .into();
    home
}

/// The dashboard of `home` at `minute`, drawn whole through the app's cuts.
fn fresh_home(home: &DashState<'static>, minute: i64) -> Frame {
    let (surface, app) = Surface::new(E1003, ui::app);
    let mut kept = Kept::new(&app);
    say(&app, &seen(home, minute), &mut kept);
    app.set_view(View::Dashboard);
    app.show().unwrap();
    let cut = ui::cuts(&app);
    surface.render(&Zones {
        pictures: &[],
        cut: &cut,
    })
}

/// Midnight in `home`, after a few minutes have left their digits in the DU list: the cleanup
/// is one GC16 over the digits and the names, however far the names' first changed glyph is
/// from the digits, and the panel ends on the fresh page with nothing left under DU.
fn midnight_cleaned(home: &DashState<'static>) -> Result<(), String> {
    const H: i64 = 60;
    let mut rig = rig(|app| app.set_view(View::Dashboard))?;
    let mut kept = Kept::new(rig.r.next());
    for minute in 23 * H + 55..24 * H {
        rig.r.change(|app| say(app, &seen(home, minute), &mut kept));
        rig.settle()?;
    }
    eq(rig.r.du_areas().areas().is_empty(), false)?;
    rig.r.controller().log.clear();
    rig.r.change(|app| say(app, &seen(home, 24 * H), &mut kept));
    let slot = ui::dashboard::clock_slot(rig.r.next());
    eq(rig.r.clean_up(&[slot]), render::Cleanup::Areas(1))?;
    rig.settle()?;
    let shows: Vec<(Rect, Waveform)> = sent(&mut rig)
        .iter()
        .filter_map(|c| match c {
            Command::Show(a, w) => Some((*a, *w)),
            _ => None,
        })
        .collect();
    let [(area, Waveform::Gc16)] = shows[..] else {
        return Err(format!("shows {shows:?}"));
    };
    eq(slot.holds(area), true).map_err(|e| format!("{area:?} in {slot:?}: {e}"))?;
    eq(area.right() > slot.x + 32, true).map_err(|e| format!("right: {e}"))?;
    eq(
        (rig.r.du_areas().areas().len(), rig.r.du_areas().whole()),
        (0, false),
    )?;
    eq(rig.r.black_and_white_boxes().is_empty(), true).map_err(|e| format!("boxes: {e}"))?;
    eq(
        rig.r.controller().panel.levels == fresh_home(home, 24 * H).levels,
        true,
    )
    .map_err(|e| format!("panel: {e}"))?;
    let kept = rig.r.shown().levels.clone();
    eq(kept == rig.r.controller().panel.levels, true)
}

pub fn midnight_and_its_cleanup_are_one_gc16_over_the_digits_and_the_names() -> Result<(), String> {
    midnight_cleaned(&crate::clock::clock_only(sample_state()))
}

/// Each weekday's turn in English, the dates running on, one GC16 each.
pub fn all_seven_weekday_turns_are_one_gc16() -> Result<(), String> {
    let days = [
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
        "Sunday",
    ];
    let dates = [
        "8 December",
        "9 December",
        "10 December",
        "11 December",
        "12 December",
        "13 December",
        "14 December",
        "15 December",
    ];
    for n in 0..7 {
        let home = named((days[n], dates[n]), (days[(n + 1) % 7], dates[n + 1]));
        midnight_cleaned(&home)
            .map_err(|e| format!("{} to {}: {e}", days[n], days[(n + 1) % 7]))?;
    }
    Ok(())
}

/// Long weekdays and dates that differ late, in other languages.
pub fn weekday_turns_in_other_languages_are_one_gc16() -> Result<(), String> {
    let turns = [
        (
            ("martes", "9 de diciembre"),
            ("miércoles", "10 de diciembre"),
        ),
        (("Samstag", "13. Dezember"), ("Sonntag", "14. Dezember")),
        (("mardi", "9 décembre"), ("mercredi", "10 décembre")),
        (("Sonntag", "31. Dezember"), ("Montag", "1. Januar")),
    ];
    for (today, tomorrow) in turns {
        midnight_cleaned(&named(today, tomorrow))
            .map_err(|e| format!("{} to {}: {e}", today.0, tomorrow.0))?;
    }
    Ok(())
}
