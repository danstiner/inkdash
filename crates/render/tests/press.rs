//! The press scheduler on the model controller, with hand-made controls.

use std::time::Duration;

use render::model::{Command, Model};
use render::{Control, ControlBox, Controller, E1003, Frame, Look, Rect, Scheduler};
use render::{Update, Waveform, diff};

use Do::{Cancel, Flip, Lift, Touch};

/// Each control's drawn box and the level of its top row. The kept frame is black and white over a
/// pressed control's box, so every level is. C and D are 1 px apart: on the 4-px grid their areas overlap, so D,
/// placed after C, has no look.
const BOXES: [(Rect, u8); 4] = [
    (Rect::new(100, 100, 200, 80), 0),
    (Rect::new(400, 100, 200, 80), 0),
    (Rect::new(100, 300, 102, 80), 0),
    (Rect::new(203, 300, 100, 80), 0),
];
/// On A, and in B's reach: outside its drawn box, inside its tap box.
const ON_A: Do = Touch(200, 140);
const BY_B: Do = Touch(390, 190);
/// The page is 16 cells of 208 by 100 px, four to a row, and a flipped cell is inverted. A is
/// in cell 4 and B across 5 and 6; cell 0 is beside every control's area.
const GRID: Rect = Rect::new(96, 0, 832, 400);
/// A grey pixel in cells 4 and 12, beside A and C: a flip there ends grey, whatever the controls.
const GREYS: [(u16, u16); 2] = [(96, 195), (96, 395)];
const OVER_A: u16 = 1 << 4;
const OVER_B: u16 = 3 << 5;
const BESIDE: u16 = 1;

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// The screen's levels over `area` while control `pressed` is pressed and the cells in
/// `flips` are flipped: a box is white under its top row, and black while pressed.
fn levels(area: Rect, pressed: usize, flips: u16) -> Vec<u16> {
    let points = (area.y..area.bottom()).flat_map(|y| (area.x..area.right()).map(move |x| (x, y)));
    let level = |(x, y): (u16, u16)| {
        let level = match BOXES.iter().position(|(r, _)| r.contains(x, y)) {
            Some(i) if i == pressed => 0,
            Some(i) if y == BOXES[i].0.y => BOXES[i].1,
            _ if GREYS.contains(&(x, y)) => 7,
            _ => 15,
        };
        let flipped = GRID.contains(x, y) && (flips >> ((x - 96) / 208 + y / 100 * 4)) & 1 == 1;
        if flipped { 15 - level } else { level }
    };
    E1003.pack(area.w, &points.map(level).collect::<Vec<u8>>())
}

/// Xorshift: the same numbers on every run.
fn rand(seed: &mut u32, n: u16) -> u16 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 17;
    *seed ^= *seed << 5;
    (*seed % u32::from(n)) as u16
}

/// Each look is the control's drawn box on the grid, and each tap box is 16 px wider all round.
fn controls() -> Vec<Control> {
    let control = |(_, &(drawn, _)): (usize, &(Rect, u8))| {
        let look = Look {
            area: drawn.aligned(&E1003),
        };
        let tap = Rect::new(drawn.x - 16, drawn.y - 16, drawn.w + 32, drawn.h + 32);
        let boxes = ControlBox { drawn, tap };
        Control { boxes, look }
    };
    BOXES.iter().enumerate().map(control).collect()
}

/// What the pressed frame holds outside a live look. No page uses this grey.
const POISON: u8 = 5;

fn at(frame: &Frame, r: Rect) -> Vec<u16> {
    frame.area(r)
}

#[derive(Clone, Copy)]
enum Do {
    Touch(u16, u16),
    Lift,
    Cancel,
    /// An update that flips these cells, then the controls as they now look.
    Flip(u16),
}

/// Gives `s` the controls as they look with `flips`. A look asked for is laid down in
/// `pressed`, at its own place.
fn set_controls(s: &mut Scheduler, pressed: &mut Frame, flips: u16) {
    let controls = controls();
    let boxes: Vec<ControlBox> = controls.iter().map(|c| c.boxes).collect();
    s.set_controls(&boxes, |b| {
        let i = controls.iter().position(|c| c.boxes == *b)?;
        let look = controls[i].look;
        for y in look.area.y..look.area.bottom() {
            let row = Rect::new(look.area.x, y, look.area.w, 1);
            let words = levels(row, i, flips);
            pressed.span_mut(row.x, y, row.w).copy_from_slice(&words);
        }
        Some(look)
    });
}

/// A model showing every control, and a scheduler that has settled on it.
struct Rig {
    m: Model,
    s: Scheduler,
    looks: Vec<Look>,
    /// The pressed frame: a live look's area, and the poison anywhere else.
    pressed: Frame,
    flips: u16,
    /// The kept frame's levels: the page with nothing pressed.
    page: Vec<u16>,
    /// When the scheduler first settled, and the panel's hash then.
    start: Duration,
    began: u32,
    /// The presses whose ink started, as `take_inked` gave them.
    inked: Vec<(usize, Rect)>,
}

