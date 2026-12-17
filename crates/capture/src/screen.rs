/// Bytes read by position: what the encoder codes.
pub trait Source {
    fn len(&self) -> usize;

    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The byte at `i`, which is below `len`.
    fn at(&self, i: usize) -> u8;
}

impl Source for [u8] {
    fn len(&self) -> usize {
        <[u8]>::len(self)
    }

    fn at(&self, i: usize) -> u8 {
        self[i]
    }
}

/// A frame's words, as a load packs them, read as rows in screen order: left to right, two
/// pixels a byte, the left one in the high nibble.
///
/// A word holds four pixels. On a mirrored panel its high nibble is the leftmost of them and a
/// row's words run right to left; otherwise its low nibble is the leftmost and they run left
/// to right.
#[derive(Clone, Copy, Debug)]
pub struct Screen<'a> {
    words: &'a [u16],
    row_words: usize,
    mirror_x: bool,
}

impl<'a> Screen<'a> {
    /// The words of rows `width` px wide. `None` unless `width` is a nonzero multiple of 4 and
    /// the words are whole rows.
    pub fn new(words: &'a [u16], width: u16, mirror_x: bool) -> Option<Self> {
        let row_words = usize::from(width / 4);
        let whole = width != 0 && width.is_multiple_of(4) && words.len().is_multiple_of(row_words);
        whole.then_some(Self {
            words,
            row_words,
            mirror_x,
        })
    }

    /// Bytes in a row.
    pub fn row_bytes(&self) -> usize {
        self.row_words * 2
    }

    /// Writes row `y`'s bytes into `out`, which is `row_bytes` long.
    pub fn row(&self, y: usize, out: &mut [u8]) {
        let from = y * self.row_bytes();
        for (i, byte) in out.iter_mut().enumerate() {
            *byte = self.at(from + i);
        }
    }
}

impl Source for Screen<'_> {
    fn len(&self) -> usize {
        self.words.len() * 2
    }

    fn at(&self, i: usize) -> u8 {
        let (row, within) = (i / self.row_bytes(), i % self.row_bytes());
        let (word, second) = (within / 2, within % 2 == 1);
        let word = if self.mirror_x {
            self.row_words - 1 - word
        } else {
            word
        };
        let w = self.words[row * self.row_words + word];
        // The pair of pixels as a byte, the left one high.
        let pair = match (self.mirror_x, second) {
            (true, false) => w >> 8,
            (true, true) => w,
            (false, false) => w << 4 & 0xF0 | w >> 4 & 0x0F,
            (false, true) => w >> 4 & 0xF0 | w >> 12,
        };
        pair as u8
    }
}
