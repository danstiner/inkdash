//! The dev build's pages: the design gallery's, then the touch-sizes page. `pages/dashboard.rs`
//! has the same interface.

use std::time::Duration;

use crate::device::Device;
use crate::io::Io;
use crate::live::Bulk;
use render::{Direction, Event, Runner};
use ui::gallery::{Gallery, TARGETS_PER_COLUMN, TOUCH_SIZES, target_rect};

/// One of the gallery's pages, or the touch-sizes page after the last of them.
#[derive(Clone, Copy, PartialEq)]
pub enum Page {
    Gallery(Gallery),
    TouchSizes,
}

impl Page {
    pub fn first() -> Page {
        Page::Gallery(Gallery::default())
    }

    pub fn name(self) -> &'static str {
        match self {
            Page::Gallery(g) => g.name(),
            Page::TouchSizes => "touch-sizes",
        }
    }

    fn next(&mut self) {
        *self = match *self {
            Page::Gallery(mut g) => {
                g.next();
                if g == Gallery::default() {
                    Page::TouchSizes
                } else {
                    Page::Gallery(g)
                }
            }
            Page::TouchSizes => Page::Gallery(Gallery::default()),
        };
    }

    fn previous(&mut self) {
        *self = match *self {
            Page::Gallery(mut g) if g != Gallery::default() => {
                g.previous();
                Page::Gallery(g)
            }
            Page::Gallery(_) => Page::TouchSizes,
            Page::TouchSizes => {
                let mut g = Gallery::default();
                g.previous();
                Page::Gallery(g)
            }
        };
    }

    /// Turns the page for two fingers or a swipe, as `Gallery::turn` does, with the
    /// touch-sizes page after the gallery's last. Returns whether it did.
    pub fn turn(&mut self, event: Event) -> bool {
        match event {
            Event::TwoFingers | Event::Swipe(Direction::Left) => self.next(),
            Event::Swipe(Direction::Right) => self.previous(),
            _ => return false,
        }
        true
    }

    pub fn apply(self, app: &ui::App) {
        match self {
            Page::Gallery(g) => g.apply(app),
            Page::TouchSizes => app.show_touch_sizes(),
        }
    }
}

/// Runs when the app is made: a tap on a button is logged by its name.
pub fn started(app: &ui::App) {
    app.on_tapped(|name| log::info!("tap hit button {name}"));
}

/// Runs for each event the runner hands over, before the page turns for it: a tap on the
/// touch-sizes page is logged by the target it hit.
pub fn event(page: Page, event: Event) {
    if let (Event::Tap((x, y)), Page::TouchSizes) = (event, page) {
        log_tap(x, y);
    }
}

/// Runs after the page turned and was drawn: the touch-sizes page says how to use it.
pub fn turned(page: Page) {
    if page == Page::TouchSizes {
        log::info!(
            "touch-sizes: columns {:?} px, each with rows 1-5 then squares 1-3; \
             press and release at one point; swipe or two fingers to leave",
            TOUCH_SIZES
        );
    }
}

/// Logs what a tap at (x, y) hit on the touch-sizes page, or how far it missed.
fn log_tap(x: u16, y: u16) {
    let count = TOUCH_SIZES.len() * TARGETS_PER_COLUMN;
    let mut nearest = (u32::MAX, 0);
    for i in 0..count {
        let (tx, ty, w, h) = target_rect(i);
        let dx = i32::from(tx.saturating_sub(x).max(x.saturating_sub(tx + w - 1)));
        let dy = i32::from(ty.saturating_sub(y).max(y.saturating_sub(ty + h - 1)));
        let d2 = (dx * dx + dy * dy) as u32;
        if d2 < nearest.0 {
            nearest = (d2, i);
        }
    }
    let i = nearest.1;
    let size = TOUCH_SIZES[i / TARGETS_PER_COLUMN];
    let k = i % TARGETS_PER_COLUMN;
    let (kind, n) = if k < 5 {
        ("row", k + 1)
    } else {
        ("square", k - 4)
    };
    if nearest.0 == 0 {
        log::info!("tap ({x}, {y}): {size} {kind} {n}");
    } else {
        let d = f64::from(nearest.0).sqrt().round();
        log::info!("tap ({x}, {y}): nothing, {d} px from {size} {kind} {n}");
    }
}

/// The gallery has no add-on: nothing posts and no time shows.
pub struct Live {
    /// Where the link's bulk messages are drained to, so the mailbox never reports a loss.
    bulk: Bulk,
}

impl Live {
    pub fn new(_: &mut Runner<ui::App, Device>) -> Live {
        Live { bulk: Bulk::new() }
    }

    /// Takes what the link posted and answers to nothing: the gallery has no cooking pages.
    pub fn poll(&mut self, _: &mut Runner<ui::App, Device>, io: &Io) {
        io.take_bulk(&mut self.bulk);
        while io.next_acted().is_some() {}
    }

    /// There are no pages to leave idle.
    pub fn touched(&mut self) {}

    /// There is no cache to write.
    pub fn write_step(&mut self) -> bool {
        false
    }

    /// How long the loop may wait with nothing to do.
    pub fn wait(&self) -> Duration {
        Duration::from_secs(1)
    }
}
