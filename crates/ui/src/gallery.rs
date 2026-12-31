use std::rc::Rc;

use protocol::calendar::Event as Planned;
use protocol::cooking::{Cookbook, Entry, Ingredient, Recipe, RecipeId, Step};
use protocol::weather::page::{
    Alert, Figure, Page as WeatherPage, PageDay, Scale, Step as WeatherStep,
};
use protocol::weather::{DAYS_MAX, Day as WeatherDay, Forecast, Reading};
use protocol::{Date, Locale, TemperatureScale, UtcSeconds};
use render::{Direction, Event};
use slint::{ComponentHandle, ModelRc, VecModel};

use crate::battery_empty;
use crate::calendar_page;
use crate::calendar_screen;
use crate::cookbook_page;
use crate::cookbook_screen;
use crate::dashboard::{SAMPLE_MINUTE, SAMPLE_ZONE, Sample, sample_calendar};
use crate::strings::{Key, text};
use crate::weather_page;
use crate::weather_screen;
use crate::{App, ClockText, Cooking, View};

/// The gallery's pages by name. `fit` and the `sized-*` views are test fixtures with no golden,
/// and so are `battery-empty`, `calendar-page`, `cooking`, `cookbook-page` and `recipe-page`.
pub fn views() -> &'static [(&'static str, View)] {
    &[
        ("controls", View::Controls),
        ("type", View::Type),
        ("dashboard", View::Dashboard),
        ("battery-empty", View::BatteryEmpty),
        ("calendar-page", View::CalendarPage),
        ("weather-page", View::WeatherPage),
        ("cooking", View::Cooking),
        ("cookbook-page", View::CookbookPage),
        ("recipe-page", View::RecipePage),
    ]
}

/// When the battery ran out, as the gallery's empty-battery screen says it.
const SAMPLE_SINCE: &str = "Since 11:15 pm Thu 1 January";

/// Shows `view` on `app`. The dashboard shows the sample home, as its golden does, so the
/// bench and the hashes draw its widgets too, and the calendar page its sample days. The sample
/// is built for this call. The empty-battery screen shows a sample time.
pub fn show(app: &App, view: View) {
    match view {
        View::Dashboard | View::CalendarPage => show_with(app, view, &mut Sample::new(app)),
        View::WeatherPage => show_weather_page(app),
        View::Cooking => show_cooking(app),
        View::CookbookPage => show_cookbook_page(app),
        View::RecipePage => show_recipe(app),
        View::BatteryEmpty => battery_empty::show(app, None, Some(SAMPLE_SINCE)),
        _ => app.set_view(view),
    }
}

/// Shows `view` on `app` like `show`, with the sample given: one built for `app` by the
/// caller, which measures and allocates nothing more on each turn.
pub fn show_with(app: &App, view: View, sample: &mut Sample) {
    match view {
        View::Dashboard => {
            app.set_view(view);
            sample.show(app, SAMPLE_MINUTE);
        }
        View::CalendarPage => {
            app.set_view(view);
            show_calendar_page(app, sample, SAMPLE_MINUTE);
        }
        _ => show(app, view),
    }
}

/// The cooking frame at the sample home's time, with a failure.
fn show_cooking(app: &App) {
    app.set_view(View::Cooking);
    show_clock(app);
    let failed = text(None, Key::PackCookCookbookFailed);
    app.global::<Cooking>().set_failure(failed.into());
}

/// The sample home's time, for the cooking pages' side column.
fn show_clock(app: &App) {
    let clock = app.global::<ClockText>();
    clock.set_hours("9".into());
    clock.set_rest(":41".into());
    clock.set_weekday("Thursday".into());
    clock.set_date("1 January".into());
}