impl Rig {
    fn new() -> Self {
        let (mut m, mut s, mut looks) = (Model::new(E1003), Scheduler::new(E1003), Vec::new());
        let mut pressed = Frame::filled(E1003, POISON);
        // The panel shows the page, greys and all.
        let screen = E1003.screen();
        m.load(screen, screen, &levels(screen, usize::MAX, 0))
            .unwrap();
        m.show(screen, Waveform::Gc16).unwrap();
        Controller::wait(&mut m).unwrap();
        for Control { look, .. } in controls() {
            m.load(look.area, look.area, &levels(look.area, usize::MAX, 0))
                .unwrap();
            m.show(look.area, Waveform::Gc16).unwrap();
            Controller::wait(&mut m).unwrap();
            looks.push(look);
        }
        m.log.clear();
        set_controls(&mut s, &mut pressed, 0);
        let (flips, start, began) = (0, Duration::ZERO, m.panel.hash());
        let mut rig = Self {
            m,
            s,
            looks,
            pressed,
            flips,
            page: levels(E1003.screen(), usize::MAX, 0),
            start,
            began,
            inked: Vec::new(),
        };
        // Idle: every pressed look into memory, then the fast table. D has no look.
        rig.steps(None);
        assert_eq!(rig.said(), "A:load B:load C:load fast");
        rig.m.log.clear();
        rig.start = rig.m.now();
        rig
    }

    /// Steps until `to` ms after the start, or until settled. Time passes only when there is
    /// nothing to do. A step is one command, and the model faults on none.
    fn steps(&mut self, to: Option<u64>) {
        for n in 0.. {
            // Each turn is a command or a ms of the model's time.
            assert!(to.is_some() || n < 100_000, "never settled");
            let left = to.map(|t| (self.start + ms(t)).saturating_sub(self.m.now()));
            if left.is_some_and(|l| l.is_zero()) {
                return;
            }
            let sent = self.m.log.len();
            let did = self
                .s
                .step(&mut self.m, &self.page, &self.pressed.levels)
                .expect("the model faulted");
            assert_eq!(self.m.log.len(), sent + usize::from(did));
            self.inked.extend(self.s.take_inked());
            if !did && to.is_none() && self.s.settled() {
                return;
            } else if !did {
                self.m.wait(left.unwrap_or(ms(1)).min(ms(1)));
            }
        }
    }

    /// Each event at its time in ms after the start.
    fn play(&mut self, script: &[(u64, Do)]) {
        for &(time, what) in script {
            self.steps(Some(time));
            let now = self.start + ms(time);
            match what {
                Touch(x, y) => drop(self.s.touch((x, y), now)),
                Lift => self.s.lift(now),
                Cancel => self.s.cancel(now),
                Flip(cells) => {
                    let update = self.flip(cells);
                    self.s.update(update);
                    set_controls(&mut self.s, &mut self.pressed, self.flips);
                }
            }
        }
    }

    /// Flips `cells`: the update that draws it. The looks are as they will then be.
    fn flip(&mut self, cells: u16) -> Update {
        let cell = |i: u16| Rect::new(96 + i % 4 * 208, i / 4 * 100, 208, 100);
        let flipped = (0..16).filter(|i| (cells >> i) & 1 == 1).map(cell);
        let area = flipped.reduce(|a, b| a.union(&b)).unwrap();
        let old = levels(area, usize::MAX, self.flips);
        self.flips ^= cells;
        self.looks = controls().into_iter().map(|c| c.look).collect();
        self.page = levels(E1003.screen(), usize::MAX, self.flips);
        diff(&E1003, area, &old, &levels(area, usize::MAX, self.flips)).unwrap()
    }

    /// The panel shows the page with nothing pressed, driven in full.
    fn is_as_expected(&self) -> bool {
        let page = levels(E1003.screen(), usize::MAX, self.flips);
        self.m.panel.levels == page && self.m.under_driven() == 0
    }

    /// The script, then on until settled.
    fn run(&mut self, script: &[(u64, Do)]) {
        self.play(script);
        self.steps(None);
    }

    /// The commands in the log: a table as `fast` or `real`, a load or a show as its
    /// control, or `U` for an update, and `load` or the waveform.
    fn said(&self) -> String {
        let name = |area| {
            let control = self.looks.iter().position(|l| l.area == area);
            control.map_or("U", |i| ["A", "B", "C", "D"][i])
        };
        let word = |&(_, command): &(Duration, Command)| match command {
            Command::Table(fast) => if fast { "fast" } else { "real" }.to_string(),
            Command::Load(area) => format!("{}:load", name(area)),
            Command::Show(area, waveform) => format!("{}:{waveform:?}", name(area)),
        };
        self.m.log.iter().map(word).collect::<Vec<_>>().join(" ")
    }

    /// Control `i`'s area of the pressed frame.
    fn pressed_at(&self, i: usize) -> Vec<u16> {
        at(&self.pressed, self.looks[i].area)
    }

    /// Control `i`'s area of the kept frame.
    fn page_at(&self, i: usize) -> Vec<u16> {
        at(
            &Frame {
                panel: E1003,
                levels: self.page.clone(),
            },
            self.looks[i].area,
        )
    }

    fn waits(&self, i: usize) -> bool {
        at(&self.m.memory, self.looks[i].area) == self.pressed_at(i)
    }

    /// The controller's memory is the page, except where a live look's pressed look waits:
    /// nothing was loaded from the pressed frame anywhere else, so none of the poison is in it.
    fn memory_is_clean(&self) -> bool {
        let live = &self.looks[..3];
        let page = Frame {
            panel: E1003,
            levels: self.page.clone(),
        };
        let screen = E1003.screen();
        let outside = (0..screen.h).all(|y| {
            let rows = live
                .iter()
                .filter(|l| (l.area.y..l.area.bottom()).contains(&y));
            match rows.map(|l| l.area).reduce(|a, b| a.union(&b)) {
                None => self.m.memory.row(y) == page.row(y),
                Some(span) => (0..screen.w)
                    .filter(|&x| x < span.x || x >= span.right())
                    .all(|x| self.m.memory.level(x, y) == page.level(x, y)),
            }
        });
        let inside = (0..3).all(|i| {
            let area = self.looks[i].area;
            let memory = at(&self.m.memory, area);
            memory == self.pressed_at(i) || memory == self.page_at(i)
        });
        outside && inside
    }
}

