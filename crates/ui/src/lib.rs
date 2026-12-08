pub mod fonts;
mod gallery;
pub mod icons;
mod text;

pub use gallery::Gallery;
pub use text::printable;

slint::include_modules!();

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
