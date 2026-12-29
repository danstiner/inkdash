//! What the showcase slot shows: a pick from a source, as the widget's words and its picture
//! made ready. The source is Hardcover.

use std::sync::Arc;
use std::time::Duration;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use protocol::{Picture, PictureId, Secret, Showcase, ToDevice};
use tokio::sync::watch;

use crate::hardcover::{self, Book};
use crate::https;
use crate::picture::{self, Prepared};

/// The room a book's cover has in a middle slot, over one row of words.
const COVER_ROOM: (u16, u16) = (504, 756);
/// The most bytes of a cover as its source sends it, and how long it may take.
const COVER_MAX: u64 = 16 * 1024 * 1024;
const COVER_WITHIN: Duration = Duration::from_secs(30);
/// The books tried before the slot is left empty: a cover can be missing or unreadable.
const TRIES: usize = 3;
/// How long after a pick that failed the next is made.
const RETRY: Duration = Duration::from_secs(60 * 60);

/// A showcase widget's words and its picture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pick {
    pub title: String,
    pub caption: String,
    pub note: String,
    pub picture: Arc<Prepared>,
}

impl Pick {
    /// A hash of the picture and its size: another picture is another id.
    pub fn id(&self) -> PictureId {
        let mut hash = crc32fast::Hasher::new();
        hash.update(&self.picture.width.to_le_bytes());
        hash.update(&self.picture.height.to_le_bytes());
        hash.update(&self.picture.pixels);
        PictureId(hash.finalize())
    }

    pub fn widget(&self) -> Showcase<'_> {
        Showcase {
            picture: self.id(),
            width: self.picture.width,
            height: self.picture.height,
            title: &self.title,
            caption: &self.caption,
            note: &self.note,
        }
    }

    /// The picture's message, for the device that asks for it.
    pub fn message(&self) -> Vec<u8> {
        protocol::encode(&ToDevice::Picture(Picture {
            id: self.id(),
            width: self.picture.width,
            height: self.picture.height,
            pixels: self.picture.pixels.as_slice().into(),
        }))
    }

    /// A book: its rating as stars, and the year it was read when Hardcover has one. The cover
    /// says the title.
    fn of(book: &Book, cover: Prepared) -> Pick {
        Pick {
            title: String::new(),
            caption: stars(book.half_stars),
            // TODO: the word in the device's language, once a second one has books.
            note: book
                .year
                .map(|year| format!("Read {year}"))
                .unwrap_or_default(),
            picture: Arc::new(cover),
        }
    }
}

/// Five stars for a rating in half stars: black ones, a half one for an odd rating, white ones.
fn stars(half_stars: u8) -> String {
    let half_stars = usize::from(half_stars.min(10));
    let (black, half) = (half_stars / 2, half_stars % 2);
    "\u{2605}".repeat(black) + &"\u{2bea}".repeat(half) + &"\u{2606}".repeat(5 - black - half)
}

/// A book of the token's user, at random, with its cover made ready. Blocks.
pub fn pick(token: &Secret) -> Option<Pick> {
    let books = hardcover::books(token)
        .inspect_err(|why| log::warn!("showcase: no books from Hardcover: {why}"))
        .ok()?;
    if books.is_empty() {
        log::warn!("showcase: Hardcover has no rated book with a cover");
    }
    for _ in 0..TRIES.min(books.len()) {
        let book = &books[hardcover::any(books.len())];
        log::debug!("showcase: {:?}, cover {}", book.title, book.cover);
        let fetched = https::fetch(&https::Request {
            url: &book.cover,
            bearer: None,
            json: None,
            range: None,
            limit: COVER_MAX,
            timeout: COVER_WITHIN,
        });
        let cover = fetched
            .map_err(|e| e.to_string())
            .and_then(|bytes| picture::prepare(&bytes, COVER_ROOM));
        match cover {
            Ok(cover) => {
                log::info!(
                    "showcase: one of {} books, {} half stars, read in {:?}, cover {} x {} in {} bytes",
                    books.len(),
                    book.half_stars,
                    book.year,
                    cover.width,
                    cover.height,
                    cover.pixels.len()
                );
                return Some(Pick::of(book, cover));
            }
            Err(why) => log::warn!("showcase: a book's cover is left out: {why}"),
        }
    }
    None
}