/// Gives `with` the sample recipe: 48 steps, both columns paged, headings and chips.
pub fn sample_recipe<R>(with: impl FnOnce(&Recipe<'_>) -> R) -> R {
    const FOODS: [&str; 6] = [
        "plain flour, sifted",
        "unsalted butter, cold and cubed",
        "olive oil",
        "red wine, a full-bodied one such as a Rioja, and a little more for the cook",
        "short ribs, trimmed",
        "carrots, peeled and cut in thick rounds",
    ];
    const QUANTITIES: [(f32, &str, &str); 6] = [
        (2.5, "cup", "cups"),
        (250.0, "g", ""),
        (1.0, "tbsp", ""),
        (750.0, "ml", ""),
        (1.5, "kg", ""),
        (3.0, "", ""),
    ];
    const METHOD: [&str; 5] = [
        "Heat the oven to 160 degrees and season the short ribs well on all sides.",
        "Bring a large pot of salted water to the boil and cook the pasta until just tender, then drain it and keep a cup of the water.",
        "Meanwhile, soften the onion in the butter over a low heat, stirring now and then, until sweet and golden.",
        "Pour in the wine and let it bubble until it has reduced by half, scraping up everything stuck to the pan.",
        "Cover tightly and cook until the meat falls from the bone. Rest it before serving.",
    ];
    let ingredients: [Ingredient<'_>; 40] = std::array::from_fn(|i| {
        let heading = i % 14 == 0;
        let (amount, unit, unit_plural) = if heading {
            (0.0, "", "")
        } else {
            QUANTITIES[i % 6]
        };
        Ingredient {
            heading,
            amount,
            unit,
            unit_plural,
            text: if heading {
                "For the sauce"
            } else {
                FOODS[i % 6]
            },
        }
    });
    let steps: [Step<'_>; 48] = std::array::from_fn(|i| {
        let heading = i % 16 == 0;
        let durations: &[u32] = match i % 5 {
            1 => &[480, 900, 5400],
            3 => &[1500],
            _ => &[],
        };
        Step {
            heading,
            continues: false,
            text: if heading { "Braise" } else { METHOD[i % 5] },
            durations: durations.into(),
        }
    });
    let recipe = Recipe {
        id: RecipeId([9; 16]),
        etag: 1,
        name: "Slow-braised short ribs with red wine",
        yields: 4.0,
        yield_text: "",
        times: "Prep 20 min \u{b7} Cook 3 h 10 min \u{b7} Total 3 h 30 min",
        ingredients: ingredients.as_slice().into(),
        steps: steps.as_slice().into(),
        more: 0,
        photo: None,
    };
    with(&recipe)
}

/// The sample recipe with two rows crossed off, one of them wrapped.
fn show_recipe(app: &App) {
    app.set_view(View::RecipePage);
    show_clock(app);
    sample_recipe(|recipe| {
        let mut page = crate::recipe_page::Page::new(app);
        page.open(app, recipe, None);
        page.tick(2);
        page.tick(3);
        page.show(app, recipe, None);
    });
}

/// The cookbook page's first page, of a cookbook long enough for a pager.
fn show_cookbook_page(app: &App) {
    const NAMES: [&str; 20] = [
        "Chicken and leek pie",
        "Mushroom risotto",
        "Roast squash soup",
        "Flatbreads",
        "Lamb kofta with yoghurt",
        "Tomato and basil pasta",
        "Dal with spinach",
        "Sourdough loaf",
        "Baked salmon with dill",
        "Potato gratin",
        "Lemon drizzle cake",
        "Beef stew with dumplings",
        "Green beans with almonds",
        "Overnight oats",
        "Pad thai",
        "Shakshuka",
        "Apple crumble",
        "Fish tacos",
        "Minestrone",
        "Cheese scones",
    ];
    let recipes: [Entry<'_>; 20] = std::array::from_fn(|i| Entry {
        id: RecipeId([i as u8; 16]),
        name: NAMES[i],
        categories: 0,
    });
    let book = Cookbook {
        etag: 1,
        categories: [][..].into(),
        more_categories: 0,
        recipes: recipes.as_slice().into(),
        more: 0,
    };
    app.set_view(View::CookbookPage);
    show_clock(app);
    // The device shows the views on one app: the cooking view's failure would stay.
    app.global::<Cooking>().set_failure("".into());
    let view = cookbook_page::view(&book, None, 0, cookbook_screen::room(app));
    cookbook_screen::Shown::new(app).show(app, &view, None);
}