/// A press and its release: the release is made ready while the control is held.
const TAP: &str = "A:Du real A:load A:Du A:load fast";

#[test]
fn a_prepared_press_is_one_command_13_ms_after_the_touch() {
    let mut r = Rig::new();
    r.play(&[(100, ON_A)]);
    assert_eq!(r.s.step(&mut r.m, &r.page, &r.pressed.levels), Ok(true));
    assert_eq!(
        (r.said().as_str(), r.m.log[0].0),
        ("A:Du", r.start + ms(100))
    );
    assert_eq!(r.m.now(), r.start + ms(113));
}

#[test]
fn the_fast_table_waits_between_presses() {
    let mut r = Rig::new();
    r.run(&[(0, ON_A), (300, Lift)]);
    assert_eq!(r.said(), TAP);
    r.m.log.clear();
    r.run(&[(2000, ON_A), (2300, Lift)]);
    assert_eq!((r.said().as_str(), r.m.log[0].0), (TAP, r.start + ms(2000)));
}

#[test]
fn the_release_is_on_the_real_table_and_nothing_stays_under_driven() {
    let mut r = Rig::new();
    r.play(&[(0, ON_A), (400, Lift)]);
    assert!(r.m.under_driven() > 0);
    r.steps(None);
    assert_eq!((r.said().as_str(), r.m.under_driven()), (TAP, 0));
    // Another control tapped after that one settled: the same sequence, and the panel as it began.
    r.run(&[(1500, BY_B), (1800, Lift)]);
    assert_eq!(r.said(), format!("{TAP} B:Du real B:load B:Du B:load fast"));
    assert_eq!((r.m.under_driven(), r.m.panel.hash()), (0, r.began));
}

#[test]
fn a_quick_tap_still_shows_its_press_in_full() {
    let mut r = Rig::new();
    r.run(&[(0, ON_A), (30, Lift)]);
    // Nothing follows the press until its waveform has run: 13 ms to send, 175 ms of ink.
    assert_eq!((r.said().as_str(), r.m.log[1].0), (TAP, r.start + ms(188)));
    // A cancel during the waveform is no different.
    r.m.log.clear();
    r.run(&[(2000, ON_A), (2030, Cancel)]);
    assert_eq!((r.said().as_str(), r.m.log[1].0), (TAP, r.start + ms(2188)));
    let t = r.s.timings();
    assert!(t[0].tapped && !t[1].tapped && t[1].lift < t[1].shown);
}

#[test]
fn a_press_comes_before_a_waiting_release() {
    let mut r = Rig::new();
    // Both lift while B's press runs. A's press goes first, then B's release, the older.
    r.run(&[(0, BY_B), (20, Lift), (50, ON_A), (60, Lift)]);
    let all = "B:Du A:Du real B:load B:Du A:load A:Du A:load B:load fast";
    assert_eq!((r.said().as_str(), r.m.panel.hash()), (all, r.began));
}

#[test]
fn a_touch_in_the_reach_presses_and_one_outside_every_tap_box_does_nothing() {
    let mut r = Rig::new();
    assert_eq!(r.s.touch((5, 5), r.start), None);
    r.s.lift(r.start);
    r.steps(Some(50));
    assert!(r.s.settled() && r.m.log.is_empty());
    assert_eq!(r.s.touch((390, 190), r.start + ms(50)), Some(1));
    r.steps(Some(300));
    let (drawn, look) = (BOXES[1].0, &r.looks[1]);
    assert!(!drawn.contains(390, 190) && drawn.aligned(&E1003) == look.area);
    assert_eq!(at(&r.m.panel, look.area), r.pressed_at(1));
    assert!(r.said().starts_with("B:Du") && !r.s.settled());
}

#[test]
fn a_held_control_has_its_release_ready() {
    let mut r = Rig::new();
    r.play(&[(0, ON_A), (600, Lift)]);
    assert_eq!(r.said(), "A:Du real A:load");
    assert_eq!(at(&r.m.memory, r.looks[0].area), r.page_at(0));
    // So the lift, too, is one command.
    assert_eq!(r.s.step(&mut r.m, &r.page, &r.pressed.levels), Ok(true));
    assert!(r.said().ends_with("A:load A:Du"));
    assert_eq!(
        (r.m.log[3].0, r.m.now()),
        (r.start + ms(600), r.start + ms(613))
    );
}

#[test]
fn a_control_overlapping_one_placed_gets_no_look_and_no_press() {
    let mut r = Rig::new();
    // C's area takes in a column of D's, and C was placed first: D has no look, nothing of it
    // waits in memory, and a touch on it presses nothing.
    assert!(r.looks[2].area.intersects(&r.looks[3].area) && r.waits(2));
    assert_eq!(r.s.touch((250, 340), r.start), None);
    r.s.lift(r.start);
    r.steps(Some(400));
    assert!(r.m.log.is_empty() && r.s.settled());
    // C is still pressed as before, and the panel is as it began.
    r.run(&[(1000, Touch(150, 340)), (1400, Lift)]);
    assert_eq!(r.said(), "C:Du real C:load C:Du C:load fast");
    assert_eq!((r.m.panel.hash(), r.s.bare()), (r.began, (1, 0)));
}

#[test]
fn a_kept_control_takes_its_place_before_a_new_one_that_overlaps_it() {
    let mut r = Rig::new();
    // D first, then C: C is kept, so D is the one with no look, whatever the order.
    let controls = controls();
    let (c, d) = (controls[2].boxes, controls[3].boxes);
    let mut asked = Vec::new();
    r.s.set_controls(&[d, c], |b| {
        asked.push(*b);
        None
    });
    assert!(asked.is_empty() && r.s.bare() == (1, 0));
    assert!(r.s.touch((150, 340), r.start).is_some() && r.s.touch((250, 340), r.start).is_none());
    // A control that gets a look at all has to be asked for one: none is none.
    r.s.set_controls(&[d], |_| None);
    assert_eq!(r.s.bare(), (0, 1));
}

