pub mod clock;
pub mod dashboard;
pub mod fonts;
#[cfg(feature = "gallery")]
mod gallery;
pub mod icons;

use std::cell::RefCell;
use std::rc::Rc;

use render::{ControlBox, Rect};
use slint::platform::WindowEvent;
use slint::{ComponentHandle, LogicalPosition, ModelRc, PhysicalSize, VecModel};

#[cfg(feature = "gallery")]
pub use gallery::Gallery;

slint::include_modules!();

/// How far, in px, any style's ink reaches outside its box: the margin a pipeline redraws around a change.
pub const INK_BLEED: u16 = 24;

/// The gallery's pages by name. `fit` and the `sized-*` views are test fixtures with no golden.
#[cfg(feature = "gallery")]
pub fn views() -> &'static [(&'static str, View)] {
    &[
        ("glyphs", View::Glyphs),
        ("tokens", View::Tokens),
        ("text", View::Text),
        ("icons", View::Icons),
        ("buttons", View::Buttons),
        ("checkbox", View::Checkbox),
        ("navigation", View::Navigation),
        ("dashboard", View::Dashboard),
    ]
}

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

    /// What each ASCII digit advances in the Display style, measured once.
    pub fn measure_clock_digits(&self) -> clock::Advances {
        let mut advances = [0.0; 10];
        for (digit, advance) in advances.iter_mut().enumerate() {
            *advance = self.display_width(&digit.to_string());
        }
        clock::Advances(advances)
    }
}

#[cfg(feature = "gallery")]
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
#[cfg(feature = "gallery")]
pub const TOUCH_SIZES: [u16; 4] = [63, 72, 81, 108];

/// The targets in each column of View::TouchSizes: five rows, then three squares.
#[cfg(feature = "gallery")]
pub const TARGETS_PER_COLUMN: usize = 8;

/// The box of target `i` of View::TouchSizes, as (x, y, w, h) in px. The column is
/// `i / TARGETS_PER_COLUMN`; within it, 0 to 4 are the rows top to bottom and 5 to 7 the squares
/// left to right. The arithmetic is gallery/touch.slint's, on the tokens' values (a margin of 32,
/// a gutter of 64, 16 between targets, 48 above the squares), and tests/slint/touch.rs checks it.
#[cfg(feature = "gallery")]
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

/// Makes the app. Panics unless `fonts::install()` ran on this thread before Slint started:
/// Slint would otherwise find and use the machine's fonts.
pub fn app() -> App {
    let mut ours: Vec<&str> = fonts::FILES.iter().map(|f| f.family).collect();
    ours.sort_unstable();
    ours.dedup();
    let known = fonts::families();
    assert!(
        known == ours,
        "call ui::fonts::install() on this thread before Slint starts: \
         Slint knows {} font families, not just ours",
        known.len()
    );
    let app = App::new().expect("Slint's platform is set");
    icons::install(&app);
    app.set_widgets(ModelRc::new(VecModel::from(dashboard::WIDGETS.to_vec())));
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
