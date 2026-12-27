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
    /// The way the finger went, and where it first touched.
    Swipe(Direction, (u16, u16)),
    TwoFingers,
    Up,
}

/// Silence after which a touch counts as lifted.
const LIFT_AFTER: Duration = Duration::from_millis(100);

struct Touch {
    seen: Duration,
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

    /// Whether a touch is down, until its lift is reported or 100 ms of silence ends it.
    pub fn touching(&self) -> bool {
        self.touch.is_some()
    }

    /// A report the controller sent, already in screen px. `fingers == 0` is
    /// a lift (repeats after the first are ignored); otherwise `at` is the
    /// position, and without one the call counts as `quiet`. A second finger
    /// makes the touch `Strayed` at once (if it has not already), so a pressed
    /// control is cancelled before `TwoFingers`.
    pub fn report(&mut self, fingers: u8, at: Option<(u16, u16)>, now: Duration) -> Option<Event> {
        if fingers == 0 {
            return self.touch.take().map(|t| self.lift(&t));
        }
        let Some(at) = at else {
            return self.quiet(now);
        };
        let Some(touch) = &mut self.touch else {
            self.touch = Some(Touch {
                start: at,
                last: at,
                seen: now,
                strayed: false,
                two: fingers > 1,
            });
            return Some(Event::Down(at));
        };
        touch.last = at;
        touch.seen = now;
        let (dx, dy) = delta(touch.start, at);
        let slop = i64::from(self.slop);
        let moved = dx * dx + dy * dy > slop * slop;
        touch.two |= fingers > 1;
        if !touch.strayed && (moved || touch.two) {
            touch.strayed = true;
            return Some(Event::Strayed);
        }
        None
    }

    /// Call when the controller sent nothing new. Ends a touch as a lift once
    /// 100 ms pass without a touching report; otherwise `None`.
    pub fn quiet(&mut self, now: Duration) -> Option<Event> {
        let expired = self
            .touch
            .as_ref()
            .is_some_and(|t| now.saturating_sub(t.seen) >= LIFT_AFTER);
        if expired {
            return self.touch.take().map(|t| self.lift(&t));
        }
        None
    }

    /// Forgets the touch that is down, if any: nothing comes of its lift. Says whether one was.
    pub fn forget(&mut self) -> bool {
        self.touch.take().is_some()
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
        // A tie goes horizontal; it fails the across check anyway.
        let (along, across) = if dx.abs() >= dy.abs() {
            (dx, dy)
        } else {
            (dy, dx)
        };
        if along.abs() < far || across.abs() * 2 >= far {
            return Event::Up;
        }
        let direction = match (dx.abs() >= dy.abs(), along > 0) {
            (true, true) => Direction::Right,
            (true, false) => Direction::Left,
            (false, true) => Direction::Down,
            (false, false) => Direction::Up,
        };
        Event::Swipe(direction, t.start)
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

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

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
        // Exactly the slop away is still a tap.
        assert_eq!(
            drag(&mut g, (100, 100), (136, 100)),
            [Event::Down((100, 100)), Event::Tap((100, 100))]
        );
        // A second touch after a lift starts afresh; a lift alone is nothing.
        assert_eq!(g.report(0, None, T), None);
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
        g.report(1, Some((100, 100)), ms(0));
        assert_eq!(g.quiet(ms(50)), None);
        assert_eq!(g.report(1, Some((105, 100)), ms(60)), None);
        assert_eq!(g.quiet(ms(150)), None);
        assert_eq!(g.report(0, None, ms(160)), Some(Event::Tap((100, 100))));
    }

    #[test]
    fn silence_for_100_ms_is_a_lift() {
        let mut g = gestures();
        g.report(1, Some((100, 100)), ms(0));
        assert_eq!(g.quiet(ms(99)), None);
        assert_eq!(g.quiet(ms(100)), Some(Event::Tap((100, 100))));
        assert_eq!(g.quiet(ms(110)), None);
        g.report(1, Some((500, 500)), ms(200));
        g.report(1, Some((700, 500)), ms(210));
        let swipe = Event::Swipe(Direction::Right, (500, 500));
        assert_eq!(g.quiet(ms(310)), Some(swipe));
        assert_eq!(g.quiet(ms(320)), None);
    }

    #[test]
    fn two_fingers_are_never_a_tap() {
        let mut g = gestures();
        g.report(1, Some((100, 100)), T);
        assert_eq!(g.report(2, Some((100, 100)), T), Some(Event::Strayed));
        g.report(1, Some((100, 100)), T);
        assert_eq!(g.report(0, None, T), Some(Event::TwoFingers));
        assert_eq!(g.report(0, None, T), None);

        // Two on the first report, or after a stray.
        assert_eq!(
            g.report(2, Some((100, 100)), T),
            Some(Event::Down((100, 100)))
        );
        assert_eq!(g.report(2, Some((100, 100)), T), Some(Event::Strayed));
        assert_eq!(g.report(0, None, T), Some(Event::TwoFingers));

        g.report(1, Some((100, 100)), T);
        assert_eq!(g.report(1, Some((100, 200)), T), Some(Event::Strayed));
        assert_eq!(g.report(2, Some((100, 210)), T), None);
        assert_eq!(g.report(0, None, T), Some(Event::TwoFingers));
    }

    #[test]
    fn a_drag_is_a_swipe_by_its_longer_axis_or_nothing() {
        // A swipe says where the finger first touched, not where it lifted.
        let swipe = |direction| Event::Swipe(direction, (500, 500));
        let cases = [
            ((500, 500), (650, 520), swipe(Direction::Right)),
            ((500, 500), (350, 480), swipe(Direction::Left)),
            ((500, 500), (520, 650), swipe(Direction::Down)),
            ((500, 500), (480, 350), swipe(Direction::Up)),
            // Exactly 144 along, just under 72 across.
            ((500, 500), (644, 571), swipe(Direction::Right)),
            // 143 along; exactly 72 across; a true diagonal.
            ((500, 500), (643, 500), Event::Up),
            ((500, 500), (650, 572), Event::Up),
            ((500, 500), (650, 650), Event::Up),
        ];
        for (from, to, last) in cases {
            let mut g = gestures();
            let events = drag(&mut g, from, to);
            assert_eq!(events.last(), Some(&last), "{from:?} to {to:?}");
            // A drag past the slop never taps.
            assert!(
                !events.iter().any(|e| matches!(e, Event::Tap(_))),
                "{from:?} to {to:?}"
            );
            if matches!(last, Event::Swipe(..)) {
                assert_eq!(events[1], Event::Strayed, "{from:?} to {to:?}");
            }
        }
    }
}
