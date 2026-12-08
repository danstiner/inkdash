pub mod fonts;
mod gallery;
pub mod icons;
mod text;

use std::cell::RefCell;
use std::rc::Rc;

use render::{ControlBox, Rect};
use slint::platform::WindowEvent;
use slint::{ComponentHandle, LogicalPosition, PhysicalSize};

pub use gallery::Gallery;
pub use text::printable;

slint::include_modules!();

use slint::{ComponentHandle, Model, ModelRc, VecModel};

/// How far, in px, any style's ink reaches outside its box: the margin a pipeline redraws around a change.
pub const INK_BLEED: u16 = 24;

/// The gallery's pages by name. `fit` and the `sized-*` views are test fixtures with no golden.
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
    &["grid"]
}

impl App {
    /// Shows the layout `name`; a name `layouts()` does not list shows the first.
    pub fn show_layout(&self, name: &str) {
        let known = layouts().contains(&name) || name == "test-columns";
        self.set_layout(if known { name } else { layouts()[0] }.into());
    }

    /// Shows View::TouchSizes with every target paper, and makes a tap on one flip it (replacing
    /// any `target-tapped` handler). A target flips on release, so release where the press was.
    pub fn show_touch_sizes(&self) {
        let sizes: Vec<f32> = TOUCH_SIZES.iter().map(|&s| s.into()).collect();
        self.set_touch_sizes(ModelRc::new(VecModel::from(sizes)));
        let lit = vec![false; TOUCH_SIZES.len() * TARGETS_PER_COLUMN];
        self.set_lit(ModelRc::new(VecModel::from(lit)));
        let weak = self.as_weak();
        self.on_target_tapped(move |i| {
            let Some(app) = weak.upgrade() else { return };
            let mut lit: Vec<bool> = app.get_lit().iter().collect();
            if let Some(on) = lit.get_mut(i as usize) {
                *on = !*on;
            }
            app.set_lit(ModelRc::new(VecModel::from(lit)));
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
/// left to right. The arithmetic is gallery/touch.slint's, on the tokens' values (a margin of 36,
/// a gutter of 72, 18 between targets, 54 above the squares), and tests/slint/touch.rs checks it.
pub fn target_rect(i: usize) -> (u16, u16, u16, u16) {
    let (column, k) = (i / TARGETS_PER_COLUMN, (i % TARGETS_PER_COLUMN) as u16);
    let size = TOUCH_SIZES[column];
    let x = 36 + 468 * column as u16;
    if k < 5 {
        (x, 108 + k * (size + 18), 396, size)
    } else {
        (x + (k - 5) * (size + 18), 234 + 5 * size, size, size)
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
    app
}

/// The controls that take a press now, in screen px, sorted top-down, then left.
///
/// A control inside a hidden element is still listed, so only a control itself is hidden.
pub fn controls(app: &App) -> Vec<ControlBox> {
    let found = Rc::new(RefCell::new(Vec::new()));
    let (list, screen) = (found.clone(), app.window().size());
    let controls = app.global::<Controls>();
    controls.on_report(move |drawn, tap| {
        // A press at x hits from the first whole px at or after the left edge.
        let tap = on_screen(tap, screen, f32::ceil);
        if tap.w > 0 && tap.h > 0 {
            let drawn = on_screen(drawn, screen, f32::floor);
            list.borrow_mut().push(ControlBox { drawn, tap });
        }
    });
    // Slint makes and drops what is under an `if` when it draws or takes a pointer event. This
    // one is off the screen: it reaches no control, and a held press stays held.
    app.window().dispatch_event(WindowEvent::PointerMoved {
        position: LogicalPosition::new(-1.0, -1.0),
    });
    // Each control's `changed epoch` handler is queued; Slint runs them here.
    controls.set_epoch(controls.get_epoch().wrapping_add(1));
    slint::platform::update_timers_and_animations();
    let mut found = found.take();
    found.sort_by_key(|c| (c.drawn.y, c.drawn.x));
    found
}

/// `area` in whole px, kept on the screen: its left and top edges go through `near`, its right
/// and bottom edges up.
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