/// C is held across a page change that leaves it stale until its release, and D, which overlaps
/// it, is placed then. D's pressed look is laid down; the count is the looks asked for.
fn place_d_over_a_held_c(r: &mut Rig) -> usize {
    r.play(&[(0, Touch(150, 340))]);
    r.steps(Some(300));
    let controls = controls();
    let d = &controls[3];
    let mut asked = 0;
    r.s.set_controls(&[d.boxes], |_| {
        asked += 1;
        let area = d.look.area;
        for y in area.y..area.bottom() {
            let row = Rect::new(area.x, y, area.w, 1);
            let words = levels(row, 3, 0);
            r.pressed.span_mut(row.x, y, row.w).copy_from_slice(&words);
        }
        Some(d.look)
    });
    asked
}

#[test]
fn a_new_control_waits_for_an_overlapping_stale_one_still_on_the_panel() {
    // D's look is not loaded until C is released, so C's release shows no pressed pixels.
    let mut r = Rig::new();
    let asked = place_d_over_a_held_c(&mut r);
    assert_eq!((asked, r.s.bare()), (1, (0, 0)));
    r.steps(Some(500));
    r.run(&[(600, Lift)]);
    assert!(r.is_as_expected() && r.s.settled());
    // Then D is prepared: its pressed look waits in memory.
    assert!(r.waits(3));

    // D touched while C is still pressed on the panel: its press is not shown or loaded until
    // C's release has run, and then it shows in full.
    let mut r = Rig::new();
    place_d_over_a_held_c(&mut r);
    r.m.log.clear();
    r.run(&[(400, Touch(250, 340)), (900, Lift)]);
    let said = r.said();
    let (c_release, d_press) = (said.find("C:Du"), said.find("D:Du"));
    assert!(
        matches!((c_release, d_press), (Some(c), Some(d)) if c < d),
        "{said}"
    );
    assert!(r.is_as_expected() && r.s.settled());
}

#[test]
fn cancel_releases_without_a_tap() {
    let mut r = Rig::new();
    r.run(&[(0, ON_A), (300, Cancel)]);
    assert_eq!(r.said(), TAP);
    // A touch while another control is held cancels that one too. The newly held control's
    // release is made ready before the other's next press.
    r.m.log.clear();
    r.run(&[(1500, ON_A), (1800, BY_B), (3000, Lift)]);
    let all = "A:Du real A:load fast B:Du real A:Du B:load A:load B:Du B:load fast";
    assert_eq!((r.said().as_str(), r.m.panel.hash()), (all, r.began));
    let t = r.s.timings();
    let lifts: Vec<_> = t.iter().map(|t| (t.control, t.lift, t.tapped)).collect();
    let at = |n| r.start + ms(n);
    assert_eq!(
        lifts,
        [
            (0, at(300), false),
            (0, at(1800), false),
            (1, at(3000), true)
        ]
    );
    assert!(r.s.timings().is_empty());
}

#[test]
fn timings_run_from_the_touch_report() {
    let mut r = Rig::new();
    // B is touched while A's release runs, with the real table on.
    r.run(&[(0, ON_A), (400, Lift), (500, BY_B), (1600, Lift)]);
    let (t, at) = (r.s.timings(), |n| r.start + ms(n));
    let (a, b) = (t[0], t[1]);
    assert_eq!(
        (a.touch, a.ink, a.shown, a.switching),
        (at(0), at(13), at(188), ms(0))
    );
    assert_eq!(
        (a.lift, a.release_ink, a.released),
        (at(400), at(413), at(743))
    );
    // B's ink waits for that waveform, then for the fast table.
    assert_eq!((b.touch, b.switching, b.ink), (at(500), ms(20), at(776)));
    assert_eq!(
        (b.shown, b.lift, b.release_ink),
        (at(951), at(1600), at(1613))
    );
    assert_eq!((b.released, b.tapped, t.len()), (at(1943), true, 2));
}

#[test]
fn after_200_random_touches_the_panel_is_as_it_began() {
    let mut r = Rig::new();
    let mut seed = 0x2545_f491_u32;
    let mut rand = |n: u16| rand(&mut seed, n);
    let (mut time, mut script) = (0, Vec::new());
    for _ in 0..200 {
        // On a control, in its reach, or just past it.
        let (on, _) = BOXES[usize::from(rand(BOXES.len() as u16))];
        let (x, y) = (on.x - 30 + rand(on.w + 60), on.y - 30 + rand(on.h + 60));
        script.push((time, Touch(x, y)));
        time += u64::from(rand(400));
        // Now and then the next touch comes with no lift.
        match rand(8) {
            0 => {}
            1 => script.push((time, Cancel)),
            _ => script.push((time, Lift)),
        }
        time += u64::from(rand(700));
    }
    script.push((time, Lift));
    r.run(&script);
    assert_eq!((r.m.panel.hash(), r.m.under_driven()), (r.began, 0));
    assert!(r.said().ends_with("fast") && r.waits(0) && r.waits(1));
    assert!(r.waits(2) && r.s.settled() && r.memory_is_clean());
    // Only the newest timings are kept.
    assert_eq!(r.s.timings().len(), 32);
}

