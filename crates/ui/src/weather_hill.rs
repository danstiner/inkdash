//! The hills on the screen: the weather widget's day and the weather page's days, each shaped
//! as a [`Hill`] and painted over the place Slint leaves for it.

use std::cell::RefCell;
use std::rc::Rc;

use protocol::TemperatureScale;
use protocol::weather::page::PAGE_DAYS;
use protocol::weather::{HOUR_MARKS, Hours};
use render::{Grey, Painter};
use slint::{ComponentHandle, Model, ModelRc, VecModel};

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

/// Days of hours end to end, their degrees in one unit: what a hill is shaped from. With no
/// hours it is no hill.
#[derive(Clone, PartialEq)]
pub struct Strip {
    /// The marks of the first `hours` hours: one more than them.
    degrees: [i16; HOURS_MAX + 1],
    sky: [u8; HOURS_MAX],
    wind: [u8; HOURS_MAX],
    hours: usize,
    unit: TemperatureScale,
}

impl Strip {
    pub fn new(unit: TemperatureScale) -> Strip {
        Strip {
            degrees: [0; HOURS_MAX + 1],
            sky: [0; HOURS_MAX],
            wind: [0; HOURS_MAX],
            hours: 0,
            unit,
        }
    }

    /// Adds a day after the last. Its first mark is the last day's last, at the same midnight.
    pub fn push(&mut self, day: &Hours) {
        let Some(sky) = self.sky.get_mut(self.hours..self.hours + DAY_HOURS) else {
            return;
        };
        sky.copy_from_slice(&day.sky);
        self.wind[self.hours..self.hours + DAY_HOURS].copy_from_slice(&day.wind);
        self.degrees[self.hours..self.hours + HOUR_MARKS].copy_from_slice(&day.degrees);
        self.hours += DAY_HOURS;
    }

    pub fn hours(&self) -> usize {
        self.hours
    }

    /// The rows a strip of up to `hours` is in Slint, where the painter reads it: whether its
    /// degrees are Fahrenheit, its count of hours, their marks' degrees and each hour's sky
    /// with its wind in the byte over it. They are made at start and written in place.
    fn rows(hours: usize) -> ModelRc<i32> {
        ModelRc::new(VecModel::from(vec![0; 2 + hours + 1 + hours]))
    }

    fn write(&self, rows: &ModelRc<i32>) {
        let head = [
            i32::from(self.unit == TemperatureScale::Fahrenheit),
            self.hours as i32,
        ];
        let degrees = self.degrees[..=self.hours].iter().map(|d| i32::from(*d));
        let wind = &self.wind[..self.hours];
        let sky = self.sky[..self.hours].iter().zip(wind);
        let sky = sky.map(|(sky, wind)| i32::from(*sky) | i32::from(*wind) << 8);
        for (row, value) in head.into_iter().chain(degrees).chain(sky).enumerate() {
            rows.set_row_data(row, value);
        }
    }

    fn read(&mut self, rows: &ModelRc<i32>) {
        let row = |row| rows.row_data(row).unwrap_or(0);
        self.unit = match row(0) {
            0 => TemperatureScale::Celsius,
            _ => TemperatureScale::Fahrenheit,
        };
        self.hours = (row(1) as usize).min(HOURS_MAX);
        for mark in 0..=self.hours {
            self.degrees[mark] = row(2 + mark) as i16;
        }
        for hour in 0..self.hours {
            let [sky, wind, ..] = row(2 + self.hours + 1 + hour).to_le_bytes();
            (self.sky[hour], self.wind[hour]) = (sky, wind);
        }
    }
}

/// Has `app`'s widget painter paint `today`, whose degrees are in `unit`, from now on.
pub(crate) fn hold(app: &App, today: &Hours, unit: TemperatureScale) {
    let mut strip = Strip::new(unit);
    strip.push(today);
    let text = app.global::<WeatherText>();
    strip.write(&text.get_hill_hours());
    text.set_hill_version(text.get_hill_version().wrapping_add(1));
}

/// Has `app`'s page painter paint `strip` from now on.
pub(crate) fn hold_page(app: &App, strip: &Strip) {
    let text = app.global::<WeatherPageText>();
    strip.write(&text.get_strip_hours());
    text.set_strip_version(text.get_strip_version().wrapping_add(1));
}

/// Paints `app`'s widget hill where its dashboard has the hill's place: against the right side
/// of the weather's slot.
pub(crate) fn widget_painter(app: &App) -> Painter {
    let width = app.global::<WeatherPlacement>().get_hill_width() as usize;
    let text = app.global::<WeatherText>();
    text.set_hill_height(TALL as f32);
    text.set_hill_hours(Strip::rows(DAY_HOURS));
    let slot = (0..slots::SLOTS).find(|slot| slots::can_draw(*slot, WidgetKind::Weather));
    let slot = slots::rect(app, slot.expect("a slot draws the weather"));
    let left = usize::from(slot.x + slot.w) - width;
    painter(app, (DAY_HOURS, width / DAY_HOURS), (left, slot.y), |app| {
        let text = app.global::<WeatherText>();
        (app.get_view() == View::Dashboard && text.get_hill())
            .then(|| (text.get_hill_version(), text.get_hill_hours()))
    })
}

/// Paints `app`'s page hill where its weather page has the hill's place.
pub(crate) fn page_painter(app: &App) -> Painter {
    let text = app.global::<WeatherPageText>();
    text.set_strip_height(TALL as f32);
    text.set_strip_hours(Strip::rows(HOURS_MAX));
    let top = app.global::<WeatherPagePlacement>().get_strip_y() as u16;
    painter(
        app,
        (HOURS_MAX, HOUR_PX.into()),
        (LEFT.into(), top),
        |app| {
            let text = app.global::<WeatherPageText>();
            (app.get_view() == View::WeatherPage)
                .then(|| (text.get_strip_version(), text.get_strip_hours()))
        },
    )
}

/// The painter's hill, the strip it was shaped from at `version`, and a row of it.
struct Brush {
    hill: Hill,
    strip: Strip,
    version: Option<i32>,
    own: Vec<Grey>,
}

/// A hill's version and rows, as an app has them now: none while the hill is not on the screen.
type Held = fn(&App) -> Option<(i32, ModelRc<i32>)>;

/// Paints a hill of up to `hours` at `hour_px` each, with its top left at `(left, top)`. It is
/// shaped from the rows `held` gives, again when their version changes.
fn painter(
    app: &App,
    (hours, hour_px): (usize, usize),
    (left, top): (usize, u16),
    held: Held,
) -> Painter {
    let brush = Rc::new(RefCell::new(Brush {
        own: vec![Grey(255); hours * hour_px],
        hill: Hill::new(hours, hour_px),
        strip: Strip::new(TemperatureScale::Celsius),
        version: None,
    }));
    let app = app.as_weak();
    Box::new(move || {
        let (version, rows) = held(&app.upgrade()?)?;
        if brush.borrow().version != Some(version) {
            let Brush {
                hill,
                strip,
                version: shaped,
                ..
            } = &mut *brush.borrow_mut();
            *shaped = Some(version);
            strip.read(&rows);
            let (marks, hours) = (&strip.degrees[..=strip.hours], ..strip.hours);
            hill.set(marks, &strip.sky[hours], &strip.wind[hours], strip.unit);
        }
        let brush = brush.clone();
        Some(Box::new(move |y, x, line| {
            let Some(row) = y
                .checked_sub(top)
                .map(usize::from)
                .filter(|row| *row < TALL)
            else {
                return;
            };
            let Brush { hill, own, .. } = &mut *brush.borrow_mut();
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
        }))
    })
}
