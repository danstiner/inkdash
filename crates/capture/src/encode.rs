use crate::{Fnv, LONG, MAX_LITERAL, MAX_LONG, MAX_SHORT_RUN, MIN_LONG, MIN_RUN, RUN_BASE};

/// Codes bytes pushed in pieces of any length into pieces of at most a given size.
///
/// The caller lends the buffer a piece is built in; its length is the largest piece. Each
/// finished piece goes to the callback of the `push` or `finish` that completed it, which sends
/// it or copies it away before the buffer is reused.
///
/// A piece is filled with whole tokens; the next token that does not fit starts the next
/// piece. A run that continues across pushes is one run, kept as pending state between them. The
/// encoder holds no more than one literal span and one pending run beyond the piece buffer, and
/// allocates nothing.
///
/// A callback error stops the capture: the encoder's state is then unspecified, and it is
/// dropped.
pub struct Encoder<'a> {
    piece: &'a mut [u8],
    filled: usize,
    /// Bytes waiting for a literal token: runs shorter than `MIN_RUN`, closed.
    literal: [u8; MAX_LITERAL + MIN_RUN - 1],
    literal_len: usize,
    /// The run being extended: `run_len` copies of `run_byte`, none if 0.
    run_byte: u8,
    run_len: usize,
    /// The longest token this run may take once it is `MIN_RUN` long: set from the room left in
    /// the piece when it got there.
    run_cap: usize,
    bytes: usize,
    pieces: usize,
    hash: Fnv,
}

impl<'a> Encoder<'a> {
    /// An encoder building pieces in `piece`, at least `MIN_PIECE` bytes.
    pub fn new(piece: &'a mut [u8]) -> Self {
        assert!(piece.len() >= MIN_PIECE, "a piece needs {MIN_PIECE} bytes");
        Self {
            piece,
            filled: 0,
            literal: [0; MAX_LITERAL + MIN_RUN - 1],
            literal_len: 0,
            run_byte: 0,
            run_len: 0,
            run_cap: 0,
            bytes: 0,
            pieces: 0,
            hash: Fnv::new(),
        }
    }

    /// Codes `bytes`, which follow every byte pushed before them, handing each piece it
    /// finishes to `sink`.
    pub fn push<E>(
        &mut self,
        bytes: &[u8],
        mut sink: impl FnMut(&[u8]) -> Result<(), E>,
    ) -> Result<(), E> {
        self.hash.update(bytes);
        self.bytes += bytes.len();
        let mut rest = bytes;
        while let Some((&b, tail)) = rest.split_first() {
            if self.run_len > 0 && b == self.run_byte {
                let same = 1 + tail.iter().take_while(|&&x| x == b).count();
                // A run is taken up to where it becomes a run token, then up to its cap.
                let stop = if self.run_len < MIN_RUN {
                    MIN_RUN
                } else {
                    self.run_cap
                };
                let take = same.min(stop - self.run_len);
                self.run_len += take;
                rest = &rest[take..];
                self.run_grew(&mut sink)?;
            } else {
                self.close_run(&mut sink)?;
                (self.run_byte, self.run_len) = (b, 1);
                rest = tail;
            }
        }
        Ok(())
    }

    /// Codes what is pending, hands over the last piece, and returns the totals.
    pub fn finish<E>(mut self, mut sink: impl FnMut(&[u8]) -> Result<(), E>) -> Result<Totals, E> {
        self.close_run(&mut sink)?;
        self.flush_literal(&mut sink)?;
        self.send(&mut sink)?;
        Ok(Totals {
            bytes: self.bytes,
            pieces: self.pieces,
            hash: self.hash.value(),
        })
    }

    /// Called after the run grew: at `MIN_RUN` it is a run token, so the literal before it ends
    /// and its cap is set; at its cap it is written.
    fn run_grew<E>(&mut self, sink: &mut impl FnMut(&[u8]) -> Result<(), E>) -> Result<(), E> {
        if self.run_len == MIN_RUN && self.run_cap == 0 {
            self.flush_literal(sink)?;
            self.make_room(sink)?;
            self.run_cap = if self.piece.len() - self.filled >= 4 {
                MAX_LONG
            } else {
                MAX_SHORT_RUN
            };
        }
        if self.run_len == self.run_cap {
            self.close_run(sink)?;
        }
        Ok(())
    }

    /// Ends the pending run: a run token if it is long enough, else bytes for the literal.
    fn close_run<E>(&mut self, sink: &mut impl FnMut(&[u8]) -> Result<(), E>) -> Result<(), E> {
        let (b, n) = (self.run_byte, self.run_len);
        if n == 0 {
            return Ok(());
        }
        (self.run_len, self.run_cap) = (0, 0);
        if n >= MIN_RUN {
            self.make_room(sink)?;
            let out = &mut self.piece[self.filled..];
            self.filled += if n >= MIN_LONG {
                let m = (n - MIN_LONG) as u16;
                out[..4].copy_from_slice(&[LONG, b, m as u8, (m >> 8) as u8]);
                4
            } else {
                out[..2].copy_from_slice(&[(n + RUN_BASE) as u8, b]);
                2
            };
            return Ok(());
        }
        self.literal[self.literal_len..self.literal_len + n].fill(b);
        self.literal_len += n;
        // A literal span goes as soon as it fills what the piece has room for.
        loop {
            self.make_room(sink)?;
            let most = MAX_LITERAL.min(self.piece.len() - self.filled - 1);
            if self.literal_len < most {
                return Ok(());
            }
            self.write_literal(most);
        }
    }

    /// Writes all of the literal bytes held, as spans.
    fn flush_literal<E>(&mut self, sink: &mut impl FnMut(&[u8]) -> Result<(), E>) -> Result<(), E> {
        while self.literal_len > 0 {
            self.make_room(sink)?;
            let most = MAX_LITERAL.min(self.piece.len() - self.filled - 1);
            self.write_literal(most.min(self.literal_len));
        }
        Ok(())
    }

    /// Writes the first `n` literal bytes as one token, which fits.
    fn write_literal(&mut self, n: usize) {
        self.piece[self.filled] = (n - 1) as u8;
        self.piece[self.filled + 1..=self.filled + n].copy_from_slice(&self.literal[..n]);
        self.filled += n + 1;
        self.literal.copy_within(n..self.literal_len, 0);
        self.literal_len -= n;
    }

    /// Sends the piece if no token fits in what is left of it.
    fn make_room<E>(&mut self, sink: &mut impl FnMut(&[u8]) -> Result<(), E>) -> Result<(), E> {
        if self.piece.len() - self.filled < MIN_PIECE {
            self.send(sink)?;
        }
        Ok(())
    }

    /// Hands over the piece built so far, if any.
    fn send<E>(&mut self, sink: &mut impl FnMut(&[u8]) -> Result<(), E>) -> Result<(), E> {
        if self.filled > 0 {
            sink(&self.piece[..self.filled])?;
            self.pieces += 1;
            self.filled = 0;
        }
        Ok(())
    }
}

/// The smallest piece the encoder can make progress in.
pub const MIN_PIECE: usize = 2;

/// What an encoder has coded, for the end of a capture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Totals {
    /// Bytes pushed.
    pub bytes: usize,
    /// Pieces handed out.
    pub pieces: usize,
    /// The [`Fnv`] hash of the bytes pushed.
    pub hash: u32,
}
