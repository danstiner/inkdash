//! The hills on the screen: the weather widget's day and the weather page's five, each shaped
//! as a [`Hill`] and painted over the place Slint leaves for it.

use std::cell::RefCell;
use std::thread::LocalKey;

use protocol::weather::page::PAGE_DAYS;
use protocol::weather::{HOUR_MARKS, Hours};
use render::{Grey, Painter};
use slint::ComponentHandle;

use crate::hill::{Hill, TALL};
use crate::weather_page::{HOUR_PX, LEFT};
use crate::{
    App, View, WeatherPagePlacement, WeatherPageText, WeatherPlacement, WeatherText, WidgetKind,
    slots,
};

/// Two pixels of a hill's place, in the grey Slint draws it in, white on the panel. Another
/// pair has something over the hill and is left. One pixel is not enough: the faintest edge of
/// a letter can be of that grey too.
const PLACE: [Grey; 2] = [Grey(254); 2];
const DAY_HOURS: usize = HOUR_MARKS - 1;
/// The most hours a hill has: the page's.
const HOURS_MAX: usize = PAGE_DAYS * DAY_HOURS;

/// Days of hours end to end: what a hill is shaped from. None is no hill.
#[derive(Clone, PartialEq)]
pub struct Strip {
    /// The marks of the first `hours` hours: one more than them.
    degrees: [i16; HOURS_MAX + 1],
    sky: [u8; HOURS_MAX],
    hours: usize,
    freezing: i16,
}

impl Strip {
    pub const EMPTY: Strip = Strip {
        degrees: [0; HOURS_MAX + 1],
        sky: [0; HOURS_MAX],
        hours: 0,
        freezing: 0,
    };

    /// Adds a day after the last. Its first mark is the last day's last, at the same midnight.
    pub fn push(&mut self, day: &Hours) {
        let Some(sky) = self.sky.get_mut(self.hours..self.hours + DAY_HOURS) else {
            return;
        };
        sky.copy_from_slice(&day.sky);
        self.degrees[self.hours..self.hours + HOUR_MARKS].copy_from_slice(&day.degrees);
        self.hours += DAY_HOURS;
        self.freezing = day.freezing;
    }

    pub fn hours(&self) -> usize {
        self.hours
    }
}

struct Held {
    strip: Strip,
    /// The hill is not of `strip` yet: the painter shapes it at its next line.
    stale: bool,
    /// The painter's hill and a row of it: none before a painter is made.
    hill: Option<(Hill, Vec<Grey>)>,
}

impl Held {
    const NONE: Held = Held {
        strip: Strip::EMPTY,
        stale: false,
        hill: None,
    };
}

type Place = LocalKey<RefCell<Held>>;

thread_local! {
    /// What this thread's app shows as its weather widget's hill, and on its weather page.
    static WIDGET: RefCell<Held> = const { RefCell::new(Held::NONE) };
    static PAGE: RefCell<Held> = const { RefCell::new(Held::NONE) };
}

/// Has the widget's painter paint `today` from now on. Returns whether it differs from the
/// last; Slint draws the hill's place again only when `WeatherText.hill-repaint` changes.
pub(crate) fn hold_widget(today: Option<&Hours>) -> bool {
    let mut strip = Strip::EMPTY;
    if let Some(today) = today {
        strip.push(today);
    }
    hold(&WIDGET, &strip)
}

/// The same for the page's days and `WeatherPageText.repaint`.
pub(crate) fn hold_page(strip: &Strip) -> bool {
    hold(&PAGE, strip)
}

fn hold(place: &'static Place, strip: &Strip) -> bool {
    place.with_borrow_mut(|held| {
        if held.strip == *strip {
            return false;
        }
        held.strip.clone_from(strip);
        held.stale = true;
        true
    })
}

/// Paints the widget's hill where `app`'s dashboard has its place: against the right side of
/// the weather's slot.
pub(crate) fn widget_painter(app: &App) -> Painter {
    let width = app.global::<WeatherPlacement>().get_hill_width() as usize;
    app.global::<WeatherText>().set_hill_height(TALL as f32);
    let slot = (0..slots::SLOTS).find(|slot| slots::can_draw(*slot, WidgetKind::Weather));
    let slot = slots::rect(app, slot.expect("a slot draws the weather"));
    let left = usize::from(slot.x + slot.w) - width;
    let shown =
        |app: &App| app.get_view() == View::Dashboard && app.global::<WeatherText>().get_hill();
    painter(
        app,
        &WIDGET,
        (DAY_HOURS, width / DAY_HOURS),
        (left, slot.y),
        shown,
    )
}

/// Paints the page's hill where `app`'s weather page has its place.
pub(crate) fn page_painter(app: &App) -> Painter {
    app.global::<WeatherPageText>()
        .set_strip_height(TALL as f32);
    let top = app.global::<WeatherPagePlacement>().get_strip_y() as u16;
    let shown = |app: &App| app.get_view() == View::WeatherPage;
    painter(
        app,
        &PAGE,
        (HOURS_MAX, HOUR_PX.into()),
        (LEFT.into(), top),
        shown,
    )
}

/// Paints the hill held at `place`, of up to `hours` at `hour_px` each, with its top left at
/// `(left, top)`, while `shown`.
fn painter(
    app: &App,
    place: &'static Place,
    (hours, hour_px): (usize, usize),
    (left, top): (usize, u16),
    shown: fn(&App) -> bool,
) -> Painter {
    place.with_borrow_mut(|held| {
        held.hill = Some((Hill::new(hours, hour_px), vec![Grey(255); hours * hour_px]));
        held.stale = true;
    });
    let app = app.as_weak();
    Box::new(move || {
        if !shown(&app.upgrade()?) {
            return None;
        }
        Some(Box::new(move |y, x, line| {
            let Some(row) = y
                .checked_sub(top)
                .map(usize::from)
                .filter(|row| *row < TALL)
            else {
                return;
            };
            place.with_borrow_mut(|held| {
                let Some((hill, own)) = &mut held.hill else {
                    return;
                };
                if std::mem::take(&mut held.stale) {
                    let strip = &held.strip;
                    let (marks, sky) = (&strip.degrees[..=strip.hours], &strip.sky[..strip.hours]);
                    hill.set(marks, sky, strip.freezing);
                }
                // The part of the line in the hill. Slint's lines and the hill's left are on the
                // panel's 4-px grid, so it is whole pairs.
                let x = usize::from(x);
                let (from, to) = (left.max(x), (left + hill.width()).min(x + line.len()));
                if from >= to {
                    return;
                }
                hill.paint_row(row, own);
                let own = own[from - left..to - left].as_chunks::<2>().0;
                let pairs = line[from - x..to - x].as_chunks_mut::<2>().0;
                for (pair, own) in pairs.iter_mut().zip(own) {
                    if *pair == PLACE {
                        *pair = *own;
                    }
                }
            });
        }))
    })
}
