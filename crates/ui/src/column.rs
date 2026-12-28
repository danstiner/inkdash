//! Where a column of items breaks into pages. No drawing.

/// One item to place in a column.
#[derive(Clone, Copy)]
pub(crate) struct Item {
    pub(crate) height: u32,
    /// A heading stays on the page of the item after it.
    pub(crate) heading: bool,
    /// A part that continues stays on the page of the step it continues.
    pub(crate) continues: bool,
}

impl Item {
    /// An item that breaks from its neighbours anywhere.
    pub(crate) fn plain(height: u32) -> Item {
        Item {
            height,
            heading: false,
            continues: false,
        }
    }
}

/// A column's breaks: which items each page holds. Items never split, and a column that fits
/// whole has one page and no pager.
#[derive(Debug)]
pub struct Column<const N: usize> {
    /// The first item of each page.
    starts: [u8; N],
    heights: [u16; N],
    pages: u8,
    len: u8,
}

impl<const N: usize> Column<N> {
    pub(crate) const fn new() -> Self {
        const { assert!(N <= u8::MAX as usize) };
        Column {
            starts: [0; N],
            heights: [0; N],
            pages: 1,
            len: 0,
        }
    }

    /// Breaks the items, with `gap` between neighbours on a page, in `room`: the height of a
    /// column that fits whole, and of one over its pager. Items past `N` are not paged.
    ///
    /// A break that would fall after a heading or before a continued part moves back to before
    /// that heading or that numbered step, unless the group is taller than a page. Then a
    /// heading still moves with the one item under it, if the two fit.
    ///
    /// An item taller than a page sits alone and the page cuts it. The wire's bounds on a
    /// step and an ingredient keep any but one of very wide letters under a page.
    pub(crate) fn fit(
        &mut self,
        items: impl Iterator<Item = Item>,
        gap: u32,
        (whole, paged): (u32, u32),
    ) {
        *self = Column::new();
        let mut heights = [0u16; N];
        // Whether the item may not start a page, and whether that is for a heading above it.
        let mut glued = [false; N];
        let mut headed = [false; N];
        let mut total: u32 = 0;
        for (i, item) in items.take(N).enumerate() {
            total = total
                .saturating_add(item.height)
                .saturating_add(if i > 0 { gap } else { 0 });
            heights[i] = item.height.min(u32::from(u16::MAX)) as u16;
            glued[i] = i > 0 && (headed[i] || item.continues);
            if i + 1 < N {
                headed[i + 1] = item.heading;
            }
            self.len = i as u8 + 1;
        }
        self.heights = heights;
        if total <= whole {
            return;
        }
        let len = usize::from(self.len);
        let height = |items: &[u16]| items.iter().map(|&h| u32::from(h) + gap).sum::<u32>() - gap;
        let mut start = 0;
        while start < len {
            let mut end = start + 1;
            while end < len && height(&heights[start..=end]) <= paged {
                end += 1;
            }
            if end < len {
                let mut back = end;
                while back > start && glued[back] {
                    back -= 1;
                }
                // The group that would move: from `back` to the last item glued after `end`.
                let mut last = end;
                while last + 1 < len && glued[last + 1] {
                    last += 1;
                }
                let fits = |to: usize| height(&heights[back..=to]) <= paged;
                if back > start && (fits(last) || headed[end] && fits(end)) {
                    end = back;
                }
                self.starts[usize::from(self.pages)] = end as u8;
                self.pages += 1;
            }
            start = end;
        }
    }

    /// How many pages: one for an empty column.
    pub fn pages(&self) -> usize {
        usize::from(self.pages)
    }

    /// The items on `page`, as indexes. A page past the last is empty.
    pub fn page(&self, page: usize) -> core::ops::Range<usize> {
        if page >= self.pages() {
            return 0..0;
        }
        let start = usize::from(self.starts[page]);
        let end = if page + 1 < self.pages() {
            usize::from(self.starts[page + 1])
        } else {
            usize::from(self.len)
        };
        start..end
    }
}

