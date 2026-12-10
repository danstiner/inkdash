use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

use slint::platform::software_renderer::{
    LineBufferProvider, MinimalSoftwareWindow, PhysicalRegion, PremultipliedRgbaColor,
    RepaintBufferType, SoftwareRenderer, TargetPixel,
};
use slint::platform::{Platform, PointerEventButton, WindowAdapter, WindowEvent};
use slint::private_unstable_api::re_exports::LogicalRect;
use slint::{LogicalPosition, PhysicalSize, PlatformError};

use crate::{AreaList, Frame, Grey, Panel, Rect, Zones};

fn luma(r: u8, g: u8, b: u8) -> u8 {
    ((u32::from(r) * 77 + u32::from(g) * 150 + u32::from(b) * 29) >> 8) as u8
}

impl TargetPixel for Grey {
    fn blend(&mut self, c: PremultipliedRgbaColor) {
        let keep = u32::from(255 - c.alpha);
        // The colour is premultiplied, so its luma is too.
        self.0 = ((u32::from(self.0) * keep + 127) / 255) as u8 + luma(c.red, c.green, c.blue);
    }

    fn from_rgb(r: u8, g: u8, b: u8) -> Self {
        Grey(luma(r, g, b))
    }

    fn background() -> Self {
        Grey(255)
    }
}

thread_local! {
    /// The window the platform made last, for `Surface::new` to take.
    static LAST_WINDOW: RefCell<Option<Rc<MinimalSoftwareWindow>>> = const { RefCell::new(None) };
    /// Whether the next window keeps its last frame and redraws only what changed.
    static TRACKING: Cell<bool> = const { Cell::new(false) };
}

/// Whether the code running is Slint's: set around each call into it, and cleared around each
/// of our own callbacks it makes. One flag for the process, not one a thread: it is read and
/// written on every line drawn, and a thread-local costs far more than that on the device.
static IN_SLINT: AtomicBool = AtomicBool::new(false);

/// Whether the code running now is Slint's: how a test of what we allocate leaves Slint's
/// own allocations out. Only one thread may be drawing.
#[doc(hidden)]
pub fn in_slint() -> bool {
    IN_SLINT.load(Relaxed)
}

/// Runs `f` with the flag at `now`.
fn flagged<R>(now: bool, f: impl FnOnce() -> R) -> R {
    let was = IN_SLINT.load(Relaxed);
    IN_SLINT.store(now, Relaxed);
    let r = f();
    IN_SLINT.store(was, Relaxed);
    r
}

/// Runs `f`, which is Slint's code.
pub(crate) fn slint<R>(f: impl FnOnce() -> R) -> R {
    flagged(true, f)
}

/// Runs `f`, which is ours, called from Slint's code.
fn ours<R>(f: impl FnOnce() -> R) -> R {
    flagged(false, f)
}

struct InkPlatform {
    start: Instant,
}

impl Platform for InkPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        let buffer = if TRACKING.get() {
            RepaintBufferType::ReusedBuffer
        } else {
            RepaintBufferType::NewBuffer
        };
        let window = MinimalSoftwareWindow::new(buffer);
        LAST_WINDOW.with(|l| *l.borrow_mut() = Some(window.clone()));
        Ok(window)
    }

    fn duration_since_start(&self) -> Duration {
        self.start.elapsed()
    }
}

/// What a surface has done: calls into Slint's line renderer, those of them whose region
/// spans the screen (`whole`), lines Slint blended, and pixels reduced to levels.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Work {
    pub walks: usize,
    pub whole: usize,
    pub lines: usize,
    pub pixels: usize,
}

#[derive(Default)]
struct Counts {
    walks: Cell<usize>,
    whole: Cell<usize>,
    lines: Cell<usize>,
    pixels: Cell<usize>,
}

impl Counts {
    fn add(cell: &Cell<usize>, n: usize) {
        cell.set(cell.get() + n);
    }
}

