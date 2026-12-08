use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Down((u16, u16)),
    Strayed,
    Tap((u16, u16)),
    Swipe(Direction),
    TwoFingers,
    Up,
}

struct Touch {
    start: (u16, u16),
    last: (u16, u16),
    strayed: bool,
    two: bool,
}

/// Turns touch reports into one event per step of a touch.
pub struct Gestures {
    slop: u16,
    swipe: u16,
    touch: Option<Touch>,
}

impl Gestures {
    pub fn new(slop: u16, swipe: u16) -> Self {
        Self {
            slop,
            swipe,
            touch: None,
        }
    }

    /// One report, already in screen px. `fingers == 0` is a lift (repeats
    /// after the first are ignored); `at == None` with fingers down means
    /// nothing new. A lift is only ever seen as a report, never inferred
    /// from silence, so `now` is not used.
    pub fn report(&mut self, fingers: u8, at: Option<(u16, u16)>, _now: Duration) -> Option<Event> {
        if fingers == 0 {
            return self.touch.take().map(|t| self.lift(&t));
        }
        let Some(touch) = &mut self.touch else {
            let at = at?;
            self.touch = Some(Touch {
                start: at,
                last: at,
                strayed: false,
                two: fingers > 1,
            });
            return Some(Event::Down(at));
        };
        touch.two |= fingers > 1;
        let at = at?;
        touch.last = at;
        let (dx, dy) = delta(touch.start, at);
        let slop = i64::from(self.slop);
        if !touch.strayed && dx * dx + dy * dy > slop * slop {
            touch.strayed = true;
            return Some(Event::Strayed);
        }
        None
    }

    fn lift(&self, t: &Touch) -> Event {
        if t.two {
            return Event::TwoFingers;
        }
        if !t.strayed {
            return Event::Tap(t.start);
        }
        let (dx, dy) = delta(t.start, t.last);
        let far = i64::from(self.swipe);
        let (along, across) = if dx.abs() >= dy.abs() {
            (dx, dy)
        } else {
            (dy, dx)
        };
        if along.abs() < far || across.abs() * 2 >= far {
            return Event::Up;
        }
        Event::Swipe(match (dx.abs() >= dy.abs(), along > 0) {
            (true, true) => Direction::Right,
            (true, false) => Direction::Left,
            (false, true) => Direction::Down,
            (false, false) => Direction::Up,
        })
    }
}

fn delta(from: (u16, u16), to: (u16, u16)) -> (i64, i64) {
    (
        i64::from(to.0) - i64::from(from.0),
        i64::from(to.1) - i64::from(from.1),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: Duration = Duration::ZERO;

    fn gestures() -> Gestures {
        Gestures::new(36, 144)
    }

    /// Down at `from`, a move to `to`, then lifts like the GT911's (three).
    fn drag(g: &mut Gestures, from: (u16, u16), to: (u16, u16)) -> Vec<Event> {
        let mut out = vec![];
        out.extend(g.report(1, Some(from), T));
        out.extend(g.report(1, Some(to), T));
        for _ in 0..3 {
            out.extend(g.report(0, None, T));
        }
        out
    }

    #[test]
    fn a_touch_and_lift_in_place_is_a_tap() {
        let mut g = gestures();
        assert_eq!(
            drag(&mut g, (100, 100), (120, 110)),
            [Event::Down((100, 100)), Event::Tap((100, 100))]
        );
    }

    #[test]
    fn a_finger_that_strays_is_not_a_tap() {
        let mut g = gestures();
        assert_eq!(
            g.report(1, Some((100, 100)), T),
            Some(Event::Down((100, 100)))
        );
        assert_eq!(g.report(1, Some((100, 150)), T), Some(Event::Strayed));
        assert_eq!(g.report(1, Some((100, 160)), T), None);
        assert_eq!(g.report(0, None, T), Some(Event::Up));
        assert_eq!(g.report(0, None, T), None);
    }

    #[test]
    fn quiet_reports_do_not_end_a_touch() {
        let mut g = gestures();
        g.report(1, Some((100, 100)), T);
        assert_eq!(g.report(1, None, T), None);
        assert_eq!(g.report(1, Some((105, 100)), T), None);
        assert_eq!(g.report(1, None, T), None);
        assert_eq!(g.report(0, None, T), Some(Event::Tap((100, 100))));
    }

    #[test]
    fn two_fingers_are_never_a_tap() {
        let mut g = gestures();
        g.report(1, Some((100, 100)), T);
        g.report(2, Some((100, 100)), T);
        g.report(1, Some((100, 100)), T);
        assert_eq!(g.report(0, None, T), Some(Event::TwoFingers));
        assert_eq!(g.report(0, None, T), None);
    }

    #[test]
    fn a_swipe_is_named_by_its_longer_axis_on_the_lift() {
        let cases = [
            ((500, 500), (650, 520), Direction::Right),
            ((500, 500), (350, 480), Direction::Left),
            ((500, 500), (520, 650), Direction::Down),
            ((500, 500), (480, 350), Direction::Up),
        ];
        for (from, to, dir) in cases {
            let mut g = gestures();
            assert_eq!(drag(&mut g, from, to).last(), Some(&Event::Swipe(dir)));
        }
    }

    #[test]
    fn a_short_or_diagonal_drag_is_nothing() {
        for to in [(600, 500), (650, 580), (650, 650)] {
            let mut g = gestures();
            assert_eq!(drag(&mut g, (500, 500), to).last(), Some(&Event::Up));
        }
    }

    #[test]
    fn a_swipe_never_taps() {
        let mut g = gestures();
        let events = drag(&mut g, (500, 500), (700, 500));
        assert!(!events.iter().any(|e| matches!(e, Event::Tap(_))));
    }
}
