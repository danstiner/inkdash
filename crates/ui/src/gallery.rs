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
}