/// Gives `app` the calendar page's sample: four days from the sample home's first, at
/// `minute` of the first, with a busy day each.
pub fn show_calendar_page(app: &App, sample: &mut Sample, minute: i64) {
    let calendar = sample_calendar(4, &PAGE_EVENTS);
    let locale = sample.home.locale.as_ref();
    let now = UtcSeconds(minute * 60);
    let (room, line) = calendar_screen::room_and_line(app);
    let page = calendar_page::view(Some(&calendar), locale, None, &SAMPLE_ZONE, now, room, line)
        .expect("the sample calendar is fresh");
    sample.page.update(&page, locale);
    sample.page.apply(app);
}

/// Gives `with` the weather page's sample, of Thursday 24 December, the widget's forecast that
/// goes with it, and its time, 09:41.
pub fn sample_weather_page<R>(
    with: impl FnOnce(&WeatherPage<'_>, &Forecast, UtcSeconds) -> R,
) -> R {
    use protocol::weather::Condition::{self, *};
    const DATE: Date = Date(20_811);
    const FIRST: UtcSeconds = UtcSeconds(DATE.0 as i64 * 86_400 + 9 * 3600);
    // From 09:00 on the first day to the end of the fifth.
    const DEGREES: [i16; 111] = [
        47, 47, 48, 48, 49, 49, 49, 49, 49, 49, 49, 48, 48, 47, 46, //
        44, 42, 41, 40, 40, 39, 39, 40, 41, 42, 43, 45, 46, 48, 48, 49, 49, 48, 48, 47, 46, 45, 44,
        42, //
        39, 37, 36, 35, 35, 34, 34, 35, 36, 37, 38, 40, 41, 43, 43, 44, 44, 43, 43, 42, 41, 40, 39,
        38, //
        36, 34, 33, 33, 33, 32, 32, 33, 33, 34, 35, 37, 38, 39, 39, 40, 40, 40, 39, 39, 38, 37, 36,
        35, //
        34, 32, 31, 31, 31, 30, 30, 31, 31, 32, 33, 35, 36, 37, 37, 38, 38, 38, 37, 37, 36, 35, 35,
        34,
    ];
    // Each run of like steps: how many, their hours, height, shade and whether they are snow.
    const STEPS: [(usize, u8, u8, u8, bool); 28] = [
        (1, 1, 102, 9, false),
        (1, 1, 179, 9, false),
        (2, 1, 230, 9, false),
        (1, 1, 179, 9, false),
        (1, 1, 128, 9, false),
        (1, 1, 102, 6, false),
        (1, 1, 77, 6, false),
        (1, 1, 51, 3, false),
        (3, 1, 26, 0, false),
        (2, 1, 51, 3, false),
        (2, 1, 51, 6, false),
        (2, 1, 51, 3, false),
        (1, 1, 26, 3, false),
        (4, 1, 26, 0, false),
        (1, 1, 26, 3, false),
        (1, 1, 51, 3, false),
        (1, 6, 26, 6, false),
        (1, 6, 26, 3, false),
        (1, 6, 51, 6, false),
        (1, 6, 77, 6, false),
        // Six hours over the plot's top, then six that fill it.
        (1, 6, 255, 9, false),
        (1, 6, 254, 9, false),
        (1, 6, 153, 9, true),
        (1, 6, 128, 6, true),
        (1, 6, 77, 3, true),
        (1, 6, 26, 0, false),
        (2, 6, 9, 0, false),
        (2, 12, 9, 0, false),
    ];
    let steps: Vec<WeatherStep> = STEPS
        .into_iter()
        .flat_map(|(count, hours, height, shade, snow)| {
            let step = WeatherStep {
                hours,
                height,
                shade,
                snow,
            };
            std::iter::repeat_n(step, count)
        })
        .collect();
    let day = |day: Condition, night: Condition, chance, total| PageDay {
        hours: None,
        day: Some(day),
        night: Some(night),
        chance: Some(chance),
        total,
        flags: [""; 2],
    };
    let figures = [
        ("Humidity", "82%"),
        ("Dew point", "43°"),
        ("Wind", "9 mph SW"),
        ("UV index", "1"),
        ("Air quality", "42"),
        ("Sunset", "16:24"),
    ]
    .map(|(label, value)| Figure { label, value });
    let at = |day: i64, hour: i64| UtcSeconds((i64::from(DATE.0) + day) * 86_400 + hour * 3600);
    let alerts = [
        Alert {
            name: "Winter storm watch",
            starts: at(2, 16),
            ends: at(3, 12),
            // As long as the wire allows.
            text: "Heavy snow possible above 500 feet. Total snow accumulations of 2 to 5 inches, with up to 9 inches on the highest hills. Winds could gust as high as 45 mph and bring down branches that are heavy with snow.\n\
From Saturday afternoon through Sunday noon. The snow is likely to be heaviest between midnight and 06:00 on Sunday.\n\
Travel could be very difficult. Wet roads may freeze overnight, and bridges and passes freeze first. Power may be out for some hours in places. Plan to be home before dark on Saturday, and keep a torch, blankets, food and water in the car if you must drive on Sunday.",
        },
        Alert {
            name: "Wind advisory",
            starts: at(1, 18),
            ends: at(2, 6),
            text: "South winds of 20 to 30 mph, with gusts up to 50 mph.",
        },
    ];
    let mut days = [
        day(Rainy, Rainy, 90, "0.6 in"),
        day(Rainy, Rainy, 60, "0.2 in"),
        day(Pouring, Snowy, 90, "1.4 in"),
        day(Snowy, Cloudy, 70, "2 in snow"),
        day(PartlyCloudy, ClearNight, 20, ""),
    ];
    days[4].flags[0] = "AQI 112";
    let page = WeatherPage {
        date: DATE,
        now: None,
        first_hour: FIRST,
        degrees: DEGREES[..].into(),
        conditions: [Rainy as u8; DEGREES.len()][..].into(),
        days,
        first_step: FIRST,
        steps: steps[..].into(),
        scale: Scale {
            caption: "Inches per hour",
            low: "0.04",
            high: "0.08",
        },
        figures: figures[..].into(),
        alerts: alerts[..].into(),
    };
    let forecast = Forecast {
        today: None,
        date: DATE,
        days: [WeatherDay::EMPTY; DAYS_MAX],
        current: Some(Reading {
            degrees: 48,
            observed: FIRST,
        }),
    };
    with(&page, &forecast, FIRST + 41 * 60)
}

/// The weather page's sample.
fn show_weather_page(app: &App) {
    app.set_view(View::WeatherPage);
    // The sample's degrees are Fahrenheit's.
    let locale = Locale {
        temperature_scale: TemperatureScale::Fahrenheit,
        ..Locale::FALLBACK
    };
    sample_weather_page(|page, forecast, now| {
        let page = weather_page::view(page, Some(forecast), Some(&locale), None, &SAMPLE_ZONE, now);
        let page = page.expect("the sample page has hours left");
        let mut shown = weather_screen::Shown::new();
        shown.update(&page);
        shown.apply(app);
    });
}

/// The sample page's events, in the order of the wire: all-day ones across the days, three on
/// the first day (eight timed events there: two past at 09:41, one of them a 5-minute one),
/// three at once on the second morning, and one that runs into the next day.
static PAGE_EVENTS: [Planned<'static>; 25] = {
    use crate::dashboard::sample_event::{all_day, timed};
    [
        all_day(0, 1, false, "Garden club"),
        all_day(0, 1, false, "Library books due"),
        all_day(0, 1, false, "Recycling"),
        all_day(1, 2, false, "Grandma visits"),
        all_day(1, 1, false, "Trash day"),
        all_day(2, 2, true, "Ski trip?"),
        all_day(3, 1, false, "Marathon"),
        timed(0, 8, 30, 30, false, "Standup"),
        timed(0, 9, 0, 5, false, "Check-in"),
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
            Event::TwoFingers | Event::Swipe(Direction::Left, _) => self.next(),
            Event::Swipe(Direction::Right, _) => self.previous(),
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
        let swipe = |direction| Event::Swipe(direction, (9, 9));
        assert!(gallery.turn(Event::TwoFingers) && gallery.turn(swipe(Direction::Left)));
        assert_eq!(gallery.name(), views()[2].0);
        assert!(gallery.turn(swipe(Direction::Right)));
        assert_eq!(gallery.name(), views()[1].0);
        let other = [Event::Tap((9, 9)), Event::Up, swipe(Direction::Up)];
        assert!(!other.into_iter().any(|event| gallery.turn(event)));
        assert_eq!(gallery.name(), views()[1].0);
    }
}