impl<const N: usize> Column<N> {
    /// The top and height of each item on `page`, with `gap` between neighbours.
    pub(crate) fn places(&self, page: usize, gap: u32) -> impl Iterator<Item = (u32, u32)> + '_ {
        self.heights[self.page(page)].iter().scan(0, move |y, &h| {
            let place = (*y, u32::from(h));
            *y += u32::from(h) + gap;
            Some(place)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The recipe page's room: whole, and over its pager.
    const WHOLE: u32 = 1132;
    const PAGED: u32 = 1004;

    fn fit(table: &[(u32, bool, bool)], gap: u32) -> Vec<core::ops::Range<usize>> {
        let mut c = Column::<8>::new();
        c.fit(
            table.iter().map(|&(height, heading, continues)| Item {
                height,
                heading,
                continues,
            }),
            gap,
            (WHOLE, PAGED),
        );
        pages(&c)
    }

    fn column(heights: &[u32], gap: u32) -> Column<64> {
        let mut c = Column::new();
        c.fit(
            heights.iter().copied().map(Item::plain),
            gap,
            (WHOLE, PAGED),
        );
        c
    }

    fn pages<const N: usize>(c: &Column<N>) -> Vec<core::ops::Range<usize>> {
        (0..c.pages()).map(|p| c.page(p)).collect()
    }

    #[test]
    fn fifteen_ingredient_rows_fit_whole_and_thirteen_with_a_pager() {
        let fifteen = column(&[72; 15], 0);
        assert_eq!((fifteen.pages(), fifteen.page(0)), (1, 0..15));
        let sixteen = column(&[72; 16], 0);
        assert_eq!(pages(&sixteen), [0..13, 13..16]);
    }

    #[test]
    fn a_page_takes_what_fits_with_the_gap_between_neighbours() {
        assert_eq!(pages(&column(&[500, 500, 4, 500, 500], 0)), [0..3, 3..5]);
        // 1004 = 500 + 4 + 500.
        assert_eq!(pages(&column(&[500, 500, 500], 4)), [0..2, 2..3]);
        assert_eq!(pages(&column(&[500, 500, 500], 5)), [0..1, 1..2, 2..3]);
        assert_eq!(column(&[600, 600], 0).page(2), 0..0);
    }

    #[test]
    fn an_item_as_tall_as_a_page_or_taller_sits_alone() {
        let c = column(&[100, PAGED, 100], 0);
        assert_eq!(pages(&c), [0..1, 1..2, 2..3]);
        let c = column(&[100, PAGED + 1, 100, 100], 24);
        assert_eq!(pages(&c), [0..1, 1..2, 2..4]);
        // A lone tall item is no pager.
        let one = column(&[WHOLE + 1], 0);
        assert_eq!((one.pages(), one.page(0)), (1, 0..1));
        let empty = column(&[], 0);
        assert_eq!((empty.pages(), empty.page(0)), (1, 0..0));
    }

    #[test]
    fn a_heading_stays_with_the_item_after_it() {
        let (half, heading) = ((500, false, false), (4, true, false));
        // The heading fits the first page, where it would be the last: it moves to the next.
        assert_eq!(fit(&[half, half, heading, half], 0), [0..2, 2..4]);
        // One with an item too tall to share a page with it is left where it fell.
        let (most, page) = ((900, false, false), (PAGED, false, false));
        assert_eq!(fit(&[most, heading, page], 0), [0..2, 2..3]);
        // One whose step has a part that fills a page moves with the step alone.
        let (step, part) = ((100, false, false), (901, false, true));
        assert_eq!(
            fit(&[(950, false, false), heading, step, part], 0),
            [0..1, 1..3, 3..4]
        );
    }

    #[test]
    fn a_continued_part_stays_with_its_numbered_step() {
        // The step and its two parts: the break moves before the step, not between its parts.
        let (half, step, part) = ((500, false, false), (300, false, false), (300, false, true));
        assert_eq!(fit(&[half, step, part, part], 0), [0..1, 1..4]);
        // Parts taller than a page with their step are left to break where they fall.
        let (small, step) = ((100, false, false), (PAGED / 2, false, false));
        let part = (PAGED / 2 + 1, false, true);
        assert_eq!(fit(&[small, step, part, part], 0), [0..2, 2..3, 3..4]);
    }
}