#[test]
fn an_update_waits_for_presses() {
    let mut r = Rig::new();
    // Given over A while B's press runs. B's release goes first and leaves the real table on.
    // A's press is forgotten: its ink has not started, and its look is out of date.
    r.run(&[(0, BY_B), (30, Lift), (50, ON_A), (60, Flip(OVER_A))]);
    let all = "B:Du real B:load B:Du U:load U:Gc16 A:load B:load fast";
    assert_eq!((r.said().as_str(), r.s.timings().len()), (all, 1));
    assert!(r.m.log[4].0 >= r.m.log[3].0 + ms(13 + 330) && r.is_as_expected());
}

#[test]
fn an_update_over_a_prepared_control_reloads_it() {
    let mut r = Rig::new();
    let update = r.flip(OVER_A);
    // A touch whose ink has not started is forgotten.
    r.s.touch((200, 140), r.start);
    r.s.update(update);
    r.steps(None);
    // A's looks are out of date: it is not loaded, and takes no touch.
    assert_eq!(r.said(), "real U:load U:Gc16 fast");
    assert_eq!(r.s.touch((200, 140), r.m.now()), None);
    set_controls(&mut r.s, &mut r.pressed, r.flips);
    r.steps(None);
    assert!(r.said().ends_with("fast A:load") && r.waits(0));
    r.m.log.clear();
    r.play(&[(2000, ON_A)]);
    assert_eq!(r.s.step(&mut r.m, &r.page, &r.pressed.levels), Ok(true));
    let area = r.looks[0].area;
    let press = (r.start + ms(2000), Command::Show(area, Waveform::Du));
    assert_eq!(
        (r.m.log.as_slice(), r.m.now()),
        (&[press][..], r.start + ms(2013))
    );
    assert_eq!(at(&r.m.panel, area), r.pressed_at(0));
    r.run(&[(2300, Lift)]);
    assert!(r.said() == TAP && r.is_as_expected());
}

#[test]
fn an_update_beside_a_control_leaves_it_prepared() {
    let mut r = Rig::new();
    r.run(&[(0, Flip(BESIDE))]);
    // No load but the update's, and the fast table comes back.
    assert_eq!(r.said(), "real U:load U:Du fast");
    assert!(r.waits(0) && r.waits(1) && r.waits(2) && r.is_as_expected());
    r.m.log.clear();
    r.play(&[(1000, ON_A)]);
    assert_eq!(r.s.step(&mut r.m, &r.page, &r.pressed.levels), Ok(true));
    assert_eq!(
        (r.said().as_str(), r.m.log[0].0),
        ("A:Du", r.start + ms(1000))
    );
}

#[test]
fn an_update_over_a_held_control_waits_for_the_lift_and_is_its_release() {
    let mut r = Rig::new();
    // The update is over A and half of B. Until it is shown, B's new look is not loaded.
    r.play(&[(0, ON_A), (300, Flip(OVER_A | 1 << 5)), (1500, Lift)]);
    // The update has changed the frame, so A's release is loaded again from it.
    assert_eq!(r.said(), "A:Du real A:load A:load");
    r.steps(None);
    // The update is GC16 over the whole of A, so it goes at the lift and A has no release of
    // its own. After it, both are prepared as they now look.
    let all = "A:Du real A:load A:load U:load U:Gc16 A:load B:load fast";
    assert_eq!((r.said().as_str(), r.m.log[4].0), (all, r.start + ms(1500)));
    assert!(r.waits(0) && r.waits(1) && r.is_as_expected());
    let t = r.s.timings();
    assert!(t.len() == 1 && t[0].tapped && t[0].lift == r.start + ms(1500));
}

#[test]
fn clear_ghost_runs_gc16_twice() {
    let mut r = Rig::new();
    let update = Update {
        waveform: Waveform::Gc16,
        clear_ghost: true,
        ..r.flip(BESIDE)
    };
    r.s.update(update);
    // A touch during the first does not come between them.
    r.run(&[(200, ON_A), (250, Lift)]);
    assert_eq!(r.said(), format!("real U:load U:Gc16 U:Gc16 fast {TAP}"));
    // The second starts when the first ends, at the next step.
    let between = r.m.log[3].0 - r.m.log[2].0;
    assert!(between < ms(13 + 590 + 1) && r.is_as_expected());
}

#[test]
fn a_press_during_an_update_waits_and_says_so() {
    let mut r = Rig::new();
    r.run(&[(0, Flip(BESIDE)), (100, ON_A), (1000, Lift)]);
    assert_eq!(r.said(), format!("real U:load U:Du fast {TAP}"));
    // The ink waits for the update's waveform, then for the fast table.
    let (t, sent) = (r.s.timings()[0], |i: usize| r.m.log[i].0);
    assert!(sent(3) >= sent(2) + ms(13 + 330) && t.ink - t.touch > ms(300));
    assert_eq!(
        (t.touch, t.switching, t.ink),
        (r.start + ms(100), ms(20), sent(4) + ms(13))
    );
}

#[test]
fn after_random_presses_and_updates_the_panel_is_the_expected_frame() {
    let mut r = Rig::new();
    let mut seed = 0x9e37_79b9_u32;
    let mut rand = |n: u16| rand(&mut seed, n);
    let (mut time, mut script) = (0, Vec::new());
    for _ in 0..400 {
        script.push((
            time,
            match rand(6) {
                0 | 1 => {
                    let (on, _) = BOXES[usize::from(rand(BOXES.len() as u16))];
                    Touch(on.x - 30 + rand(on.w + 60), on.y - 30 + rand(on.h + 60))
                }
                2 | 3 => Lift,
                4 => Cancel,
                _ => Flip(1 << rand(16) | 1 << rand(16)),
            },
        ));
        time += u64::from(rand(500));
    }
    script.push((time, Lift));
    r.run(&script);
    assert!(r.is_as_expected() && r.s.settled() && r.said().ends_with("fast"));
    // Every pressed look that can wait does, as it now is.
    assert!(r.waits(0) && r.waits(1) && r.waits(2) && r.memory_is_clean());
}

