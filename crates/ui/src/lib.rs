pub mod actions_widget;
pub mod battery_empty;
pub mod calendar;
pub mod calendar_page;
pub mod calendar_screen;
pub mod calendar_widget;
pub mod clock;
pub mod column;
pub mod cookbook_page;
pub mod cookbook_screen;
pub mod cooking;
pub mod cooking_frame;
pub mod cooking_pages;
pub mod dashboard;
pub mod days;
pub mod empty_day;
pub mod fonts;
#[cfg(feature = "gallery")]
pub mod gallery;
mod hill;
pub mod icons;
pub mod navigation;
pub mod recipe;
pub mod recipe_page;
pub mod showcase_widget;
pub mod slots;
pub mod strings;
pub mod thermostat_widget;
pub mod timers;
pub mod timers_widget;
pub mod toast;
pub mod todo_widget;
pub mod update_notice;
pub mod weather;
mod weather_hill;
pub mod weather_page;
pub mod weather_screen;
pub mod weather_widget;

use std::cell::RefCell;
use std::rc::Rc;

use render::{ControlBox, Rect};
use slint::platform::WindowEvent;
use slint::{ComponentHandle, LogicalPosition, ModelRc, PhysicalSize, VecModel};

slint::include_modules!();

/// How far, in px, any style's ink reaches outside its box: the margin a pipeline redraws around a change.
pub const INK_BLEED: u16 = 12;

/// The dashboard's layouts, one for each file in `layouts/` (but the test-only ones).
pub fn layouts() -> &'static [&'static str] {
    &["overview"]
}

impl App {
    /// Shows the layout `name`; a name `layouts()` does not list shows the first.
    pub fn show_layout(&self, name: &str) {
        let known = layouts().contains(&name) || name == "test-columns";
        self.set_layout(if known { name } else { layouts()[0] }.into());
    }

    /// The width, in px, `text` has in the Display style. It sets a hidden probe and draws
    /// nothing.
    pub fn display_width(&self, text: &str) -> f32 {
        self.set_display_probe_text(text.into());
        self.get_display_text_width()
    }

    /// The width, in px, `text` has in the Headline style. It sets a hidden probe and draws
    /// nothing. Only the gallery's app has the probe: the tests measure with it.
    #[cfg(feature = "gallery")]
    pub fn headline_width(&self, text: &str) -> f32 {
        self.set_headline_probe_text(text.into());
        self.get_headline_text_width()
    }

    /// The width, in px, `text` has in the Body style. It sets a hidden probe and draws nothing.
    pub fn body_width(&self, text: &str) -> f32 {
        self.set_body_probe_text(text.into());
        self.get_body_text_width()
    }

    /// The width, in px, `text` has in the Body Secondary style. It sets a hidden probe and draws
    /// nothing.
    pub fn body_secondary_width(&self, text: &str) -> f32 {
        self.set_body_secondary_probe_text(text.into());
        self.get_body_secondary_text_width()
    }

    /// The lines an ingredient's `quantity` and `text` wrap to as its row's words.
    pub fn ingredient_lines(&self, quantity: &str, text: &str) -> u32 {
        let width = self.global::<RecipePlacement>().get_ingredients_width();
        self.cross_off_lines(quantity, text, width)
    }

    /// The lines `words` wrap to in `width` as cross-off text, after `lead` in bold.
    fn cross_off_lines(&self, lead: &str, words: &str, width: f32) -> u32 {
        self.set_lines_probe_width(width);
        self.set_quantity_probe_text(lead.into());
        self.set_lines_probe_text(words.into());
        // The words are a StyledText, whose lines are the font's natural height apart.
        let types = self.global::<Type>();
        let pitch = types.get_natural_line() * types.get_body_regular().size;
        (self.get_ingredient_probe_height() / pitch).round() as u32
    }

    /// The lines `text` wraps to as a heading, in capitals, in the ingredients' column.
    pub fn ingredient_heading_lines(&self, text: &str) -> u32 {
        let width = self.global::<RecipePlacement>().get_ingredients_width();
        self.heading_lines(text, width)
    }

    /// The lines `text` wraps to as a heading, in capitals, in the method's column.
    pub fn step_heading_lines(&self, text: &str) -> u32 {
        let width = self.global::<RecipePlacement>().get_method_width();
        self.heading_lines(text, width)
    }

    /// The lines a to-do item's `title` wraps to beside its `due` date, which is empty for an
    /// item that shows none, and the width its words have.
    pub fn todo_lines(&self, title: &str, due: &str) -> (u32, f32) {
        let place = self.global::<TodoPlacement>();
        let mut width = place.get_words_width();
        if !due.is_empty() {
            width -= self.body_secondary_width(due).ceil() + place.get_due_gap();
        }
        (self.cross_off_lines("", title, width), width)
    }

    fn heading_lines(&self, text: &str, width: f32) -> u32 {
        self.set_lines_probe_width(width);
        self.set_lines_probe_text(text.into());
        lines(
            self.get_heading_probe_height(),
            self.global::<Type>().get_label(),
        )
    }

    /// The lines `text` wraps to as a step's text.
    pub fn step_lines(&self, text: &str) -> u32 {
        self.set_lines_probe_text(text.into());
        lines(
            self.get_step_probe_height(),
            self.global::<Type>().get_body_serif(),
        )
    }

    /// The width, in px, `text` has as a chip's text.
    pub fn chip_text_width(&self, text: &str) -> f32 {
        self.set_lines_probe_text(text.into());
        self.get_chip_probe_width()
    }

    /// What each ASCII digit advances in the Display style, measured once.
    pub fn measure_clock_digits(&self) -> clock::Advances {
        let mut advances = [0.0; 10];
        for (digit, advance) in advances.iter_mut().enumerate() {
            *advance = self.display_width(&digit.to_string());
        }
        clock::Advances(advances)
    }
}