/// The window of one Slint component, drawn into a panel's levels.
pub struct Surface {
    window: Rc<MinimalSoftwareWindow>,
    panel: Panel,
    tracking: bool,
    renders: Cell<usize>,
    counts: Counts,
    scratch: RefCell<Scratch>,
}

/// What a draw works in, made once with the surface: a line of greys, its levels, and the
/// areas Slint reports.
struct Scratch {
    line: Vec<Grey>,
    levels: Vec<u16>,
    regions: AreaList,
}

impl Surface {
    /// `make` creates one Slint component; its window becomes this surface's.
    pub fn new<T>(panel: Panel, make: impl FnOnce() -> T) -> (Surface, T) {
        Self::make(panel, false, make)
    }

    /// As `new`, but Slint redraws only what changed, in areas on the panel's grid.
    ///
    /// Nothing is drawn until `render_changed`; the first call after the component is shown
    /// gives the whole screen unless `settle` was called first.
    pub fn tracking<T>(panel: Panel, make: impl FnOnce() -> T) -> (Surface, T) {
        Self::make(panel, true, make)
    }

    fn make<T>(panel: Panel, tracking: bool, make: impl FnOnce() -> T) -> (Surface, T) {
        panel.check();
        // Slint's platform is per thread: set it the first time this thread gets here.
        // A second `set_platform` fails, which only means it is already set.
        let _ = slint::platform::set_platform(Box::new(InkPlatform {
            start: Instant::now(),
        }));
        LAST_WINDOW.with(|l| l.borrow_mut().take());
        TRACKING.set(tracking);
        let component = make();
        TRACKING.set(false);
        let window = LAST_WINDOW
            .with(|l| l.borrow_mut().take())
            .expect("the component made no window");
        window.set_size(PhysicalSize::new(
            u32::from(panel.width),
            u32::from(panel.height),
        ));
        let surface = Surface {
            window,
            panel,
            tracking,
            renders: Cell::new(0),
            counts: Counts::default(),
            scratch: RefCell::new(Scratch {
                line: vec![Grey(255); usize::from(panel.width)],
                levels: vec![Panel::flat(panel.levels - 1); usize::from(panel.width).div_ceil(4)],
                regions: AreaList::default(),
            }),
        };
        if tracking {
            surface.request();
            surface.drawing(|renderer| {
                renderer.set_dirty_region_alignment(panel.align_x, 1);
            });
        }
        (surface, component)
    }

    fn request(&self) {
        slint(|| self.window.request_redraw());
    }

    /// Calls `f` with the renderer if there is something to draw.
    fn drawing(&self, f: impl FnOnce(&SoftwareRenderer)) {
        slint(|| self.window.draw_if_needed(|renderer| ours(|| f(renderer))));
    }

    fn event(&self, event: WindowEvent) {
        slint(|| self.window.dispatch_event(event));
    }

    /// Takes the current look as drawn, without drawing it.
    pub fn settle(&self) {
        self.request();
        self.drawing(|renderer| {
            self.walk(renderer, Skip);
        });
    }

    /// What this surface has done so far.
    #[doc(hidden)]
    pub fn work(&self) -> Work {
        Work {
            walks: self.counts.walks.get(),
            whole: self.counts.whole.get(),
            lines: self.counts.lines.get(),
            pixels: self.counts.pixels.get(),
        }
    }

    /// A walk of the whole scene that blends nothing: what Slint spends before the first line.
    #[doc(hidden)]
    pub fn probe_walk(&self) {
        self.request();
        self.drawing(|renderer| {
            self.walk(renderer, Skip);
        });
    }

    /// A draw of the whole scene that blends every line and reduces none. `each` gets a
    /// line's row, the column of its first pixel, and its greys.
    #[doc(hidden)]
    pub fn probe_blend(&self, each: impl FnMut(usize, usize, &[Grey])) {
        self.request();
        self.drawing(|renderer| {
            let line = vec![Grey(255); usize::from(self.panel.width)];
            let counts = &self.counts;
            self.walk(renderer, BlendLines { counts, line, each });
        });
    }

