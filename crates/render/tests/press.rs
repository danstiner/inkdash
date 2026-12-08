//! The press scheduler on the model controller, with hand-made controls.

use std::time::Duration;

use render::model::{Command, Model};
use render::{Control, ControlBox, Controller, E1003, Frame, Look, Rect, Scheduler, Waveform};

use Do::{Cancel, Lift, Touch};

/// Each control's drawn box and the level of its top row. A's is a grey, as antialiased ink
/// is; B is black and white. C and D are 4 px apart: on the grid, each one's area takes in a
/// column of the other.
const BOXES: [(Rect, u8); 4] = [
    (Rect::new(100, 100, 200, 80), 7),
    (Rect::new(400, 100, 200, 80), 0),
    (Rect::new(100, 300, 100, 80), 7),
    (Rect::new(204, 300, 100, 80), 0),
];
/// On A, and in B's reach: outside its drawn box, inside its tap box.
const ON_A: Do = Touch(200, 140);
const BY_B: Do = Touch(390, 190);

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// The screen's levels over `area` while control `pressed` is pressed: a box is white under
/// its top row, and black while pressed.
fn levels(area: Rect, pressed: usize) -> Vec<u8> {
    let points = (area.y..area.bottom()).flat_map(|y| (area.x..area.right()).map(move |x| (x, y)));
    let level = |(x, y)| match BOXES.iter().position(|(r, _)| r.contains(x, y)) {
        Some(i) if i == pressed => 0,
        Some(i) if y == BOXES[i].0.y => BOXES[i].1,
        _ => 15,
    };
    points.map(level).collect()
}

/// Each look is its area of that screen, and each tap box is 16 px wider all round.
fn controls() -> Vec<Control> {
    let control = |(i, &(drawn, _)): (usize, &(Rect, u8))| {
        let area = drawn.aligned(&E1003);
        let (normal, pressed) = (levels(area, usize::MAX), levels(area, i));
        let look = Look {
            area,
            normal,
            pressed,
        };
        let tap = Rect::new(drawn.x - 16, drawn.y - 16, drawn.w + 32, drawn.h + 32);
        let boxes = ControlBox { drawn, tap };
        Control { boxes, look }
    };
    BOXES.iter().enumerate().map(control).collect()
}

fn at(frame: &Frame, r: Rect) -> Vec<u8> {
    let w = usize::from(frame.panel.width);
    let rows = (r.y..r.bottom()).map(|y| usize::from(y) * w + usize::from(r.x));
    let levels = rows.flat_map(|s| &frame.levels[s..s + usize::from(r.w)]);
    levels.copied().collect()
}

#[derive(Clone, Copy)]
enum Do {
    Touch(u16, u16),
    Lift,
    Cancel,
}

/// A model showing every control, and a scheduler that has settled on it.
struct Rig {
    m: Model,
    s: Scheduler,
    looks: Vec<Look>,
    /// When the scheduler first settled, and the panel's hash then.
    start: Duration,
    began: u32,
}

impl Rig {
    fn new() -> Self {
        let (mut m, mut s, mut looks) = (Model::new(E1003), Scheduler::new(E1003), Vec::new());
        for Control { look, .. } in controls() {
            m.load(look.area, &look.normal).unwrap();
            m.show(look.area, Waveform::Gc16).unwrap();
            Controller::wait(&mut m).unwrap();
            looks.push(look);
        }
        m.log.clear();
        s.set_controls(controls());
        let (start, began) = (Duration::ZERO, m.panel.hash());
        let mut rig = Self {
            m,
            s,
            looks,
            start,
            began,
        };
        // Idle: every pressed look into memory, then the fast table. D's can't wait with C's.
        rig.steps(None);
        assert_eq!(rig.said(), "A:load B:load C:load fast");
        rig.m.log.clear();
        rig.start = rig.m.now();
        rig
    }

