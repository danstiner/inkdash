//! What the showcase slot shows: a pick from a source, as the widget's words and its picture's
//! size. The source is Hardcover.

use protocol::{PictureId, Secret, Showcase};
use tokio::sync::watch;

use crate::hardcover::{self, Book};

/// The room a book's cover has in a middle slot, over one row of words.
const COVER_ROOM: (u32, u32) = (504, 756);

/// A showcase widget's body, owned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pick {
    pub picture: PictureId,
    pub width: u16,
    pub height: u16,
    pub title: String,
    pub caption: String,
    pub note: String,
}

impl Pick {
    pub fn widget(&self) -> Showcase<'_> {
        Showcase {
            picture: self.picture,
            width: self.width,
            height: self.height,
            title: &self.title,
            caption: &self.caption,
            note: &self.note,
        }
    }

    /// A book: its rating as stars, and the year it was read when Hardcover has one. The cover
    /// says the title.
    fn of(book: &Book) -> Pick {
        let (width, height) = fitted(book.size, COVER_ROOM);
        // The same cover at another size is another picture.
        let mut id = crc32fast::Hasher::new();
        id.update(book.cover.as_bytes());
        id.update(&[width.to_le_bytes(), height.to_le_bytes()].concat());
        Pick {
            picture: PictureId(id.finalize()),
            width,
            height,
            title: String::new(),
            caption: stars(book.half_stars),
            // TODO: the word in the device's language, once a second one has books.
            note: book
                .year
                .map(|year| format!("Read {year}"))
                .unwrap_or_default(),
        }
    }
}

/// Five stars for a rating in half stars: black ones, a half one for an odd rating, white ones.
fn stars(half_stars: u8) -> String {
    let half_stars = usize::from(half_stars.min(10));
    let (black, half) = (half_stars / 2, half_stars % 2);
    "\u{2605}".repeat(black) + &"\u{2bea}".repeat(half) + &"\u{2606}".repeat(5 - black - half)
}

/// The largest size of `size`'s shape inside `room`, down to multiples of 4 as the panel's
/// columns are; all of `room` when the size is not known.
fn fitted(size: Option<(u32, u32)>, room: (u32, u32)) -> (u16, u16) {
    let (width, height) = match size {
        Some((w, h)) if w > 0 && h > 0 => {
            let (w, h) = (u64::from(w), u64::from(h));
            let (room_w, room_h) = (u64::from(room.0), u64::from(room.1));
            if w * room_h > h * room_w {
                (room_w, (h * room_w / w).max(4))
            } else {
                ((w * room_h / h).max(4), room_h)
            }
        }
        _ => (u64::from(room.0), u64::from(room.1)),
    };
    ((width / 4 * 4) as u16, (height / 4 * 4) as u16)
}

/// Picks a book at start and gives it out. A source that fails leaves the slot empty.
pub async fn follow(token: Secret, out: watch::Sender<Option<Pick>>) {
    let picked = tokio::task::spawn_blocking(move || match hardcover::books(&token) {
        Ok(books) if books.is_empty() => {
            log::warn!("showcase: Hardcover has no rated book with a cover");
            None
        }
        Ok(books) => {
            let book = &books[hardcover::any(books.len())];
            log::info!(
                "showcase: one of {} books, {} half stars, read in {:?}",
                books.len(),
                book.half_stars,
                book.year
            );
            log::debug!(
                "showcase: {:?}, cover {} of {:?}",
                book.title,
                book.cover,
                book.size
            );
            Some(Pick::of(book))
        }
        Err(why) => {
            log::warn!("showcase: no books from Hardcover: {why}");
            None
        }
    });
    out.send_replace(picked.await.ok().flatten());
    // The sender stays: the shaping ends when a source's sender is gone.
    std::future::pending().await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_book_is_its_stars_its_year_and_a_cover_that_fits() {
        let book = |half_stars, year, size| Book {
            title: "Dune".into(),
            cover: "https://example.org/dune.jpg".into(),
            size,
            half_stars,
            year,
        };
        let tall = Pick::of(&book(9, Some(2026), Some((330, 500))));
        assert_eq!((tall.width, tall.height), (496, 756));
        assert_eq!(tall.caption, "\u{2605}\u{2605}\u{2605}\u{2605}\u{2bea}");
        assert_eq!((tall.title.as_str(), tall.note.as_str()), ("", "Read 2026"));
        let wide = Pick::of(&book(4, None, Some((600, 600))));
        assert_eq!((wide.width, wide.height), (504, 504));
        assert_eq!(wide.caption, "\u{2605}\u{2605}\u{2606}\u{2606}\u{2606}");
        assert_eq!(wide.note, "");
        // A cover of no known size takes the room, and another size is another picture.
        let unknown = Pick::of(&book(4, None, None));
        assert_eq!((unknown.width, unknown.height), (504, 756));
        assert_ne!(unknown.picture, wide.picture);
    }
}