    /// How many times `render` or `draw` has drawn.
    #[doc(hidden)]
    pub fn renders(&self) -> usize {
        self.renders.get()
    }

    /// The whole screen.
    pub fn render(&self, zones: &Zones) -> Frame {
        let mut frame = Frame::new(self.panel);
        self.draw(&[self.panel.screen()], zones, |x, y, levels| {
            let w = (levels.len() * 4) as u16;
            frame.span_mut(x, y, w).copy_from_slice(levels);
        });
        frame
    }

    /// Draws `areas`, which are on the grid and must not overlap: `row` gets the packed levels
    /// of each of their rows, with the screen px of the first. Only their lines are blended.
    ///
    /// Afterwards Slint has nothing left to redraw.
    pub fn draw(&self, areas: &[Rect], zones: &Zones, row: impl FnMut(u16, u16, &[u16])) {
        self.area_lines(areas, zones, row, |renderer| {
            if self.tracking {
                // Changing the type makes Slint forget what it drew, so the whole scene is
                // drawn, not just what changed; afterwards it knows the current look.
                // Slint then walks every line of the scene, whichever lines are blended.
                renderer.set_repaint_buffer_type(RepaintBufferType::NewBuffer);
                renderer.set_repaint_buffer_type(RepaintBufferType::ReusedBuffer);
            }
        });
    }

    /// `draw` on a tracking surface, where Slint prepares only what changed and the items
    /// within `reach` px of an area.
    pub fn draw_near(
        &self,
        areas: &[Rect],
        reach: u16,
        zones: &Zones,
        row: impl FnMut(u16, u16, &[u16]),
    ) {
        assert!(self.tracking, "only a tracking surface draws a part");
        for a in areas {
            let (x, y) = (a.x.saturating_sub(reach), a.y.saturating_sub(reach));
            let (w, h) = (a.right() + reach - x, a.bottom() + reach - y);
            self.mark_near(x, y, w, h);
        }
        self.area_lines(areas, zones, row, |_| {});
    }

    /// Marks a box of logical px dirty, so Slint redraws it, cut to the screen.
    ///
    /// Slint's private API, used only here: 1.19 has no public one. Recheck it on a Slint bump.
    fn mark_near(&self, x: u16, y: u16, w: u16, h: u16) {
        let near = LogicalRect::new(
            [f32::from(x), f32::from(y)].into(),
            [f32::from(w), f32::from(h)].into(),
        );
        slint(|| self.window.renderer().mark_dirty_region(near.into()));
    }

    fn area_lines(
        &self,
        areas: &[Rect],
        zones: &Zones,
        row: impl FnMut(u16, u16, &[u16]),
        before: impl FnOnce(&SoftwareRenderer),
    ) {
        self.renders.set(self.renders.get() + 1);
        self.request();
        self.drawing(|renderer| {
            slint(|| before(renderer));
            let mut scratch = self.scratch.borrow_mut();
            let Scratch { line, levels, .. } = &mut *scratch;
            let lines = AreaLines {
                counts: &self.counts,
                panel: self.panel,
                zones,
                areas,
                row,
                line,
                levels,
            };
            self.walk(renderer, lines);
        });
    }

    /// One counted call into Slint's line renderer. It is `whole` when the bounding box of its
    /// region is the screen, which need not mean every pixel was prepared.
    fn walk(
        &self,
        renderer: &SoftwareRenderer,
        lines: impl LineBufferProvider<TargetPixel = Grey>,
    ) -> PhysicalRegion {
        let region = slint(|| renderer.render_by_line(lines));
        Counts::add(&self.counts.walks, 1);
        let screen = PhysicalSize::new(u32::from(self.panel.width), u32::from(self.panel.height));
        if region.bounding_box_size() == screen {
            Counts::add(&self.counts.whole, 1);
        }
        region
    }

