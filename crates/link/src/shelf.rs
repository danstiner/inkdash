//! The shelf between the thread that makes a capture and the link thread that sends it.
//!
//! It holds one part at a time. The maker puts a part on the shelf and waits until the link has
//! taken it, so the maker never runs ahead and nothing queues. A capture the link abandons, or
//! one the link does not take from within the maker's timeout, ends the maker's wait.
//!
//! [`shelf`] makes the two ends. The [`Taker`] is the link's [`Captures`] source; the [`Maker`]
//! is the other thread's. Both buffers are made once, there and in the taker.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use protocol::{PIECE_MAX, Part, REASON_MAX};

use crate::Captures;

/// What the link says when a capture goes wrong on the shelf.
const TIMED_OUT: &str = "capture timed out";

/// Makes the shelf. `wake` is called, on the link thread, when the add-on has asked for a
/// capture: it should make the maker's thread look.
pub fn shelf<W: Fn()>(wake: W) -> (Maker, Taker<W>) {
    let shared = Arc::new(Shared {
        state: Mutex::new(State {
            capture: 0,
            asked: false,
            held: Held::Nothing,
            bytes: vec![0; PIECE_MAX],
        }),
        taken: Condvar::new(),
    });
    (
        Maker {
            shared: shared.clone(),
        },
        Taker {
            shared,
            wake,
            copy: vec![0; PIECE_MAX],
            held: Held::Nothing,
        },
    )
}

struct Shared {
    state: Mutex<State>,
    /// Signalled when the link takes the held part, or the capture ends.
    taken: Condvar,
}

struct State {
    /// Counts the captures asked for and abandoned, so a maker knows its own has ended.
    capture: u32,
    /// A request the maker has not yet begun on.
    asked: bool,
    held: Held,
    /// The bytes of a held piece or failure.
    bytes: Vec<u8>,
}

/// The part on the shelf, without the bytes it may carry.
#[derive(Clone, Copy)]
enum Held {
    Nothing,
    Begin {
        width: u16,
        height: u16,
        bytes: u32,
    },
    /// A piece of this many bytes.
    Piece(usize),
    End {
        pieces: u32,
        bytes: u32,
        hash: u32,
    },
    /// A failure whose reason is this many bytes.
    Failed(usize),
}

impl Held {
    fn of(part: Part<'_>, store: &mut [u8]) -> Held {
        match part {
            Part::Begin {
                width,
                height,
                bytes,
            } => Held::Begin {
                width,
                height,
                bytes,
            },
            Part::Piece(piece) => {
                store[..piece.len()].copy_from_slice(piece);
                Held::Piece(piece.len())
            }
            Part::End {
                pieces,
                bytes,
                hash,
            } => Held::End {
                pieces,
                bytes,
                hash,
            },
            Part::Failed(reason) => Self::failed(reason, store),
        }
    }

    fn failed(reason: &str, store: &mut [u8]) -> Held {
        store[..reason.len()].copy_from_slice(reason.as_bytes());
        Held::Failed(reason.len())
    }
}

/// The capture a maker has taken up, which it puts parts on the shelf for.
#[derive(Clone, Copy, Debug)]
pub struct Started(u32);

/// Why a part did not reach the link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// The connection ended, or another capture was asked for: the capture is over.
    Abandoned,
    /// The link did not take the part in time. The shelf now holds a failure for it to send.
    TimedOut,
}

/// The maker's end of the shelf.
pub struct Maker {
    shared: Arc<Shared>,
}

impl Maker {
    /// Takes up the capture the add-on asked for, if one waits.
    pub fn begin(&self) -> Option<Started> {
        let mut state = lock(&self.shared);
        let asked = std::mem::take(&mut state.asked);
        asked.then_some(Started(state.capture))
    }

    /// Puts `part` on the shelf and waits up to `timeout` for the link to take it.
    ///
    /// A piece is at most [`PIECE_MAX`] bytes and a failure's reason at most [`REASON_MAX`]; more
    /// is the caller's bug and panics.
    pub fn put(&self, started: Started, part: Part<'_>, timeout: Duration) -> Result<(), Stop> {
        let mut guard = lock(&self.shared);
        if guard.capture != started.0 {
            return Err(Stop::Abandoned);
        }
        match part {
            Part::Piece(piece) => assert!(piece.len() <= PIECE_MAX, "a piece is too long"),
            Part::Failed(reason) => assert!(reason.len() <= REASON_MAX, "a reason is too long"),
            _ => {}
        }
        let state = &mut *guard;
        state.held = Held::of(part, &mut state.bytes);
        let (mut state, wait) = self
            .shared
            .taken
            .wait_timeout_while(guard, timeout, |s| {
                s.capture == started.0 && !matches!(s.held, Held::Nothing)
            })
            .unwrap_or_else(PoisonError::into_inner);
        if state.capture != started.0 {
            return Err(Stop::Abandoned);
        }
        if wait.timed_out() {
            let state = &mut *state;
            state.held = Held::failed(TIMED_OUT, &mut state.bytes);
            return Err(Stop::TimedOut);
        }
        Ok(())
    }
}

/// The link's end of the shelf: its source of capture parts.
pub struct Taker<W> {
    shared: Arc<Shared>,
    wake: W,
    /// The part taken, which `next` lends out until it is called again.
    copy: Vec<u8>,
    held: Held,
}

impl<W: Fn()> Captures for Taker<W> {
    fn request(&mut self, _: u32) {
        let mut state = lock(&self.shared);
        state.capture = state.capture.wrapping_add(1);
        state.asked = true;
        state.held = Held::Nothing;
        drop(state);
        self.shared.taken.notify_all();
        (self.wake)();
    }

    fn next(&mut self) -> Option<Part<'_>> {
        let mut state = lock(&self.shared);
        self.held = std::mem::replace(&mut state.held, Held::Nothing);
        if let Held::Piece(n) | Held::Failed(n) = self.held {
            self.copy[..n].copy_from_slice(&state.bytes[..n]);
        }
        drop(state);
        if !matches!(self.held, Held::Nothing) {
            self.shared.taken.notify_all();
        }
        Some(match self.held {
            Held::Nothing => return None,
            Held::Begin {
                width,
                height,
                bytes,
            } => Part::Begin {
                width,
                height,
                bytes,
            },
            Held::Piece(n) => Part::Piece(&self.copy[..n]),
            Held::End {
                pieces,
                bytes,
                hash,
            } => Part::End {
                pieces,
                bytes,
                hash,
            },
            // The reason was a `&str` when it went on the shelf, or is the shelf's own.
            Held::Failed(n) => Part::Failed(str::from_utf8(&self.copy[..n]).unwrap_or(TIMED_OUT)),
        })
    }

    fn abandon(&mut self) {
        let mut state = lock(&self.shared);
        state.capture = state.capture.wrapping_add(1);
        state.asked = false;
        state.held = Held::Nothing;
        drop(state);
        self.shared.taken.notify_all();
    }
}

fn lock(shared: &Shared) -> MutexGuard<'_, State> {
    shared.state.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
