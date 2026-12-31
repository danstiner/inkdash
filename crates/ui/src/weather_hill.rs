//! The weather widget's hill on the screen: today's hours shaped as a [`Hill`] and painted over
//! the place `widgets/weather.slint` leaves for it.

use std::cell::RefCell;

use protocol::TemperatureScale;
use protocol::weather::Hours;
use render::{Grey, Painter};
use slint::ComponentHandle;

use crate::hill::{Hill, TALL};
use crate::{App, View, WeatherPlacement, WeatherText, WidgetKind, slots};

/// Two pixels of the hill's place, in the grey Slint draws it in (widgets/weather.slint), white
/// on the panel. Another pair has something over the hill and is left. One pixel is not enough:
/// the faintest edge of a letter can be of that grey too.
const PLACE: [Grey; 2] = [Grey(254); 2];
const HOURS: usize = 24;

struct Held {
    /// Today's hours and the unit they are in.
    today: Option<(Hours, TemperatureScale)>,
    /// The hill is not of `today` yet: the painter shapes it at its next line.
    stale: bool,
    /// The painter's hill and a row of it: none before a painter is made.
    hill: Option<(Hill, Vec<Grey>)>,
}

thread_local! {
    /// What this thread's app shows as its weather widget's hill.
    static HELD: RefCell<Held> = const {
        RefCell::new(Held {
            today: None,
            stale: false,
            hill: None,
        })
    };
}

/// Has the painter paint `today` from now on. Returns whether it differs from the last; Slint
/// draws the hill's place again only when `WeatherText.hill-repaint` changes.
pub(crate) fn hold(today: Option<(Hours, TemperatureScale)>) -> bool {
    HELD.with_borrow_mut(|held| {
        if held.today == today {
            return false;
        }
        (held.today, held.stale) = (today, true);
        true
    })
}

/// Paints the hill held, where `app`'s dashboard has its place: against the right side of the
/// weather's slot.
pub(crate) fn painter(app: &App) -> Painter {
    let width = app.global::<WeatherPlacement>().get_hill_width() as usize;
    app.global::<WeatherText>().set_hill_height(TALL as f32);
    let slot = (0..slots::SLOTS).find(|slot| slots::can_draw(*slot, WidgetKind::Weather));
    let slot = slots::rect(app, slot.expect("a slot draws the weather"));
    let (left, top) = (usize::from(slot.x + slot.w) - width, slot.y);
    HELD.with_borrow_mut(|held| {
        held.hill = Some((Hill::new(HOURS, width / HOURS), vec![Grey(255); width]));
        held.stale = true;
    });
    let app = app.as_weak();
    Box::new(move || {
        let app = app.upgrade()?;
        if app.get_view() != View::Dashboard || !app.global::<WeatherText>().get_hill() {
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
            HELD.with_borrow_mut(|held| {
                let Some((hill, own)) = &mut held.hill else {
                    return;
                };
                if let (true, Some((today, unit))) = (std::mem::take(&mut held.stale), &held.today)
                {
                    hill.set(&today.degrees, &today.sky, *unit);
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
