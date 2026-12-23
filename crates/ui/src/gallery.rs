use std::cell::RefCell;
use std::rc::Rc;

use protocol::calendar::{Calendar, Event as Planned, Events, When};
use protocol::{Date, Locale, TimeZone, UtcSeconds};
use render::{Direction, Event};
use slint::{ModelRc, VecModel};

use crate::battery_empty;
use crate::calendar_page;
use crate::calendar_screen::{self, Shown};
use crate::dashboard::{SAMPLE_MINUTE, Sample, sample_state};
use crate::{App, View};

/// The gallery's pages by name. `fit` and the `sized-*` views are test fixtures with no golden,
/// and so are `battery-empty` and `calendar-page`.
pub fn views() -> &'static [(&'static str, View)] {
    &[
        ("controls", View::Controls),
        ("type", View::Type),
        ("dashboard", View::Dashboard),
        ("battery-empty", View::BatteryEmpty),
        ("calendar-page", View::CalendarPage),
    ]
}

/// When the battery ran out, as the gallery's empty-battery screen says it.
const SAMPLE_SINCE: &str = "Since 11:15 pm Thu 1 January";

/// Shows `view` on `app`. The dashboard shows the sample home, as its golden does, so the
/// bench and the hashes draw its widgets too. The sample is built for this call, and only for
/// the dashboard. The empty-battery screen shows a sample time, and the calendar page its
/// sample days.
pub fn show(app: &App, view: View) {
    match view {
        View::Dashboard => show_with(app, view, &mut Sample::new(app)),
        View::BatteryEmpty => battery_empty::show(app, None, Some(SAMPLE_SINCE)),
        View::CalendarPage => {
            app.set_view(view);
            show_calendar_page(app);
        }
        _ => app.set_view(view),
    }
}

/// Shows `view` on `app` like `show`, with the dashboard's sample given: one built for `app`
/// by the caller, which measures and allocates nothing more on each turn.
pub fn show_with(app: &App, view: View, sample: &mut Sample) {
    match view {
        View::BatteryEmpty => battery_empty::show(app, None, Some(SAMPLE_SINCE)),
        _ => app.set_view(view),
    }
    if view == View::Dashboard {
        sample.show(app, SAMPLE_MINUTE);
    } else if view == View::CalendarPage {
        show_calendar_page(app);
    }
}

thread_local! {
    /// The calendar page's kept texts and the sample home's locale, made on the first turn to it
    /// and kept for the thread's apps, so no later turn allocates.
    static PAGE: RefCell<Option<(Shown, Option<Locale<'static>>)>> = const { RefCell::new(None) };
}

/// Gives `app` the calendar page's sample: four days from the sample home's first, at its
/// 09:41, with a busy day each.
fn show_calendar_page(app: &App) {
    PAGE.with_borrow_mut(|kept| {
        let (shown, locale) = kept.get_or_insert_with(|| (Shown::new(), sample_state().locale));
        fill_calendar_page(app, locale.as_ref(), shown);
    });
}

fn fill_calendar_page(app: &App, locale: Option<&Locale<'_>>, shown: &mut Shown) {
    let zone = TimeZone {
        offset_s: 0,
        next: None,
    };
    let mut calendar = Calendar {
        date: Date(0),
        days: 4,
        event_counts: [0; protocol::calendar::DAYS_MAX],
        events: Events::from(&PAGE_EVENTS[..]),
    };
    for i in 0..usize::from(calendar.days) {
        calendar.event_counts[i] = calendar.day_events(i, zone).count() as u16;
    }
    let now = UtcSeconds(SAMPLE_MINUTE * 60);
    let (room, line) = calendar_screen::room_and_line(app);
    let page = calendar_page::view(Some(&calendar), locale, None, &zone, now, room, line);
    shown.update(page.as_ref(), locale);
    shown.apply(app);
}

/// The sample page's events, in the order of the wire: all-day ones across the days, three on
/// the first day, three at once on the second morning, and one that runs into the next day.
static PAGE_EVENTS: [Planned<'static>; 24] = {
    const fn all_day(
        date: i32,
        days: u16,
        tentative: bool,
        title: &'static str,
    ) -> Planned<'static> {
        Planned {
            when: When::AllDay {
                date: Date(date),
                days,
            },
            tentative,
            title,
        }
    }
    const fn timed(
        date: i64,
        hour: i64,
        minute: i64,
        minutes: u32,
        tentative: bool,
        title: &'static str,
    ) -> Planned<'static> {
        Planned {
            when: When::Timed {
                start: UtcSeconds(date * 86_400 + hour * 3_600 + minute * 60),
                duration_min: minutes,
            },
            tentative,
            title,
        }
    }
    [
        all_day(0, 1, false, "Garden club"),
        all_day(0, 1, false, "Library books due"),
        all_day(0, 1, false, "Recycling"),
        all_day(1, 2, false, "Grandma visits"),
        all_day(1, 1, false, "Trash day"),
        all_day(2, 2, true, "Ski trip?"),
        all_day(3, 1, false, "Marathon"),
        timed(0, 8, 30, 30, false, "Standup"),
        timed(0, 10, 15, 45, false, "Dentist"),
        timed(0, 10, 15, 30, false, "Swim lesson"),
        timed(0, 12, 45, 60, false, "Lunch with Marta"),
        timed(0, 14, 30, 60, true, "Coffee with Jo"),
        timed(0, 16, 30, 90, false, "Parent evening"),
        timed(0, 22, 0, 750, false, "Night shift"),
        timed(1, 9, 0, 60, false, "Design review"),
        timed(1, 11, 0, 60, false, "Interview"),
        timed(1, 11, 0, 60, false, "Team sync"),
        timed(1, 11, 15, 30, false, "Call with Ines"),
        timed(1, 18, 30, 120, false, "Dinner at Marta's"),
        timed(2, 9, 30, 90, false, "Farmers market"),
        timed(2, 11, 0, 45, false, "Piano lesson"),
        timed(2, 15, 0, 180, true, "Birthday party"),
        timed(3, 10, 30, 90, false, "Brunch"),
        timed(3, 13, 0, 240, true, "Hike"),
    ]
};

