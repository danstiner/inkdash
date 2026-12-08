use render::{Direction, Event};

use crate::{App, View, views};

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
        app.set_view(self.view());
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
