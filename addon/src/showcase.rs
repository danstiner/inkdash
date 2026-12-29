//! What the showcase slot shows: a pick from a source, as the widget's words and its picture's
//! place. The source is Hardcover.

use protocol::{PictureId, Secret, Showcase};
use tokio::sync::watch;

use crate::hardcover::{self, Book};

/// The room a book's cover has in a middle slot, over one row of words.
const COVER_ROOM: (u16, u16) = (504, 756);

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
        Pick {
            picture: PictureId(crc32fast::hash(book.cover.as_bytes())),
            width: COVER_ROOM.0,
            height: COVER_ROOM.1,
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
            log::debug!("showcase: {:?}, cover {}", book.title, book.cover);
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
    fn a_book_is_its_stars_and_its_year() {
        let book = |half_stars, year| Book {
            title: "Dune".into(),
            cover: "https://example.org/dune.jpg".into(),
            half_stars,
            year,
        };
        let odd = Pick::of(&book(9, Some(2026)));
        assert_eq!(odd.caption, "\u{2605}\u{2605}\u{2605}\u{2605}\u{2bea}");
        assert_eq!((odd.title.as_str(), odd.note.as_str()), ("", "Read 2026"));
        let even = Pick::of(&book(4, None));
        assert_eq!(even.caption, "\u{2605}\u{2605}\u{2606}\u{2606}\u{2606}");
        assert_eq!(even.note, "");
    }
}
