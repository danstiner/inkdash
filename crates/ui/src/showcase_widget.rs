//! The picture on the screen: the showcase widget's, or the open recipe's photo. It is kept
//! once, as its rows, in the one buffer made at start: the link's thread inflates it there as
//! it is heard, the cache holds the same bytes, and they are painted over the lines Slint has
//! drawn. Slint keeps a picture at 3 bytes a pixel, six times this. The dashboard's picture
//! and a recipe's are never on the screen together, so the one that is wanted takes the buffer
//! and the other comes back from the cache.

use std::sync::{LazyLock, Mutex, MutexGuard};

use miniz_oxide::inflate::TINFLStatus;
use miniz_oxide::inflate::core::{DecompressorOxide, decompress, inflate_flags};
use protocol::overview::MIDDLE_3;
use protocol::{DashState, PICTURE_PIXELS_MAX, PictureId, RequestKind};
use render::{Grey, Painter};
use slint::ComponentHandle;

use crate::cooking_pages::Held;
use crate::{App, Painted, RecipePhoto, ShowcaseText, View, slots};

/// Before the rows: the picture's id, then its width and height, little-endian.
const HEADER: usize = 8;

/// A picture as it is drawn and cached: `HEADER`, then the rows as
/// [`protocol::Picture::pixels`] has them, not compressed. Anything else is no picture.
struct Picture {
    bytes: Vec<u8>,
}

static PICTURE: LazyLock<Mutex<Picture>> = LazyLock::new(|| {
    Mutex::new(Picture {
        bytes: Vec::with_capacity(HEADER + PICTURE_PIXELS_MAX),
    })
});

/// The inflater `fill` uses: 10 KiB of tables, kept from one picture to the next.
static INFLATER: LazyLock<Mutex<Box<DecompressorOxide>>> = LazyLock::new(Mutex::default);

fn picture() -> MutexGuard<'static, Picture> {
    PICTURE.lock().unwrap_or_else(|e| e.into_inner())
}

impl Picture {
    /// The picture held: its id, width and height.
    fn named(&self) -> Option<(PictureId, u16, u16)> {
        let head = self.bytes.first_chunk::<HEADER>()?;
        let id = u32::from_le_bytes([head[0], head[1], head[2], head[3]]);
        let width = u16::from_le_bytes([head[4], head[5]]);
        let height = u16::from_le_bytes([head[6], head[7]]);
        let whole = self.bytes.len() == HEADER + usize::from(width / 2) * usize::from(height);
        whole.then_some((PictureId(id), width, height))
    }

    /// Makes room for the rows of a picture, which `fill` writes and says whether it could.
    fn hold(
        &mut self,
        (id, width, height): (PictureId, u16, u16),
        fill: impl FnOnce(&mut [u8]) -> bool,
    ) {
        let len = usize::from(width / 2) * usize::from(height);
        self.bytes.clear();
        if len > PICTURE_PIXELS_MAX {
            return;
        }
        self.bytes.resize(HEADER + len, 0);
        if !fill(&mut self.bytes[HEADER..]) {
            self.bytes.clear();
            return;
        }
        self.bytes[..4].copy_from_slice(&id.0.to_le_bytes());
        self.bytes[4..6].copy_from_slice(&width.to_le_bytes());
        self.bytes[6..8].copy_from_slice(&height.to_le_bytes());
    }
}

/// Holds `picture` in place of the one held, inflated: for the thread that hears it. One that
/// does not inflate to its size leaves none held.
pub fn fill(heard: &protocol::Picture<'_>) {
    use inflate_flags::{TINFL_FLAG_PARSE_ZLIB_HEADER, TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF};
    let mut inflater = INFLATER.lock().unwrap_or_else(|e| e.into_inner());
    picture().hold((heard.id, heard.width, heard.height), |rows| {
        inflater.init();
        let flags = TINFL_FLAG_PARSE_ZLIB_HEADER | TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF;
        let (status, _, wrote) = decompress(&mut inflater, heard.pixels, rows, 0, flags);
        status == TINFLStatus::Done && wrote == rows.len()
    });
}

