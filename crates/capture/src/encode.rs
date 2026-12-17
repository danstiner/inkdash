use crate::{Fnv, LONG, MAX_LITERAL, MAX_LONG, MAX_SHORT_RUN, MIN_LONG, MIN_RUN, RUN_BASE, Source};

/// The smallest piece the encoder can make progress in.
pub const MIN_PIECE: usize = 2;

/// Codes a source into pieces, one at a time.
///
/// A piece is filled with whole tokens; the next token that does not fit starts the next
/// piece. The encoder keeps only a position, a count of pieces and the hash so far.
pub struct Encoder<'a, S: Source + ?Sized> {
    source: &'a S,
    pos: usize,
    pieces: usize,
    hash: Fnv,
}

impl<'a, S: Source + ?Sized> Encoder<'a, S> {
    pub fn new(source: &'a S) -> Self {
        Self {
            source,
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

    /// How many bytes from `at` equal the one there, at most `most`.
    fn run(&self, at: usize, most: usize) -> usize {
        let (end, b) = (
            self.source.len().min(at.saturating_add(most)),
            self.source.at(at),
        );
        (at + 1..end)
            .take_while(|&i| self.source.at(i) == b)
            .count()
            + 1
    }

    /// Writes one token at the position, into `out` of at least two bytes; returns its size.
    fn token(&mut self, out: &mut [u8]) -> usize {
        let b = self.source.at(self.pos);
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
        let mut n = 1;
        while n < most && !self.starts_run(self.pos + n) {
            n += 1;
        }
        out[0] = (n - 1) as u8;
        for (i, slot) in out[1..=n].iter_mut().enumerate() {
            *slot = self.source.at(self.pos + i);
            self.hash.update(&[*slot]);
        }
        self.pos += n;
        n + 1
    }

    /// Whether a run of `MIN_RUN` equal bytes begins at `at`.
    fn starts_run(&self, at: usize) -> bool {
        at + MIN_RUN <= self.source.len() && self.run(at, MIN_RUN) == MIN_RUN
    }
}
