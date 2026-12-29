//! A picture with a few words under it, as the widget of a slot carries it.

use minicbor::bytes::ByteSlice;
use minicbor::{Decode, Encode};

use crate::list::record;

/// The most bytes in a showcase's title, and in its caption and its note.
pub const SHOWCASE_TITLE_MAX: usize = 96;
pub const SHOWCASE_CAPTION_MAX: usize = 64;

/// Names a picture. The add-on mints it, and a picture with an id never changes: a device
/// holds it or asks for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Encode, Decode)]
#[cbor(transparent)]
pub struct PictureId(#[n(0)] pub u32);

/// `[picture, width, height, title, caption, note]`. The add-on writes every word: the device
/// does not know what the picture is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Showcase<'a> {
    pub picture: PictureId,
    /// The picture's size in pixels, so the words are placed before it arrives.
    pub width: u16,
    pub height: u16,
    /// Under the picture; empty for none.
    pub title: &'a str,
    /// The next row, from the picture's left edge.
    pub caption: &'a str,
    /// The same row, ending at the picture's right edge.
    pub note: &'a str,
}

record!(
    Showcase,
    "showcase is short",
    [picture, width, height, title, caption, note],
    [title: SHOWCASE_TITLE_MAX, caption: SHOWCASE_CAPTION_MAX, note: SHOWCASE_CAPTION_MAX]
);

/// The most bytes of a picture's message.
pub const PICTURE_MESSAGE_MAX: usize = 192 * 1024;
/// The most bytes of a picture's rows, compressed as [`Picture::pixels`] has them or not as a
/// device keeps them: the message less its head. A picture that fills a middle slot of the
/// screen, 504 x 756, is 186 KiB of rows.
pub const PICTURE_PIXELS_MAX: usize = PICTURE_MESSAGE_MAX - 32;

/// A picture, ready to draw: `[id, width, height, pixels]`, sent only in answer to a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Picture<'a> {
    pub id: PictureId,
    /// In pixels: a width that is a multiple of 2, and neither 0.
    pub width: u16,
    pub height: u16,
    /// The rows from the top, zlib-compressed. Each pixel is a 4-bit level, 0 black to 15
    /// white, the first of a pair in its byte's high half. At most [`PICTURE_PIXELS_MAX`],
    /// as [`Picture::rows_len`] is.
    pub pixels: &'a ByteSlice,
}

impl Picture<'_> {
    /// The bytes of the rows once they are not compressed.
    pub fn rows_len(&self) -> usize {
        usize::from(self.width / 2) * usize::from(self.height)
    }

    fn sized(&self) -> Result<(), &'static str> {
        if self.width == 0 || !self.width.is_multiple_of(2) || self.height == 0 {
            return Err("picture has no size, or an odd width");
        }
        if self.pixels.len().max(self.rows_len()) > PICTURE_PIXELS_MAX {
            return Err("picture too large");
        }
        Ok(())
    }
}

record!(
    Picture,
    "picture is short",
    [id, width, height, pixels],
    [],
    sized
);
