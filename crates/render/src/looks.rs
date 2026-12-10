//! The pressed looks of the controls on screen, in one store made at start and never grown.

use std::ops::Range;

use crate::Rect;

/// The most looks held at once.
pub const MAX_LOOKS: usize = 16;

/// The store's words: 1,572,864 px, 786,432 bytes at four bits a pixel.
pub const LOOK_WORDS: usize = 1_572_864 / 4;

/// A control's look: the `area` it covers on the grid, and its levels while pressed, packed as
/// `Frame`'s are. Released, the control shows the kept frame's own pixels there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Look {
    pub area: Rect,
    pub pressed: Vec<u16>,
}

/// Up to `MAX_LOOKS` looks in one fixed run of words, each at the start of a gap.
#[derive(Default)]
pub struct LookStore {
    words: Vec<u16>,
    held: [Option<(Rect, Range<usize>)>; MAX_LOOKS],
}

impl LookStore {
    /// A store of `words`, which it never grows.
    pub fn new(words: Vec<u16>) -> Self {
        Self {
            words,
            held: Default::default(),
        }
    }

    /// A store of `LOOK_WORDS`.
    pub fn plain() -> Self {
        Self::new(vec![0; LOOK_WORDS])
    }

    /// The words it holds, as it was made.
    pub fn capacity(&self) -> usize {
        self.words.len()
    }

    pub fn clear(&mut self) {
        self.held = Default::default();
    }

    /// A look's area and pressed levels.
    pub fn get(&self, id: usize) -> Option<(Rect, &[u16])> {
        let (area, at) = self.held.get(id)?.as_ref()?;
        Some((*area, &self.words[at.clone()]))
    }

    pub fn free(&mut self, id: usize) {
        self.held[id] = None;
    }

    /// The looks held.
    pub fn len(&self) -> usize {
        self.held.iter().flatten().count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The longest run of words no look holds.
    fn gap(&self) -> Range<usize> {
        let mut runs = [(0, 0); MAX_LOOKS];
        let mut n = 0;
        for (_, at) in self.held.iter().flatten() {
            runs[n] = (at.start, at.end);
            n += 1;
        }
        runs[..n].sort_unstable();
        let (mut best, mut from) = (0..0, 0);
        for &(start, end) in runs[..n].iter().chain([&(self.words.len(), 0)]) {
            if start - from > best.len() {
                best = from..start;
            }
            from = from.max(end);
        }
        best
    }

    /// Holds a look made by `fill`, which writes the pressed levels at the start of the longest
    /// free run of words and returns the area they cover. The look's id, or `None` when
    /// `MAX_LOOKS` are held, or `fill` has no look or one that needs more than the run.
    pub fn make(&mut self, fill: impl FnOnce(&mut [u16]) -> Option<Rect>) -> Option<usize> {
        let id = self.held.iter().position(Option::is_none)?;
        let gap = self.gap();
        let out = &mut self.words[gap.clone()];
        let area = fill(out)?;
        let len = area.words() * usize::from(area.h);
        (len <= gap.len()).then(|| {
            self.held[id] = Some((area, gap.start..gap.start + len));
            id
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A look of `words` words: a row of `words * 4` px.
    fn row(words: u16) -> impl FnOnce(&mut [u16]) -> Option<Rect> {
        move |out| {
            // As a real look does, it makes none where the words it was given are too few.
            out.get_mut(..usize::from(words))?.fill(7);
            Some(Rect::new(0, 0, words * 4, 1))
        }
    }

    #[test]
    fn a_freed_look_gives_its_room_back() {
        let mut store = LookStore::new(vec![0; 10]);
        let a = store.make(row(6)).unwrap();
        assert_eq!(store.make(row(6)), None);
        store.free(a);
        assert_eq!(store.make(row(6)), Some(a));
        assert_eq!((store.len(), store.capacity()), (1, 10));
    }

    #[test]
    fn a_kept_look_in_the_middle_splits_the_free_space() {
        let mut store = LookStore::new(vec![0; 10]);
        let (a, b, c) = (
            store.make(row(3)).unwrap(),
            store.make(row(3)).unwrap(),
            store.make(row(3)).unwrap(),
        );
        store.free(a);
        store.free(c);
        // Free: words 0..3 and 6..10, with b between. Five words in all, but no run of five.
        assert_eq!(store.make(row(5)), None);
        let d = store.make(row(4)).unwrap();
        let (area, levels) = store.get(d).unwrap();
        assert_eq!((area.w, levels.len()), (16, 4));
        assert_eq!(store.get(b).unwrap().1, &[7, 7, 7]);
        assert_eq!(store.make(row(3)), Some(c));
    }

    #[test]
    fn a_look_that_is_too_big_is_refused() {
        let mut store = LookStore::new(vec![0; 4]);
        assert_eq!(store.make(row(5)), None);
        // One that says it covers more than it was given room for, too.
        assert_eq!(store.make(|_| Some(Rect::new(0, 0, 40, 1))), None);
        assert!(store.is_empty());
        assert_eq!(store.make(row(4)), Some(0));
    }
}
