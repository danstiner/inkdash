//! Screen capture: the frame the renderer keeps of what the glass shows, encoded a row at a
//! time and handed to the link a piece at a time.
//!
//! [`pair`] makes the two ends. The [`Camera`] is the UI thread's: it owns nothing of the frame,
//! and at a loop pass where the panel has settled it looks at the kept frame, codes it with
//! the `capture` crate and puts each part on a one-part shelf (`link::shelf`), waiting until the
//! link thread has taken it before making the next. The link thread's end is a
//! `link::CaptureFeed` over the shelf's taker. The device never holds an encoded frame.
//!
//! Every buffer is made in [`pair`] and none grows, so a capture allocates nothing.
//!
//! The capture is a debugging aid, in the builds until the features are complete.

use std::time::{Duration, Instant};

use link::{CaptureFeed, Maker, Started, Stop, Taker};
use protocol::{PIECE_MAX, Part};
use render::{Frame, Panel};

use crate::io::Waker;

/// How long the UI waits for the link to take a part before it gives the capture up. Longer
/// than any pass of the link's loop, so only a link that is not running stops it.
const TAKEN_WITHIN: Duration = Duration::from_secs(10);

/// Makes the UI thread's end and the link's feed for a screen of `panel`'s size. A request
/// wakes the UI thread through `waker`.
pub fn pair(
    waker: Waker,
    panel: &Panel,
) -> (Camera, CaptureFeed<Taker<impl Fn() + Send + 'static>>) {
    let (maker, taker) = link::shelf(move || waker.wake());
    let camera = Camera {
        maker,
        piece: vec![0; PIECE_MAX],
        row: vec![0; panel.screen().words() * 2],
    };
    (camera, CaptureFeed::new(taker))
}

/// The UI thread's end: codes the kept frame when the add-on has asked for it.
pub struct Camera {
    maker: Maker,
    /// The buffer the encoder builds a piece in.
    piece: Vec<u8>,
    /// One row of the frame's bytes, in screen order.
    row: Vec<u8>,
}

impl Camera {
    /// Sends the kept frame `shown`, if the add-on has asked for it and none is being sent. It
    /// returns once the capture has ended, which waits on the link a part at a time: call it
    /// only while the panel is settled.
    pub fn serve(&mut self, shown: &Frame) {
        let Some(started) = self.maker.begin() else {
            return;
        };
        let began = Instant::now();
        let ended = self.send(started, shown);
        match ended {
            Ok(Sent { pieces, bytes }) => log::info!(
                "capture: sent {pieces} pieces, {bytes} bytes in {} ms",
                began.elapsed().as_millis()
            ),
            Err(Ended::Unfit(reason)) => {
                log::info!("capture: failed: {reason}");
                let _ = self.maker.put(started, Part::Failed(reason), TAKEN_WITHIN);
            }
            Err(Ended::Stopped(Stop::TimedOut)) => {
                log::info!("capture: failed: the link took no part in time");
            }
            Err(Ended::Stopped(Stop::Abandoned)) => log::debug!("capture: abandoned"),
        }
    }

    /// Puts the parts of the frame on the shelf: its size, the pieces, then the totals.
    fn send(&mut self, started: Started, shown: &Frame) -> Result<Sent, Ended> {
        let panel = shown.panel;
        let row_words = panel.screen().words();
        if row_words * 2 != self.row.len()
            || shown.levels.len() != row_words * usize::from(panel.height)
        {
            return Err(Ended::Unfit("the frame does not fit"));
        }
        let put = |part| self.maker.put(started, part, TAKEN_WITHIN);
        let bytes = u32::from(panel.width) * u32::from(panel.height) / 2;
        put(Part::Begin {
            width: panel.width,
            height: panel.height,
            bytes,
        })?;
        let totals = capture::encode_rows(
            &shown.levels,
            row_words,
            panel.mirror_x,
            &mut self.piece,
            &mut self.row,
            |piece| {
                let part = Part::Piece(piece);
                self.maker.put(started, part, TAKEN_WITHIN)
            },
        )?;
        let (pieces, bytes) = (totals.pieces as u32, totals.bytes as u32);
        put(Part::End {
            pieces,
            bytes,
            hash: totals.hash,
        })?;
        Ok(Sent { pieces, bytes })
    }
}

/// What a finished capture sent.
struct Sent {
    pieces: u32,
    bytes: u32,
}

/// Why a capture did not finish.
enum Ended {
    /// The frame is not what the camera was made for; the link is told why.
    Unfit(&'static str),
    /// The shelf stopped it.
    Stopped(Stop),
}

impl From<Stop> for Ended {
    fn from(stop: Stop) -> Self {
        Ended::Stopped(stop)
    }
}

const _: () = {
    // The camera is moved to the UI thread, the feed to the link thread.
    const fn send<T: Send>() {}
    send::<Camera>();
};