/// The pixels of control `i`'s area that its press drove (`pressed`, against `was`, the page
/// before it) and that a release to `page` keeps at that level: a DU release skips them, so
/// they stay under-driven until a GC16.
fn kept_under_driven(
    r: &Rig,
    i: usize,
    (was, pressed): (&[u16], &[u16]),
    page: &[u16],
) -> Vec<(u16, u16)> {
    let area = r.looks[i].area;
    let grid = |words: &[u16]| E1003.unpack(area.w, words);
    let (was, pressed, page) = (grid(was), grid(pressed), grid(page));
    let points = (area.y..area.bottom()).flat_map(|y| (area.x..area.right()).map(move |x| (x, y)));
    let kept = |(n, _): &(usize, (u16, u16))| was[*n] != pressed[*n] && pressed[*n] == page[*n];
    points.enumerate().filter(kept).map(|(_, p)| p).collect()
}

#[test]
fn a_release_shows_the_kept_frame_even_after_a_change_under_the_held_control() {
    let mut r = Rig::new();
    let (area, was) = (r.looks[1].area, r.page_at(1));
    r.play(&[(0, BY_B)]);
    r.steps(Some(250));
    let drove = r.pressed_at(1);
    r.play(&[(300, Flip(OVER_B))]);
    r.steps(Some(600));
    // The release that waits in memory is the changed page, not the look B had.
    assert!(r.page_at(1) != was);
    assert_eq!(at(&r.m.memory, area), r.page_at(1));
    r.run(&[(900, Lift)]);
    // The update was DU, so the release is DU too, over the changed page.
    let said = r.said();
    assert_eq!(said, "B:Du real B:load B:load B:Du U:load U:Du B:load fast");
    // The panel shows the page, with the pixels the press drove and that keep their level still
    // under-driven (slightly light on the real panel): the press's table under-drives them and
    // a DU release skips them.
    let kept = kept_under_driven(&r, 1, (&was, &drove), &r.page_at(1));
    assert!(!kept.is_empty());
    assert_eq!(r.m.under_driven(), kept.len());
    assert!(r.m.panel.levels == r.page);
    assert!(r.s.settled());
}

#[test]
fn a_release_is_gc16_only_when_a_gc16_update_touched_the_held_control() {
    // B's release, and the pixels left under-driven, in a tap with `update` given while B is held.
    let tap = |update: Option<(u16, Waveform)>| {
        let mut r = Rig::new();
        let was = r.page_at(1);
        r.play(&[(0, BY_B)]);
        r.steps(Some(300));
        let drove = r.pressed_at(1);
        if let Some((cells, waveform)) = update {
            let update = Update {
                waveform,
                ..r.flip(cells)
            };
            r.s.update(update);
            set_controls(&mut r.s, &mut r.pressed, r.flips);
        }
        r.run(&[(600, Lift)]);
        assert!(r.s.settled());
        let said = r.said();
        let mut shows = said
            .split(' ')
            .filter(|w| w.starts_with("B:") && !w.ends_with("load"));
        let release = shows.nth(1).map(str::to_string);
        let kept = kept_under_driven(&r, 1, (&was, &drove), &r.page_at(1)).len();
        (release, r.m.under_driven(), kept)
    };
    // A press that changes only what its release redrives leaves nothing.
    let clean = (Some("B:Du".to_string()), 0, 0);
    assert_eq!(tap(None), clean);
    assert_eq!(tap(Some((BESIDE, Waveform::Gc16))), clean);
    assert_eq!(tap(Some((BESIDE, Waveform::Du))), clean);
    // A DU update over it is black and white, so the release stays DU; the pixels the press drove
    // and the update left at that level stay under-driven.
    let (release, under, kept) = tap(Some((OVER_B, Waveform::Du)));
    assert_eq!(release.as_deref(), Some("B:Du"));
    assert_eq!((kept > 0, under), (true, kept), "{kept} {under}");
    // Only a GC16 update makes the release GC16, and it settles everything. One over half of B
    // leaves B its release; one over the whole of B is the release.
    let half = tap(Some((1 << 5, Waveform::Gc16)));
    assert_eq!((half.0.as_deref(), half.1), (Some("B:Gc16"), 0));
    let whole = tap(Some((OVER_B, Waveform::Gc16)));
    assert_eq!((whole.0, whole.1), (None, 0));
}

#[test]
fn an_update_queued_before_a_later_one_over_the_held_control_is_gc16() {
    let mut r = Rig::new();
    r.play(&[(0, ON_A)]);
    r.steps(Some(300));
    // The first update, DU, redraws A's area as it is, grey top row and all. The second
    // changes the grey, and the release already shows it. The second going over the held
    // control makes the first GC16.
    let area = r.looks[0].area;
    let first = Update {
        area,
        waveform: Waveform::Du,
        clear_ghost: false,
    };
    r.s.update(first);
    let second = r.flip(OVER_A);
    r.s.update(second);
    set_controls(&mut r.s, &mut r.pressed, r.flips);
    r.run(&[(600, Lift)]);
    assert!(r.m.panel.levels == r.page && r.m.under_driven() == 0 && r.s.settled());
    assert!(!r.said().contains("U:Du"), "{}", r.said());
}