/// Gives out what `pick`, which may block, picks: at start, and then at each local midnight,
/// when the screen changes anyway. A pick that fails leaves the one before it and is made again
/// in an hour; with none before it the slot is empty.
pub async fn follow(
    pick: impl Fn() -> Option<Pick> + Send + Sync + 'static,
    mut zone: watch::Receiver<TimeZone>,
    now: impl Fn() -> Timestamp,
    out: watch::Sender<Option<Pick>>,
) -> ! {
    let pick = Arc::new(pick);
    loop {
        let picking = Arc::clone(&pick);
        let picked = tokio::task::spawn_blocking(move || picking()).await;
        let picked = picked
            .ok()
            .flatten()
            .map(|pick| out.send_replace(Some(pick)));
        // The home's zone is learnt after the start: the midnight is found again when it is.
        loop {
            let wait = match picked {
                Some(_) => crate::home::wait(&zone.borrow_and_update(), now()),
                None => RETRY,
            };
            tokio::select! {
                () = tokio::time::sleep(wait) => break,
                Ok(()) = zone.changed() => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_book_is_its_stars_and_its_year_and_another_cover_is_another_picture() {
        let book = |half_stars, year| Book {
            title: "Dune".into(),
            cover: "https://example.org/dune.jpg".into(),
            half_stars,
            year,
        };
        let cover = |pixels: &[u8]| Prepared {
            width: 504,
            height: 756,
            pixels: pixels.to_vec(),
        };
        let read = Pick::of(&book(9, Some(2026)), cover(&[1]));
        assert_eq!(read.caption, "\u{2605}\u{2605}\u{2605}\u{2605}\u{2bea}");
        assert_eq!((read.title.as_str(), read.note.as_str()), ("", "Read 2026"));
        let undated = Pick::of(&book(4, None), cover(&[2]));
        assert_eq!(undated.caption, "\u{2605}\u{2605}\u{2606}\u{2606}\u{2606}");
        assert_eq!(undated.note, "");
        assert_ne!(read.id(), undated.id());
        assert_eq!(read.widget().picture, read.id());
    }

    #[tokio::test(start_paused = true)]
    async fn a_pick_is_made_at_start_and_each_midnight_and_one_that_fails_keeps_the_last() {
        use std::sync::atomic::{AtomicU8, Ordering::Relaxed};
        let cover = |pixel| Pick {
            title: String::new(),
            caption: String::new(),
            note: String::new(),
            picture: Arc::new(Prepared {
                width: 4,
                height: 4,
                pixels: vec![pixel],
            }),
        };
        // The second pick fails.
        let picks = AtomicU8::new(0);
        let pick = move || match picks.fetch_add(1, Relaxed) {
            1 => None,
            n => Some(cover(n)),
        };
        let (_zone, zone) = watch::channel(TimeZone::UTC);
        let started: Timestamp = "2026-12-28T20:00:00Z".parse().unwrap();
        let start = tokio::time::Instant::now();
        let now = move || started + start.elapsed();
        let (out, mut picked) = watch::channel(None);
        tokio::spawn(follow(pick, zone, now, out));
        let mut next = async || {
            picked.changed().await.unwrap();
            let pixel = picked.borrow().as_ref().unwrap().picture.pixels[0];
            (pixel, start.elapsed().as_secs() / 3600)
        };
        assert_eq!(next().await, (0, 0));
        // Midnight is 4 hours on; the pick then fails, and the next is an hour later.
        assert_eq!(next().await, (2, 5));
        assert_eq!(next().await, (3, 28));
    }
}