/// Holds a picture whose levels `level` gives by column and row: the sample's.
pub(crate) fn hold_drawn(
    id: PictureId,
    (width, height): (u16, u16),
    mut level: impl FnMut(u16, u16) -> u8,
) {
    picture().hold((id, width, height), |rows| {
        let places = (0..height).flat_map(|y| (0..width).step_by(2).map(move |x| (x, y)));
        for (pair, (x, y)) in rows.iter_mut().zip(places) {
            *pair = level(x, y) << 4 | level(x + 1, y);
        }
        true
    });
}

/// The picture held, for the caller to cache. The link's thread waits while this lives.
pub struct HeldPicture(MutexGuard<'static, Picture>);

pub fn held() -> HeldPicture {
    HeldPicture(picture())
}

impl HeldPicture {
    pub fn frame(&self) -> Option<Held<'_>> {
        self.0.named().map(|(id, ..)| Held {
            key: key(id),
            etag: id.0,
            frame: &self.0.bytes,
        })
    }
}

/// A picture's key in the cache, beside the pages' ([`crate::cooking::Page::key`]).
fn key(id: PictureId) -> u64 {
    1 << 32 | u64::from(id.0)
}

/// The greys Slint draws the picture's place in (widgets/showcase.slint). A pixel of another
/// grey has something over the place, a pop-up say, and is left. The faintest edge of a
/// letter over it is one of these too, and takes the picture's pixel: a speck at worst.
const PLACE: std::ops::RangeInclusive<u8> = 253..=254;

/// Paints the held picture over the lines of `app`'s dashboard or recipe page, where
/// `Shown::apply` last put it. The picture is held for the whole of a draw.
pub(crate) fn painter(app: &App) -> Painter {
    let app = app.as_weak();
    Box::new(move || {
        let app = app.upgrade()?;
        let painted = app.global::<ShowcaseText>().get_painted();
        let on = match painted.recipe {
            true => View::RecipePage,
            false => View::Dashboard,
        };
        if !painted.shown || app.get_view() != on {
            return None;
        }
        let picture = picture();
        let (_, width, height) = picture
            .named()
            .filter(|(id, ..)| id.0 as i32 == painted.id)?;
        // A recipe's photo is under the page's timers.
        let top = match painted.recipe {
            true => app.global::<RecipePhoto>().get_y(),
            false => painted.y,
        };
        let (left, top) = (usize::from(painted.x as u16), top as u16);
        Some(Box::new(move |y, x, greys| {
            let Some(row) = y.checked_sub(top).filter(|row| *row < height) else {
                return;
            };
            // The part of the line in the picture. Slint's lines and the picture's left are on
            // the panel's 4-px grid, so it is whole pairs.
            let x = usize::from(x);
            let (from, to) = (
                left.max(x),
                (left + usize::from(width)).min(x + greys.len()),
            );
            if from >= to {
                return;
            }
            let pairs = &picture.bytes[HEADER + usize::from(row) * usize::from(width / 2)..];
            // A pair at a time: a pixel at a time took 100 ms more for a cover, on the device.
            let (two, _) = greys[from - x..to - x].as_chunks_mut::<2>();
            for ([first, second], pair) in two.iter_mut().zip(&pairs[(from - left) / 2..]) {
                if PLACE.contains(&first.0) {
                    *first = Grey((pair >> 4) * 17);
                }
                if PLACE.contains(&second.0) {
                    *second = Grey((pair & 15) * 17);
                }
            }
        }))
    })
}

/// Where a picture is painted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// At the top left of a slot of the dashboard.
    Slot(usize),
    /// In the recipe page's side column, where the dashboard's third middle slot is.
    Recipe,
}

/// The picture `state`'s showcase names, and its slot.
pub fn showcase(state: Option<&DashState<'_>>) -> Option<(PictureId, Place)> {
    let (slot, showcase) = state.and_then(slots::showcase)?;
    Some((showcase.picture, Place::Slot(slot)))
}