impl App {
    /// Shows View::TouchSizes with every target paper, and makes a tap on one flip it (replacing
    /// any `target-tapped` handler). A target flips on release, so release where the press was.
    pub fn show_touch_sizes(&self) {
        use slint::Model;
        let sizes: Vec<f32> = TOUCH_SIZES.iter().map(|&s| s.into()).collect();
        self.set_touch_sizes(ModelRc::new(VecModel::from(sizes)));
        let lit = Rc::new(VecModel::from(vec![
            false;
            TOUCH_SIZES.len() * TARGETS_PER_COLUMN
        ]));
        self.set_lit(ModelRc::from(lit.clone()));
        // One model, one entry flipped: Slint redraws that target and nothing else.
        self.on_target_tapped(move |i| {
            if let Some(on) = lit.row_data(i as usize) {
                lit.set_row_data(i as usize, !on);
            }
        });
        self.set_view(View::TouchSizes);
    }
}

/// The sizes, in px, of View::TouchSizes' columns.
pub const TOUCH_SIZES: [u16; 4] = [63, 72, 81, 108];

/// The targets in each column of View::TouchSizes: five rows, then three squares.
pub const TARGETS_PER_COLUMN: usize = 8;

/// The box of target `i` of View::TouchSizes, as (x, y, w, h) in px. The column is
/// `i / TARGETS_PER_COLUMN`; within it, 0 to 4 are the rows top to bottom and 5 to 7 the squares
/// left to right. The arithmetic is gallery/touch.slint's, on the tokens' values (a margin of 32,
/// a gutter of 64, 16 between targets, 48 above the squares), and tests/slint/touch.rs checks it.
pub fn target_rect(i: usize) -> (u16, u16, u16, u16) {
    let (column, k) = (i / TARGETS_PER_COLUMN, (i % TARGETS_PER_COLUMN) as u16);
    let size = TOUCH_SIZES[column];
    let x = 32 + 468 * column as u16;
    if k < 5 {
        (x, 104 + k * (size + 16), 404, size)
    } else {
        (x + (k - 5) * (size + 16), 216 + 5 * size, size, size)
    }
}

/// Which gallery page is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Gallery {
    page: usize,
}

impl Gallery {
    pub fn name(&self) -> &'static str {
        views()[self.page].0
    }

    pub fn view(&self) -> View {
        views()[self.page].1
    }

    /// The page after this one; the last is followed by the first.
    pub fn next(&mut self) {
        self.page = (self.page + 1) % views().len();
    }

    /// The page before this one; the first is preceded by the last.
    pub fn previous(&mut self) {
        self.page = (self.page + views().len() - 1) % views().len();
    }

    /// Turns the page for a touch with two fingers or a swipe to the left (the next), or a
    /// swipe to the right (the previous). Returns whether it did.
    pub fn turn(&mut self, event: Event) -> bool {
        match event {
            Event::TwoFingers | Event::Swipe(Direction::Left) => self.next(),
            Event::Swipe(Direction::Right) => self.previous(),
            _ => return false,
        }
        true
    }

    pub fn apply(&self, app: &App) {
        show(app, self.view());
    }

    /// `apply` with the dashboard's sample given, as `show_with` takes it.
    pub fn apply_with(&self, app: &App, sample: &mut Sample) {
        show_with(app, self.view(), sample);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sample_page_s_events_are_in_the_order_of_the_wire() {
        assert!(PAGE_EVENTS.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(PAGE_EVENTS.len() <= protocol::calendar::EVENTS_MAX);
    }

    #[test]
    fn the_gallery_pages_round_and_back_to_the_first() {
        let mut gallery = Gallery::default();
        assert_eq!(gallery.name(), views()[0].0);
        for (name, _) in &views()[1..] {
            gallery.next();
            assert_eq!(gallery.name(), *name);
        }
        gallery.next();
        assert_eq!(gallery, Gallery::default());
        gallery.previous();
        assert_eq!(gallery.name(), views().last().unwrap().0);
        gallery.next();
        assert_eq!(gallery, Gallery::default());
    }

    #[test]
    fn two_fingers_and_swipes_turn_the_page_and_a_tap_does_not() {
        let mut gallery = Gallery::default();
        assert!(gallery.turn(Event::TwoFingers) && gallery.turn(Event::Swipe(Direction::Left)));
        assert_eq!(gallery.name(), views()[2].0);
        assert!(gallery.turn(Event::Swipe(Direction::Right)));
        assert_eq!(gallery.name(), views()[1].0);
        let other = [Event::Tap((9, 9)), Event::Up, Event::Swipe(Direction::Up)];
        assert!(!other.into_iter().any(|event| gallery.turn(event)));
        assert_eq!(gallery.name(), views()[1].0);
    }
}