/// The lines a text `height` px tall holds in `style`.
fn lines(height: f32, style: TextStyle) -> u32 {
    (height / style.line_pitch).round() as u32
}

/// Makes the app. Panics unless `fonts::install()` ran on this thread before Slint started:
/// Slint would otherwise find and use the machine's fonts.
pub fn app() -> App {
    app_with(None)
}

/// [`app`] with the device's strings from `pack`, if the pack in use has any: all English when it
/// has none, and the English of any key it lacks. Fills `Strings` once, here.
pub fn app_with(pack: Option<localepack::Strings<'_>>) -> App {
    let known = fonts::families();
    assert!(
        known == fonts::FAMILIES,
        "call ui::fonts::install() on this thread before Slint starts: \
         Slint knows {} font families, not just ours",
        known.len()
    );
    let app = App::new().expect("Slint's platform is set");
    icons::install(&app);
    thermostat_widget::install(&app);
    strings::set(&app, pack);
    app.set_widgets(ModelRc::new(VecModel::from(
        slots::Layout::FRESH.widgets.to_vec(),
    )));
    // A row for each slot, which `dashboard::show` fills.
    app.global::<ActionButtons>()
        .set_by_slot(ModelRc::new(VecModel::from(vec![
            ModelRc::default();
            slots::SLOTS
        ])));
    // The dashboard has the picture and the day's hill, and the weather page its days'.
    let mut showcase = showcase_widget::painter(&app);
    let mut hill = weather_hill::widget_painter(&app);
    let mut days = weather_hill::page_painter(&app);
    render::paint_with(Box::new(move || match (showcase(), hill()) {
        (Some(mut picture), Some(mut hill)) => Some(Box::new(move |y, x, line| {
            picture(y, x, line);
            hill(y, x, line);
        })),
        (picture, hill) => picture.or(hill).or_else(&mut days),
    }));
    app
}

/// The controls that take a press now, each with its drawn box and its tap box in screen px,
/// sorted by the drawn box's top, then its left.
///
/// Slint has no public way to walk its elements, so every control reports itself when asked:
/// see `Controls` and `Hit` in design/controls.slint.
///
/// Listed: a control that exists (one under a false `if` does not), is visible, enabled and not
/// pending, and has some of its tap box on the screen. Boxes are cut to the screen.
///
/// Only a control's own state counts. One inside a hidden element is still listed, so
/// tests/rules.rs lets only a control be hidden.
pub fn controls(app: &App) -> Vec<ControlBox> {
    let found = Rc::new(RefCell::new(Vec::new()));
    let (list, screen) = (found.clone(), app.window().size());
    let controls = app.global::<Controls>();
    // Takes the place of the last call's handler: every call fills its own list.
    controls.on_report(move |drawn, tap| {
        // The tap box holds the px a press lands on: a press at x hits from the first whole px
        // at or after the left edge. The drawn box holds every px drawn into.
        let tap = on_screen(tap, screen, f32::ceil);
        // No press reaches a control whose tap box is all off the screen.
        if tap.w > 0 && tap.h > 0 {
            let drawn = on_screen(drawn, screen, f32::floor);
            list.borrow_mut().push(ControlBox { drawn, tap });
        }
    });
    bring_up_to_date(app);
    // The ask: any new value will do. It only queues each Hit's `changed generation` handler.
    controls.set_generation(controls.get_generation().wrapping_add(1));
    // Slint runs the queued handlers here, so the list is whole on the next line.
    slint::platform::update_timers_and_animations();
    let mut found = found.take();
    found.sort_by_key(|c| (c.drawn.y, c.drawn.x));
    found
}

/// The areas drawn black and white only, in whole px and cut to the screen, sorted by top, then
/// left. A widget marks one with a `Cut` (design/cut.slint), which reports its box when asked,
/// as the controls do. Empty areas are left out, and so is a `Cut` under a false `if`.
///
/// Asking draws nothing. Left and top round down, right and bottom up.
pub fn cuts(app: &App) -> Vec<Rect> {
    let found = Rc::new(RefCell::new(Vec::new()));
    let (list, screen) = (found.clone(), app.window().size());
    let cuts = app.global::<Cuts>();
    // Takes the place of the last call's handler: every call fills its own list.
    cuts.on_report(move |area| {
        let area = on_screen(area, screen, f32::floor);
        if area.w > 0 && area.h > 0 {
            list.borrow_mut().push(area);
        }
    });
    bring_up_to_date(app);
    cuts.set_generation(cuts.get_generation().wrapping_add(1));
    slint::platform::update_timers_and_animations();
    let mut found = found.take();
    found.sort_by_key(|c| (c.y, c.x));
    found
}

/// Makes Slint create and drop what is under an `if`, which it does on draw or event, not on
/// property set: after a view change with no draw, the old elements would report. An
/// off-screen move does it; it reaches no control, and a held press stays held.
fn bring_up_to_date(app: &App) {
    app.window().dispatch_event(WindowEvent::PointerMoved {
        position: LogicalPosition::new(-1.0, -1.0),
    });
}

/// `area` in whole px, cut to the screen. `near` rounds its left and top edges; its right and
/// bottom edges round up.
fn on_screen(area: Area, screen: PhysicalSize, near: fn(f32) -> f32) -> Rect {
    let px = |at: f32, end: u32| at.clamp(0.0, end as f32) as u16;
    let (x, y) = (
        px(near(area.x), screen.width),
        px(near(area.y), screen.height),
    );
    let right = px((area.x + area.width).ceil(), screen.width);
    let bottom = px((area.y + area.height).ceil(), screen.height);
    Rect::new(x, y, right - x, bottom - y)
}
