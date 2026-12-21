//! Which full-screen page is open over the dashboard, and when it closes.

use std::time::Duration;

/// How long an open page may go untouched before it closes.
pub const IDLE_CLOSE: Duration = Duration::from_secs(60 * 60);

/// The full-screen page open over the dashboard, if any, and when it was last touched.
///
/// One page is open at a time. The state belongs to the device alone and is never sent, so a
/// restart shows the dashboard. Every time is a `Duration` on the monotonic clock (since boot),
/// never a wall-clock time: a step of the wall clock can neither close a page nor keep one open.
/// Nothing here allocates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pages {
    idle: Duration,
    open: Option<(PageKind, Duration)>,
}

impl Pages {
    /// No page open; an open one closes after `idle` without a touch.
    pub const fn new(idle: Duration) -> Self {
        Pages { idle, open: None }
    }

    /// The open page, if any.
    pub const fn page(&self) -> Option<PageKind> {
        match self.open {
            Some((kind, _)) => Some(kind),
            None => None,
        }
    }

    /// Opens `kind` at monotonic time `now`, replacing the open page if there is one.
    pub fn open(&mut self, kind: PageKind, now: Duration) {
        self.open = Some((kind, now));
    }

    /// Closes the open page; nothing happens when none is open.
    pub fn close(&mut self) {
        self.open = None;
    }

    /// Restarts the idle time at `now` if a page is open, whatever was touched. Nothing
    /// happens when none is open, or when `now` is before the last touch.
    pub fn touched(&mut self, now: Duration) {
        if let Some((_, last)) = &mut self.open {
            *last = (*last).max(now);
        }
    }

    /// When the open page closes if it is not touched again, on the monotonic clock; `None`
    /// when none is open.
    pub fn closes_at(&self) -> Option<Duration> {
        self.open.map(|(_, last)| last.saturating_add(self.idle))
    }

    /// Closes the open page once `now` reaches [`closes_at`](Self::closes_at), and says whether
    /// it did.
    pub fn tick(&mut self, now: Duration) -> bool {
        let Some((_, last)) = self.open else {
            return false;
        };
        if now >= last.saturating_add(self.idle) {
            self.open = None;
            true
        } else {
            false
        }
    }
}

/// A kind of full-screen page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageKind {
    /// The four-day calendar of the widget in `slot`.
    Calendar { slot: usize },
}

/// What ends a wait of the open page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wake {
    /// The page looks different because time passed.
    Change,
    /// The page has been idle for as long as it may.
    Close,
}