    /// The areas that changed since the last draw, on the grid, without drawing any pixel.
    pub fn changed_areas(&self) -> Vec<Rect> {
        let mut areas = AreaList::default();
        self.changed_areas_into(&mut areas);
        areas.as_slice().to_vec()
    }

    /// `changed_areas`, added to `areas`.
    pub fn changed_areas_into(&self, areas: &mut AreaList) {
        self.drawing(|renderer| {
            let region = self.walk(renderer, Skip);
            for area in rects(&region) {
                areas.push(area);
            }
        });
    }

    /// Draws what changed since the last draw, only the part within `clip`, on the grid, if
    /// there is one: `row` gets the packed levels of each row, with the screen px of the first.
    /// The areas drawn are in `regions`, cut to `clip`, and the smallest rect holding them is
    /// returned.
    pub fn render_changed(
        &self,
        zones: &Zones,
        clip: Option<Rect>,
        row: impl FnMut(u16, u16, &[u16]),
    ) -> Option<Rect> {
        let mut all = None;
        self.drawing(|renderer| {
            let mut scratch = self.scratch.borrow_mut();
            let Scratch {
                line,
                levels,
                regions,
            } = &mut *scratch;
            let lines = ChangedLines {
                counts: &self.counts,
                panel: self.panel,
                zones,
                row,
                line,
                levels,
                clip,
            };
            let region = self.walk(renderer, lines);
            regions.clear();
            for area in rects(&region) {
                if let Some(area) = clip.map_or(Some(area), |clip| area.overlap(&clip)) {
                    all = Some(all.map_or(area, |all: Rect| all.union(&area)));
                    regions.push(area);
                }
            }
        });
        all
    }

    /// Calls `f` with the areas the last `render_changed` drew.
    pub fn regions<R>(&self, f: impl FnOnce(&[Rect]) -> R) -> R {
        f(self.scratch.borrow().regions.as_slice())
    }

    /// A touch at screen px: down, up, away. Nothing is drawn between.
    pub fn tap(&self, x: u16, y: u16) {
        self.press(x, y);
        self.release(x, y);
    }

    /// Screen px; the pointer goes down and stays.
    pub fn press(&self, x: u16, y: u16) {
        self.event(WindowEvent::PointerPressed {
            position: position(x, y),
            button: PointerEventButton::Left,
        });
    }

    /// The pointer leaves while down: the press ends and nothing is clicked.
    pub fn cancel(&self) {
        self.event(WindowEvent::PointerExited);
    }

    /// The pointer goes up, then leaves.
    pub fn release(&self, x: u16, y: u16) {
        self.event(WindowEvent::PointerReleased {
            position: position(x, y),
            button: PointerEventButton::Left,
        });
        self.event(WindowEvent::PointerExited);
    }
}

/// The rects of `region`, which Slint lists in a `Vec` of its own: each step is Slint's.
fn rects(region: &PhysicalRegion) -> impl Iterator<Item = Rect> {
    let mut list = slint(|| region.iter());
    std::iter::from_fn(move || {
        let (pos, size) = slint(|| list.next())?;
        Some(Rect::new(
            pos.x as u16,
            pos.y as u16,
            size.width as u16,
            size.height as u16,
        ))
    })
}

fn position(x: u16, y: u16) -> LogicalPosition {
    LogicalPosition::new(f32::from(x), f32::from(y))
}

struct Skip;

impl LineBufferProvider for Skip {
    type TargetPixel = Grey;

    fn process_line(&mut self, _: usize, _: core::ops::Range<usize>, _: impl FnOnce(&mut [Grey])) {}
}

struct BlendLines<'a, F> {
    counts: &'a Counts,
    line: Vec<Grey>,
    each: F,
}