/// Which picture the screen shows, and how it is come by.
#[derive(Default)]
pub struct Shown {
    /// The picture that is wanted and held, and its place.
    showing: Option<(PictureId, Place)>,
    /// The picture the cache was read for and, when it had none, how the add-on was asked.
    sought: Option<(PictureId, Asked)>,
    /// What the app was last told to paint.
    painted: Option<(PictureId, Place)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Asked {
    /// Not yet: another request was in the way.
    No,
    Waiting,
    /// It ended with no picture. A new state asks again, and so does wanting it again after
    /// another.
    Failed,
}

impl Shown {
    /// Makes the buffer and the inflater now, on this thread: the inflater's tables cross the
    /// stack on their way to the heap, and the stack of the link's thread is too small for them.
    pub fn new() -> Shown {
        LazyLock::force(&PICTURE);
        LazyLock::force(&INFLATER);
        Shown::default()
    }

    /// Looks for the picture that is `wanted`, [`showcase`]'s or the open recipe's photo: in
    /// the cache, which `load` reads by key into the buffer it is given, and then at the
    /// add-on, by `request`, which says whether it could be made. `posted` says the state is
    /// new. Returns whether the picture to paint is another.
    pub fn update(
        &mut self,
        wanted: Option<(PictureId, Place)>,
        posted: bool,
        load: impl FnOnce(u64, &mut Vec<u8>),
        request: &mut impl FnMut(RequestKind) -> bool,
    ) -> bool {
        let mut picture = picture();
        let held = |picture: &Picture| picture.named().map(|(id, ..)| id);
        if let Some((id, _)) = wanted.filter(|(id, _)| held(&picture) != Some(*id)) {
            let asked = match self.sought {
                Some((sought, asked)) if sought == id => asked,
                _ => {
                    load(key(id), &mut picture.bytes);
                    Asked::No
                }
            };
            let ask = held(&picture) != Some(id)
                && (asked == Asked::No || asked == Asked::Failed && posted);
            let asked = match ask.then(|| request(RequestKind::Picture { id })) {
                Some(true) => Asked::Waiting,
                Some(false) => Asked::No,
                None => asked,
            };
            self.sought = Some((id, asked));
        }
        self.showing = wanted.filter(|(id, _)| held(&picture) == Some(*id));
        self.showing != self.painted
    }

    /// The request of `kind` ended. Says whether the next `update` has something to do: a
    /// picture's request ended, or one waited for the request that did.
    pub fn ended(&mut self, kind: RequestKind) -> bool {
        let RequestKind::Picture { id } = kind else {
            return matches!(self.sought, Some((_, Asked::No)));
        };
        if picture().named().map(|(held, ..)| held) != Some(id) {
            self.sought = Some((id, Asked::Failed));
        }
        true
    }

    /// Tells the app which picture to paint and where, if it has not been told: none while
    /// the one that is wanted is not held.
    pub fn apply(&mut self, app: &App) {
        if self.painted == self.showing {
            return;
        }
        self.painted = self.showing;
        let held = picture().named();
        let painted = self
            .showing
            .zip(held)
            .map(|((id, place), (_, width, height))| {
                let at = match place {
                    Place::Slot(slot) => slots::rect(app, slot),
                    Place::Recipe => slots::rect(app, usize::from(MIDDLE_3.0)),
                };
                // The widget's picture is at its slot's right (widgets/showcase.slint).
                let aside = match place {
                    Place::Slot(_) => at.w.saturating_sub(width),
                    Place::Recipe => 0,
                };
                Painted {
                    shown: true,
                    id: id.0 as i32,
                    x: f32::from(at.x + aside),
                    y: f32::from(at.y),
                    width: f32::from(width),
                    height: f32::from(height),
                    recipe: place == Place::Recipe,
                }
            });
        let say = app.global::<ShowcaseText>();
        say.set_painted(painted.unwrap_or_default());
        say.set_repaint(!say.get_repaint());
    }
}