/// Settles, then counts the loads and lists the shows of every area that is not a control's.
fn done(r: &mut Rig) -> (usize, Vec<Waveform>) {
    set_controls(&mut r.s, &mut r.pressed, r.flips);
    r.steps(None);
    assert!(r.is_as_expected());
    let ours = |a: &Rect| r.looks.iter().all(|l| l.area != *a);
    let loads = (r.m.log.iter())
        .filter(|(_, c)| matches!(c, Command::Load(a) if ours(a)))
        .count();
    let shows = r.m.log.iter().filter_map(|(_, c)| match c {
        Command::Show(a, w) if ours(a) => Some(*w),
        _ => None,
    });
    (loads, shows.collect())
}

/// Cells 0 and 8 turn black and white: DU, over an area that spans cell 4.
const SPANNING: u16 = BESIDE | 1 << 8;
/// A grey turns in cell 4, in an update that sticks out of the one above.
const GREY_OUT: u16 = OVER_A | 1 << 5;
/// A grey turns in cell 12, which `SPANNING` does not meet.
const GREY_APART: u16 = 1 << 12;

const DU: Waveform = Waveform::Du;
const GC16: Waveform = Waveform::Gc16;

#[test]
fn a_whole_screen_update_drops_every_queued_one() {
    let mut r = Rig::new();
    for cells in [SPANNING, GREY_APART] {
        let update = r.flip(cells);
        r.s.update(update);
    }
    r.s.update(Update {
        area: E1003.screen(),
        waveform: GC16,
        clear_ghost: false,
    });
    assert_eq!(done(&mut r), (1, vec![GC16]));
}

