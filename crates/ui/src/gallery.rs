use std::rc::Rc;

use render::{Direction, Event};
use slint::{ModelRc, VecModel};

use crate::dashboard::{SAMPLE_MINUTE, Sample};
use crate::{App, View};

/// The gallery's pages by name. `fit` and the `sized-*` views are test fixtures with no golden.
pub fn views() -> &'static [(&'static str, View)] {
    &[
        ("controls", View::Controls),
        ("type", View::Type),
        ("dashboard", View::Dashboard),
        ("cooking", View::Cooking),
        ("picker", View::Picker),
        ("recipe", View::Recipe),
    ]
}

/// Shows `view` on `app`. The dashboard shows the sample home, as its golden does, so the
/// bench and the hashes draw its widgets too. The sample is built for this call, and only for
/// the dashboard; the picker's sample is kept for the thread.
pub fn show(app: &App, view: View) {
    if view == View::Dashboard {
        show_with(app, view, &mut Sample::new(app));
    } else {
        set_view(app, view);
    }
}

/// Shows `view` on `app` like `show`, with the dashboard's sample given: one built for `app`
/// by the caller, which measures and allocates nothing more on each turn.
pub fn show_with(app: &App, view: View, sample: &mut Sample) {
    set_view(app, view);
    if view == View::Dashboard {
        sample.show(app, SAMPLE_MINUTE);
    }
}

/// Sets the view, and the sample words of the cooking frame and the picker.
fn set_view(app: &App, view: View) {
    if matches!(view, View::Cooking | View::Picker | View::Recipe) {
        crate::cooking_frame::show_sample(app);
    }
    if view == View::Picker {
        crate::picker_page::show_sample(app);
    }
    if view == View::Recipe {
        crate::recipe_page::show_sample(app);
    }
    app.set_view(view);
}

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
