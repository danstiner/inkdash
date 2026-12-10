//! The pressed looks of the controls on screen, in one store made at start and never grown.

use std::ops::Range;

use crate::{Panel, Rect};

/// The most looks held at once.
pub const MAX_LOOKS: usize = 16;

/// The store's words: 1,572,864 px, 768 KB at four bits a pixel.
pub const LOOK_WORDS: usize = 1_572_864 / 4;

impl Panel {
    /// The most px a look may cover: one eighth of the screen.
    pub fn look_px(&self) -> usize {
        usize::from(self.width) * usize::from(self.height) / 8
    }

    /// The words of a look's area, which is on the grid: what a release gathers into.
    pub fn look_words(&self) -> usize {
        self.look_px().div_ceil(4)
    }
}

/// A control's look: the `area` it covers on the grid, and its levels while pressed, packed as
/// `Frame`'s are. The look released is the kept frame's own pixels there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look<'a> {
    pub area: Rect,
    pub pressed: &'a [u16],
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

    /// A store of `LOOK_WORDS`, for the desktop and tests.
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

    pub fn get(&self, id: usize) -> Option<Look<'_>> {
        let (area, at) = self.held.get(id)?.as_ref()?;
        Some(Look {
            area: *area,
            pressed: &self.words[at.clone()],
        })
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