/// One queued update: the cells it flips, whether it asks to clear the ghost, and the waveform it
/// has on its own, if the case names it.
type Queued = (u16, bool, Option<Waveform>);
/// A case's loads, and the waveforms of its shows.
type Settled = (usize, &'static [Waveform]);

#[test]
fn queued_updates_merge_by_what_they_meet_and_how_they_end() {
    // Each case queues its updates in order, settles, and counts the loads and lists the shows
    // of the areas that are not a control's.
    let cases: [(&str, &[Queued], Settled); 10] = [
        (
            "a grey change that spans an earlier DU one",
            &[(SPANNING, false, Some(DU)), (GREY_OUT, false, Some(GC16))],
            (2, &[GC16, GC16]),
        ),
        (
            "a GC16 one apart from a DU one",
            &[(SPANNING, false, None), (GREY_APART, false, Some(GC16))],
            (2, &[DU, GC16]),
        ),
        (
            "a DU one after a GC16 one it meets",
            &[(GREY_OUT, false, None), (SPANNING, false, Some(DU))],
            (2, &[GC16, DU]),
        ),
        (
            "a grey change inside a queued DU one",
            &[(SPANNING, false, None), (OVER_A, false, Some(GC16))],
            (1, &[GC16]),
        ),
        (
            "a DU change inside a queued GC16 one",
            &[(GREY_OUT, false, None), (1 << 5, false, Some(DU))],
            (1, &[GC16]),
        ),
        (
            "a DU change inside a queued DU one",
            &[(SPANNING, false, None), (1 << 8, false, None)],
            (1, &[DU]),
        ),
        (
            "one over two queued ones, DU on its own",
            &[
                (OVER_A, false, None),
                (1 << 6, false, None),
                (SPANNING | 1 << 7, false, Some(DU)),
            ],
            (1, &[GC16]),
        ),
        (
            "a clear-ghost one dropped into a queued one",
            &[(SPANNING, false, None), (BESIDE, true, None)],
            (1, &[DU, GC16]),
        ),
        (
            "a clear-ghost one that holds a later one keeps it",
            &[(SPANNING, true, None), (BESIDE, false, None)],
            (1, &[DU, GC16]),
        ),
        (
            "a clear-ghost one replaced by a later one that holds it",
            &[(BESIDE, true, None), (SPANNING, false, None)],
            (1, &[DU, GC16]),
        ),
    ];
    for (name, updates, (loads, shows)) in cases {
        run_queued(name, updates, (loads, shows));
    }
}

fn run_queued(name: &str, updates: &[Queued], (loads, shows): (usize, &[Waveform])) {
    let mut r = Rig::new();
    for &(cells, ghost, alone) in updates {
        let mut update = r.flip(cells);
        let waveform = update.waveform;
        update.clear_ghost = ghost;
        r.s.update(update);
        if let Some(want) = alone {
            assert_eq!(waveform, want, "{name}: the waveform on its own");
        }
    }
    assert_eq!(done(&mut r), (loads, shows.to_vec()), "{name}");
}

#[test]
fn queued_overlapping_updates_never_put_a_grey_under_du() {
    let (mut seed, mut fingers) = (0x1234_5678_u32, 0x2468_ace1_u32);
    for round in 0..30 {
        let mut r = Rig::new();
        for _ in 0..2 + rand(&mut seed, 5) {
            let cells = (0..1 + rand(&mut seed, 3)).fold(0u16, |m, _| m | 1 << rand(&mut seed, 16));
            let mut u = r.flip(cells);
            u.clear_ghost = rand(&mut seed, 4) == 0;
            r.s.update(u);
            // A touch or a lift now and then, so held controls take part. They draw from a second
            // seed, so the update sequence stays the one that catches the hazard.
            let now = r.m.now();
            match rand(&mut fingers, 6) {
                0 => drop(r.s.touch((200, 140), now)),
                1 => r.s.lift(now),
                _ => {}
            }
            for _ in 0..rand(&mut seed, 4) {
                r.s.step(&mut r.m, &r.page, &r.pressed.levels)
                    .unwrap_or_else(|e| panic!("round {round}: {e:?}"));
            }
        }
        r.s.lift(r.m.now());
        set_controls(&mut r.s, &mut r.pressed, r.flips);
        r.steps(None);
        assert!(r.is_as_expected(), "round {round}");
    }
}

fn whole() -> Update {
    Update {
        area: E1003.screen(),
        waveform: Waveform::Gc16,
        clear_ghost: false,
    }
}

#[test]
fn an_update_whose_levels_a_stream_loaded_is_only_shown() {
    let mut r = Rig::new();
    assert!(r.s.open());
    r.s.update(whole());
    r.steps(None);
    let plain = r.said();
    assert!(plain.contains("real U:load U:Gc16"), "{plain}");
    let mut r = Rig::new();
    r.s.update_loaded(whole());
    r.steps(None);
    let said = r.said();
    assert!(said.contains("real U:Gc16"), "{said}");
    assert!(!said.contains("U:load"), "{said}");
}

#[test]
fn an_update_after_a_loaded_one_makes_it_load_from_the_kept_frame() {
    let mut r = Rig::new();
    r.s.update_loaded(whole());
    let u = r.flip(BESIDE);
    r.s.update(u);
    r.steps(None);
    // The kept frame has the later change by now: the whole screen is loaded again, and the
    // small update it holds is dropped into it.
    let said = r.said();
    assert!(said.contains("U:load U:Gc16"), "{said}");
}

#[test]
fn nothing_is_streamed_between_a_load_and_its_shows() {
    let mut r = Rig::new();
    let u = r.flip(BESIDE);
    r.s.update(u);
    assert!(r.s.open());
    // Steps until the update is loaded and its show is still to come.
    while r.s.open() {
        assert!(r.s.step(&mut r.m, &r.page, &r.pressed.levels).unwrap());
    }
    assert_eq!(r.said().matches(":load").count(), 1);
    r.steps(None);
    assert!(r.s.open());
}

#[test]
fn a_press_gives_its_box_once_its_ink_starts_and_the_areas_it_drove_are_du() {
    let mut r = Rig::new();
    r.play(&[(100, ON_A)]);
    // The touch alone gives nothing: the ink has not started.
    assert!(r.inked.is_empty() && r.s.du_areas().areas().is_empty());
    r.steps(Some(200));
    assert_eq!(r.inked, [(0, BOXES[0].0)]);
    assert_eq!(r.s.du_areas().areas(), [r.looks[0].area]);
    // A's release is DU: its area stays until a GC16.
    r.run(&[(600, Lift)]);
    assert_eq!(r.inked.len(), 1);
    assert_eq!(r.s.du_areas().areas(), [r.looks[0].area]);
    // B's too: the two areas are apart.
    r.run(&[(2000, BY_B), (2300, Lift)]);
    assert_eq!(r.inked.len(), 2);
    let (a, b) = (r.looks[0].area, r.looks[1].area);
    assert_eq!(r.s.du_areas().areas(), [a, b]);
    // A DU update beside them adds its own area.
    let beside = Update {
        waveform: Waveform::Du,
        ..r.flip(BESIDE)
    };
    let beside_area = beside.area;
    r.s.update(beside);
    r.steps(None);
    // It touches A's area, so the two are one.
    assert_eq!(r.s.du_areas().areas(), [b, a.union(&beside_area)]);
    // A GC16 update over B's settles B's area alone.
    let over = Update {
        waveform: Waveform::Gc16,
        ..r.flip(OVER_B)
    };
    r.s.update(over);
    r.steps(None);
    assert_eq!(r.s.du_areas().areas(), [a.union(&beside_area)]);
    assert!(!r.s.du_areas().whole());
    // The whole screen settles all.
    r.s.update(Update {
        area: E1003.screen(),
        waveform: Waveform::Gc16,
        clear_ghost: false,
    });
    r.steps(None);
    assert_eq!(
        (r.s.du_areas().areas().len(), r.s.du_areas().whole()),
        (0, false)
    );
}

#[test]
fn a_box_that_could_not_be_listed_releases_in_gc16() {
    let mut r = Rig::new();
    r.play(&[(0, ON_A)]);
    r.steps(Some(300));
    assert_eq!(r.inked.len(), 1);
    r.s.release_in_gc16(0);
    r.run(&[(400, Lift)]);
    assert_eq!(r.said(), "A:Du real A:load A:Gc16 A:load fast");
    assert_eq!(r.m.under_driven(), 0);
    assert!(r.s.du_areas().areas().is_empty());
}

#[test]
fn a_press_forgotten_before_its_ink_gives_no_box_in_any_order() {
    // An update over A queued ahead of the touch, a second one after it: the touch is
    // forgotten whether it arrives before the first update's waveform ends or the second comes
    // before the ink starts.
    for (touch, second) in [(100, 150), (100, 400), (50, 60)] {
        let mut r = Rig::new();
        r.play(&[(0, Flip(OVER_A)), (touch, ON_A), (second, Flip(OVER_A))]);
        r.run(&[(1000, Lift)]);
        assert!(
            r.inked.is_empty(),
            "touch {touch}, second {second}: {:?}",
            r.inked
        );
        assert!(r.s.timings().is_empty());
    }
    // With no second update, the same touch inks once the first is shown.
    let mut r = Rig::new();
    r.play(&[(0, Flip(OVER_A)), (100, ON_A)]);
    r.run(&[(1000, Lift)]);
    assert_eq!(r.inked, [(0, BOXES[0].0)]);
    // The same second update after the ink does not forget it: the box stays given.
    let mut r = Rig::new();
    r.play(&[(0, ON_A)]);
    r.steps(Some(300));
    assert_eq!(r.inked.len(), 1);
    r.play(&[(400, Flip(OVER_A))]);
    r.run(&[(800, Lift)]);
    assert_eq!(r.inked.len(), 1);
    assert!(r.s.timings().len() == 1);
}
