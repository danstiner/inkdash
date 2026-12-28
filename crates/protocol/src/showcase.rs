//! A picture with a few words under it, as the widget of a slot carries it.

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