    /// Steps until `to` ms after the start, or until settled. Time passes only when there is
    /// nothing to do. A step is one command, and the model faults on none.
    fn steps(&mut self, to: Option<u64>) {
        loop {
            let left = to.map(|t| (self.start + ms(t)).saturating_sub(self.m.now()));
            if left.is_some_and(|l| l.is_zero()) {
                return;
            }
            let sent = self.m.log.len();
            let did = self.s.step(&mut self.m).expect("the model faulted");
            assert_eq!(self.m.log.len(), sent + usize::from(did));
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
            }
        }
    }

    /// The script, then on until settled.
    fn run(&mut self, script: &[(u64, Do)]) {
        self.play(script);
        self.steps(None);
    }

    /// The commands in the log: a table as `fast` or `real`, a load or a show as its
    /// control and `load` or the waveform.
    fn said(&self) -> String {
        let name = |area| {
            let control = self.looks.iter().position(|l| l.area == area);
            ["A", "B", "C", "D"][control.unwrap()]
        };
        let word = |&(_, command): &(Duration, Command)| match command {
            Command::Table(fast) => if fast { "fast" } else { "real" }.to_string(),
            Command::Load(area) => format!("{}:load", name(area)),
            Command::Show(area, waveform) => format!("{}:{waveform:?}", name(area)),
        };
        self.m.log.iter().map(word).collect::<Vec<_>>().join(" ")
    }

    fn waits(&self, i: usize) -> bool {
        at(&self.m.memory, self.looks[i].area) == self.looks[i].pressed
    }
}

/// A press and its release: the release is made ready while the control is held.
const TAP: &str = "A:Du real A:load A:Gc16 A:load fast";

#[test]
fn a_prepared_press_is_one_command_13_ms_after_the_touch() {
    let mut r = Rig::new();
    r.play(&[(100, ON_A)]);
    assert_eq!(r.s.step(&mut r.m), Ok(true));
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
}

#[test]
fn a_release_that_ends_grey_is_gc16_and_a_black_and_white_one_is_du() {
    let mut r = Rig::new();
    r.run(&[(0, ON_A), (300, Lift), (1500, BY_B), (1800, Lift)]);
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
    let all = "B:Du A:Du real B:load B:Du A:load A:Gc16 A:load B:load fast";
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
    assert_eq!(at(&r.m.panel, look.area), look.pressed);
    assert!(r.said().starts_with("B:Du") && !r.s.settled());
}

#[test]
fn a_held_control_has_its_release_ready() {
    let mut r = Rig::new();
    r.play(&[(0, ON_A), (600, Lift)]);
    assert_eq!(r.said(), "A:Du real A:load");
    assert_eq!(at(&r.m.memory, r.looks[0].area), r.looks[0].normal);
    // So the lift, too, is one command.
    assert_eq!(r.s.step(&mut r.m), Ok(true));
    assert!(r.said().ends_with("A:load A:Gc16"));
    assert_eq!(
        (r.m.log[3].0, r.m.now()),
        (r.start + ms(600), r.start + ms(613))
    );
}

#[test]
fn overlapping_areas_are_prepared_again() {
    let mut r = Rig::new();
    // Each one's look holds the other's normal ink, so only one of the two can wait.
    assert!(r.looks[2].area.intersects(&r.looks[3].area) && r.waits(2) && !r.waits(3));
    r.run(&[(0, Touch(250, 340)), (400, Lift)]);
    // D is loaded at the touch. Its loads go over C's area, so C is loaded again.
    assert_eq!(r.said(), "D:load D:Du real D:load D:Du C:load fast");
    assert!(r.waits(2) && !r.waits(3) && r.m.panel.hash() == r.began);
    // C is pressed while D still is: D's release goes first, or C's press would undo part of it.
    r.m.log.clear();
    r.run(&[
        (1000, Touch(250, 340)),
        (1010, Lift),
        (1020, Touch(150, 340)),
        (1400, Lift),
    ]);
    let all = "D:load D:Du real D:load D:Du fast C:load C:Du real C:load C:Gc16 C:load fast";
    assert_eq!((r.said().as_str(), r.m.panel.hash()), (all, r.began));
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
    let all = "A:Du real A:load fast B:Du real A:Gc16 B:load A:load B:Du B:load fast";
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
        (at(400), at(413), at(1003))
    );
    // B's ink waits for that waveform, then for the fast table.
    assert_eq!((b.touch, b.switching, b.ink), (at(500), ms(20), at(1036)));
    assert_eq!(
        (b.shown, b.lift, b.release_ink),
        (at(1211), at(1600), at(1613))
    );
    assert_eq!((b.released, b.tapped, t.len()), (at(1943), true, 2));
}

#[test]
fn after_200_random_touches_the_panel_is_as_it_began() {
    let mut r = Rig::new();
    let mut seed = 0x2545_f491_u32;
    let mut rand = |n: u16| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (seed % u32::from(n)) as u16
    };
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
    // Of C and D, one waits.
    assert!(r.waits(2) != r.waits(3) && r.s.settled());
    // Only the newest timings are kept.
    assert_eq!(r.s.timings().len(), 32);
}