/// The first of the page's two reasons to wake and how long from now it is, each given as the
/// time left to it (none when it has no time). A change and a close that fall together close:
/// the page that is about to close is not drawn again.
pub fn next_wake(
    change_in: Option<Duration>,
    close_in: Option<Duration>,
) -> Option<(Wake, Duration)> {
    match (change_in, close_in) {
        (Some(change), Some(close)) if change < close => Some((Wake::Change, change)),
        (_, Some(close)) => Some((Wake::Close, close)),
        (Some(change), None) => Some((Wake::Change, change)),
        (None, None) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn s(secs: u64) -> Duration {
        Duration::from_secs(secs)
    }

    const CALENDAR: PageKind = PageKind::Calendar { slot: 2 };

    fn open_at(idle: Duration, at: Duration) -> Pages {
        let mut pages = Pages::new(idle);
        pages.open(CALENDAR, at);
        pages
    }

    #[test]
    fn starts_closed() {
        let mut pages = Pages::new(IDLE_CLOSE);
        assert_eq!(pages.page(), None);
        assert_eq!(pages.closes_at(), None);
        assert!(!pages.tick(s(10_000)));
    }

    #[test]
    fn opening_shows_the_page_and_sets_when_it_closes() {
        let pages = open_at(IDLE_CLOSE, s(100));
        assert_eq!(pages.page(), Some(CALENDAR));
        assert_eq!(pages.closes_at(), Some(s(100) + IDLE_CLOSE));
    }

    #[test]
    fn closes_when_the_idle_time_is_up() {
        let idle = s(900);
        // (now, closed by tick)
        for (now, closed) in [
            (s(100), false),
            (s(100 + 899), false),
            (s(100 + 900), true),
            (s(100 + 901), true),
        ] {
            let mut pages = open_at(idle, s(100));
            assert_eq!(pages.tick(now), closed, "at {now:?}");
            assert_eq!(pages.page().is_none(), closed, "at {now:?}");
        }
    }

    #[test]
    fn a_closed_page_stays_closed_and_ticks_say_so_once() {
        let mut pages = open_at(s(10), s(0));
        assert!(pages.tick(s(10)));
        assert!(!pages.tick(s(20)));
        assert_eq!(pages.closes_at(), None);
    }

    #[test]
    fn a_touch_restarts_the_idle_time() {
        let mut pages = open_at(s(60), s(0));
        pages.touched(s(50));
        assert_eq!(pages.closes_at(), Some(s(110)));
        assert!(!pages.tick(s(109)));
        assert!(pages.tick(s(110)));
    }

    #[test]
    fn a_second_open_replaces_the_first_and_restarts_the_idle_time() {
        let mut pages = open_at(s(60), s(0));
        pages.open(CALENDAR, s(40));
        assert_eq!(pages.closes_at(), Some(s(100)));
        assert!(!pages.tick(s(99)));
    }

    #[test]
    fn close_closes_and_is_harmless_when_none_is_open() {
        let mut pages = open_at(s(60), s(0));
        pages.close();
        assert_eq!(pages.page(), None);
        assert_eq!(pages.closes_at(), None);
        pages.close();
        assert_eq!(pages, Pages::new(s(60)));
    }

    #[test]
    fn a_touch_with_none_open_does_nothing() {
        let mut pages = Pages::new(s(60));
        pages.touched(s(5));
        assert_eq!(pages, Pages::new(s(60)));
        assert_eq!(pages.closes_at(), None);
    }

    #[test]
    fn a_short_idle_time_works() {
        let mut pages = open_at(Duration::from_millis(250), s(1));
        assert!(!pages.tick(s(1) + Duration::from_millis(249)));
        assert!(pages.tick(s(1) + Duration::from_millis(250)));
    }

    #[test]
    fn time_going_backwards_neither_closes_early_nor_panics() {
        let mut pages = open_at(s(60), s(1000));
        assert!(!pages.tick(s(10)));
        assert!(!pages.tick(Duration::ZERO));
        assert_eq!(pages.page(), Some(CALENDAR));
        // A touch reported with a time before the last one leaves the idle time as it was.
        pages.touched(s(500));
        assert_eq!(pages.closes_at(), Some(s(1060)));
        assert!(!pages.tick(s(1059)));
        assert!(pages.tick(s(1060)));
    }

    #[test]
    fn the_largest_times_do_not_overflow() {
        let mut pages = open_at(Duration::MAX, Duration::MAX);
        assert_eq!(pages.closes_at(), Some(Duration::MAX));
        // It closes at the time `closes_at` names, even when that time is the largest there is.
        assert!(pages.tick(Duration::MAX));
    }

    #[test]
    fn the_earlier_wake_wins_and_a_tie_closes() {
        // (change in, close in, the wake)
        for (change, close, wake) in [
            (Some(s(5)), Some(s(9)), Some((Wake::Change, s(5)))),
            (Some(s(9)), Some(s(5)), Some((Wake::Close, s(5)))),
            (Some(s(5)), Some(s(5)), Some((Wake::Close, s(5)))),
            (
                Some(Duration::ZERO),
                Some(s(5)),
                Some((Wake::Change, Duration::ZERO)),
            ),
            (None, Some(s(5)), Some((Wake::Close, s(5)))),
            (Some(s(5)), None, Some((Wake::Change, s(5)))),
            (None, None, None),
        ] {
            assert_eq!(next_wake(change, close), wake, "{change:?} {close:?}");
        }
    }

    // Every time taken is a `Duration`, so a wall-clock time (`SystemTime`) cannot be passed:
    // this fails to compile if that changes.
    #[test]
    fn takes_only_monotonic_durations() {
        let _: fn(&mut Pages, PageKind, Duration) = Pages::open;
        let _: fn(&mut Pages, Duration) = Pages::touched;
        let _: fn(&mut Pages, Duration) -> bool = Pages::tick;
        let _: fn(&Pages) -> Option<Duration> = Pages::closes_at;
    }
}