impl<F: FnMut(usize, usize, &[Grey])> LineBufferProvider for BlendLines<'_, F> {
    type TargetPixel = Grey;

    fn process_line(
        &mut self,
        y: usize,
        range: core::ops::Range<usize>,
        render_fn: impl FnOnce(&mut [Grey]),
    ) {
        Counts::add(&self.counts.lines, 1);
        let line = &mut self.line[range.clone()];
        line.fill(Grey(255));
        render_fn(line);
        (self.each)(y, range.start, line);
    }
}

struct AreaLines<'a, F> {
    counts: &'a Counts,
    panel: Panel,
    zones: &'a Zones<'a>,
    areas: &'a [Rect],
    row: F,
    line: &'a mut [Grey],
    /// One run's packed levels.
    levels: &'a mut [u16],
}

impl<F: FnMut(u16, u16, &[u16])> LineBufferProvider for AreaLines<'_, F> {
    type TargetPixel = Grey;

    fn process_line(
        &mut self,
        y: usize,
        range: core::ops::Range<usize>,
        render_fn: impl FnOnce(&mut [Grey]),
    ) {
        ours(|| {
            let y = y as u16;
            // The part of each area on this line and in `range`.
            let runs = |a: &Rect| {
                let run = range.start.max(usize::from(a.x))..range.end.min(usize::from(a.right()));
                (a.y <= y && y < a.bottom() && run.start < run.end).then_some(run)
            };
            if !self.areas.iter().any(|a| runs(a).is_some()) {
                return;
            }
            Counts::add(&self.counts.lines, 1);
            self.line[range.clone()].fill(Grey(255));
            slint(|| render_fn(&mut self.line[range.clone()]));
            for run in self.areas.iter().filter_map(runs) {
                Counts::add(&self.counts.pixels, run.len());
                // Areas and the lines Slint gives are on the grid, so a run is whole words. One
                // that was not would land up to 3 px to the side.
                assert!(run.start.is_multiple_of(4), "a run from {}", run.start);
                let levels = &mut self.levels[..run.len().div_ceil(4)];
                self.panel.reduce(
                    &self.line[run.clone()],
                    run.start as u16,
                    y,
                    self.zones,
                    levels,
                );
                (self.row)(run.start as u16, y, levels);
            }
        });
    }
}

struct ChangedLines<'a, F> {
    counts: &'a Counts,
    panel: Panel,
    zones: &'a Zones<'a>,
    row: F,
    line: &'a mut [Grey],
    levels: &'a mut [u16],
    /// Only this part is drawn.
    clip: Option<Rect>,
}

impl<F: FnMut(u16, u16, &[u16])> LineBufferProvider for ChangedLines<'_, F> {
    type TargetPixel = Grey;

    fn process_line(
        &mut self,
        y: usize,
        range: core::ops::Range<usize>,
        render_fn: impl FnOnce(&mut [Grey]),
    ) {
        ours(|| {
            // Slint's dirty areas are on the grid, so a line is whole words from its start.
            assert!(range.start.is_multiple_of(4), "a line from {}", range.start);
            let part = self.clip.map_or(range.clone(), |c| {
                let rows = c.y..c.bottom();
                let (from, to) = (range.start.max(c.x.into()), range.end.min(c.right().into()));
                if rows.contains(&(y as u16)) {
                    from..to
                } else {
                    0..0
                }
            });
            if part.is_empty() {
                return;
            }
            Counts::add(&self.counts.lines, 1);
            Counts::add(&self.counts.pixels, part.len());
            let line = &mut self.line[..range.len()];
            line.fill(Grey(255));
            slint(|| render_fn(line));
            let levels = &mut self.levels[..part.len().div_ceil(4)];
            let at = part.start - range.start;
            let (x, y) = (part.start as u16, y as u16);
            self.panel
                .reduce(&line[at..at + part.len()], x, y, self.zones, levels);
            (self.row)(x, y, levels);
        });
    }
}
