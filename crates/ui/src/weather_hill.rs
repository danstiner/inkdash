//! The weather widget's hill on the screen: today's hours shaped as a [`Hill`] and painted over
//! the place `widgets/weather.slint` leaves for it.

use std::cell::RefCell;
use std::rc::Rc;

use protocol::TemperatureScale;
use protocol::weather::{HOUR_MARKS, Hours};
use render::{Grey, Painter};
use slint::{ComponentHandle, Model, ModelRc, VecModel};

use crate::hill::{Hill, TALL};
use crate::{App, View, WeatherPlacement, WeatherText, WidgetKind, slots};

/// Two pixels of the hill's place, in the grey Slint draws it in (widgets/weather.slint), white
/// on the panel. Another pair has something over the hill and is left. One pixel is not enough:
/// the faintest edge of a letter can be of that grey too.
const PLACE: [Grey; 2] = [Grey(254); 2];
const HOURS: usize = HOUR_MARKS - 1;
/// The rows of `WeatherText.hill-hours`: the degrees at the hour marks, each hour's sky, and
/// whether the degrees are Fahrenheit.
const ROWS: usize = HOUR_MARKS + HOURS + 1;

/// Has `app`'s painter paint `today`, whose degrees are in `unit`, from now on. The rows were
/// made at start and are written in place.
pub(crate) fn hold(app: &App, today: &Hours, unit: TemperatureScale) {
    let text = app.global::<WeatherText>();
    let rows = text.get_hill_hours();
    let degrees = today.degrees.iter().map(|degrees| i32::from(*degrees));
    let sky = today.sky.iter().map(|sky| i32::from(*sky));
    let fahrenheit = i32::from(unit == TemperatureScale::Fahrenheit);
    for (row, value) in degrees.chain(sky).chain([fahrenheit]).enumerate() {
        rows.set_row_data(row, value);
    }
    text.set_hill_version(text.get_hill_version().wrapping_add(1));
}

/// The painter's hill, a row of it, and the `hill-version` it was shaped at.
struct Brush {
    hill: Hill,
    own: Vec<Grey>,
    version: Option<i32>,
}

impl Brush {
    /// Shapes the hill of `rows`.
    fn shape(&mut self, rows: &ModelRc<i32>) {
        let row = |row| rows.row_data(row).unwrap_or(0);
        let degrees: [i16; HOUR_MARKS] = std::array::from_fn(|mark| row(mark) as i16);
        let sky: [u8; HOURS] = std::array::from_fn(|hour| row(HOUR_MARKS + hour) as u8);
        let unit = match row(ROWS - 1) {
            0 => TemperatureScale::Celsius,
            _ => TemperatureScale::Fahrenheit,
        };
        self.hill.set(&degrees, &sky, unit);
    }
}

/// Paints `app`'s hill where its dashboard has the hill's place: against the right side of the
/// weather's slot.
pub(crate) fn painter(app: &App) -> Painter {
    let width = app.global::<WeatherPlacement>().get_hill_width() as usize;
    let text = app.global::<WeatherText>();
    text.set_hill_height(TALL as f32);
    text.set_hill_hours(ModelRc::new(VecModel::from(vec![0; ROWS])));
    let slot = (0..slots::SLOTS).find(|slot| slots::can_draw(*slot, WidgetKind::Weather));
    let slot = slots::rect(app, slot.expect("a slot draws the weather"));
    let (left, top) = (usize::from(slot.x + slot.w) - width, slot.y);
    let brush = Rc::new(RefCell::new(Brush {
        hill: Hill::new(HOURS, width / HOURS),
        own: vec![Grey(255); width],
        version: None,
    }));
    let app = app.as_weak();
    Box::new(move || {
        let app = app.upgrade()?;
        let text = app.global::<WeatherText>();
        if app.get_view() != View::Dashboard || !text.get_hill() {
            return None;
        }
        let version = Some(text.get_hill_version());
        if brush.borrow().version != version {
            let mut brush = brush.borrow_mut();
            brush.version = version;
            brush.shape(&text.get_hill_hours());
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
