use crate::{Fnv, LONG, MAX_LITERAL, MAX_LONG, MAX_SHORT_RUN, MIN_LONG, MIN_RUN, RUN_BASE, Source};

/// The smallest piece the encoder can make progress in.
pub const MIN_PIECE: usize = 2;

/// Source bytes the encoder holds at a time.
const WINDOW: usize = 512;

/// Bytes a token looks at from its start: a longest literal span and the run test past it.
const LOOK: usize = MAX_LITERAL + MIN_RUN;

/// Codes a source into pieces, one at a time.
///
/// A piece is filled with whole tokens; the next token that does not fit starts the next
/// piece. The encoder keeps a position, a count of pieces, the hash so far and a small window
/// of the source's bytes, which it reads a window at a time rather than a byte at a time.
pub struct Encoder<'a, S: Source + ?Sized> {
    source: &'a S,
    window: [u8; WINDOW],
    /// The source position of `window[0]`, and how many bytes of it are valid.
    window_at: usize,
    window_len: usize,
    pos: usize,
    pieces: usize,
    hash: Fnv,
}

impl<'a, S: Source + ?Sized> Encoder<'a, S> {
    pub fn new(source: &'a S) -> Self {
        Self {
            source,
            window: [0; WINDOW],
            window_at: 0,
            window_len: 0,
            pos: 0,
            pieces: 0,
            hash: Fnv::new(),
        }
    }

    /// Writes the next piece into `out`, which holds at least `MIN_PIECE` bytes, and returns
    /// its length; 0 once the source is done.
    pub fn next_piece(&mut self, out: &mut [u8]) -> usize {
        assert!(out.len() >= MIN_PIECE, "a piece needs {MIN_PIECE} bytes");
        let mut w = 0;
        while self.pos < self.source.len() {
            let room = out.len() - w;
            if room < MIN_PIECE {
                break;
            }
            w += self.token(&mut out[w..]);
        }
        self.pieces += usize::from(w > 0);
        w
    }

    /// Whether every byte is coded.
    pub fn done(&self) -> bool {
        self.pos >= self.source.len()
    }

    /// Pieces made so far.
    pub fn pieces(&self) -> usize {
        self.pieces
    }

    /// Source bytes coded so far.
    pub fn coded(&self) -> usize {
        self.pos
    }

    /// The hash of the source bytes coded so far.
    pub fn hash(&self) -> u32 {
        self.hash.value()
    }

    /// Makes the window hold the source bytes from `i`, which is below the source's length: at
    /// least `LOOK` of them unless the source ends first. They are `window[at..window_len]`,
    /// `at` being the offset returned.
    fn ahead(&mut self, i: usize) -> usize {
        let end = self.window_at + self.window_len;
        let held = (self.window_at..end).contains(&i);
        if !(held && (end - i >= LOOK || end == self.source.len())) {
            self.window_at = i;
            self.window_len = self.source.fill(i, &mut self.window);
        }
        i - self.window_at
    }

    /// How many bytes from `at` equal the one there, at most `most`.
    fn run(&mut self, at: usize, most: usize) -> usize {
        let end = self.source.len().min(at.saturating_add(most));
        let off = self.ahead(at);
        let b = self.window[off];
        let mut i = at + 1;
        while i < end {
            let off = self.ahead(i);
            let seen = &self.window[off..self.window_len];
            let seen = &seen[..seen.len().min(end - i)];
            let same = seen.iter().take_while(|&&x| x == b).count();
            i += same;
            if same < seen.len() {
                break;
            }
        }
        i - at
    }

    /// Writes one token at the position, into `out` of at least two bytes; returns its size.
    fn token(&mut self, out: &mut [u8]) -> usize {
        let off = self.ahead(self.pos);
        let b = self.window[off];
        let most = if out.len() >= 4 {
            MAX_LONG
        } else {
            MAX_SHORT_RUN
        };
        let run = self.run(self.pos, most);
        if run >= MIN_RUN {
            self.hash.repeat(b, run);
            self.pos += run;
            return if run >= MIN_LONG {
                let m = (run - MIN_LONG) as u16;
                out[..4].copy_from_slice(&[LONG, b, m as u8, (m >> 8) as u8]);
                4
            } else {
                out[..2].copy_from_slice(&[(run + RUN_BASE) as u8, b]);
                2
            };
        }
        // A literal span, up to where a run of three begins.
        let most = MAX_LITERAL
            .min(out.len() - 1)
            .min(self.source.len() - self.pos);
        let off = self.ahead(self.pos);
        let span = &self.window[off..self.window_len];
        let mut n = 1;
        while n < most && !starts_run(&span[n..]) {
            n += 1;
        }
        out[0] = (n - 1) as u8;
        out[1..=n].copy_from_slice(&span[..n]);
        self.hash.update(&span[..n]);
        self.pos += n;
        n + 1
    }
}

/// Whether `bytes` begins with a run of `MIN_RUN` equal bytes.
fn starts_run(bytes: &[u8]) -> bool {
    matches!(bytes, [a, b, c, ..] if a == b && b == c)
}
