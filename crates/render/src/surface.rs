use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use slint::platform::software_renderer::{
    LineBufferProvider, MinimalSoftwareWindow, PhysicalRegion, PremultipliedRgbaColor,
    RepaintBufferType, SoftwareRenderer, TargetPixel,
};
use slint::platform::{Platform, PointerEventButton, WindowAdapter, WindowEvent};
use slint::private_unstable_api::re_exports::LogicalRect;
use slint::{LogicalPosition, PhysicalSize, PlatformError};

use crate::{Frame, Grey, Panel, Rect, Zones};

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
    /// The painter `paint_with` left for the surface being made.
    static NEXT_PAINTER: RefCell<Option<Painter>> = const { RefCell::new(None) };
}

/// Gives the surface being made its painter: for the `make` of `Surface::new`, which has the
/// component and not yet its surface.
pub fn paint_with(painter: Painter) {
    NEXT_PAINTER.set(Some(painter));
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

/// Called once a draw, for what darkens that draw's lines, if anything does. What it checks, it
/// checks here: a check a line cost every page 6 ms a draw, on the device.
pub type Painter = Box<dyn FnMut() -> Option<LinePainter>>;

/// Darkens a blended line before it is reduced to levels: called as `paint(y, x, greys)`, where
/// `greys` are the line's pixels from column `x`. It may only lower a grey, so that its order
/// against Slint's own ink does not matter.
pub type LinePainter = Box<dyn FnMut(u16, u16, &mut [Grey])>;

/// The window of one Slint component, drawn into a panel's levels.
pub struct Surface {
    window: Rc<MinimalSoftwareWindow>,
    panel: Panel,
    tracking: bool,
    renders: Cell<usize>,
    counts: Counts,
    painter: RefCell<Option<Painter>>,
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
        NEXT_PAINTER.take();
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
            painter: RefCell::new(NEXT_PAINTER.take()),
        };
        if tracking {
            surface.window.request_redraw();
            surface.window.draw_if_needed(|renderer| {
                renderer.set_dirty_region_alignment(panel.align_x, 1);
            });
        }
        (surface, component)
    }

    /// Has every draw from now on call `painter`. Slint does not know what it paints: the caller
    /// marks what changes there.
    pub fn set_painter(&self, painter: Option<Painter>) {
        self.painter.replace(painter);
    }

    /// Takes the current look as drawn, without drawing it.
    pub fn settle(&self) {
        self.window.request_redraw();
        self.window.draw_if_needed(|renderer| {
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
        self.window.request_redraw();
        self.window.draw_if_needed(|renderer| {
            self.walk(renderer, Skip);
        });
    }

    /// A draw of the whole scene that blends every line and reduces none. `each` gets a
    /// line's row, the column of its first pixel, and its greys.
    #[doc(hidden)]
    pub fn probe_blend(&self, each: impl FnMut(usize, usize, &[Grey])) {
        self.window.request_redraw();
        self.window.draw_if_needed(|renderer| {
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
        self.window.renderer().mark_dirty_region(near.into());
    }

    fn area_lines(
        &self,
        areas: &[Rect],
        zones: &Zones,
        row: impl FnMut(u16, u16, &[u16]),
        before: impl FnOnce(&SoftwareRenderer),
    ) {
        self.renders.set(self.renders.get() + 1);
        let width = usize::from(self.panel.width);
        self.window.request_redraw();
        self.window.draw_if_needed(|renderer| {
            before(renderer);
            let lines = AreaLines {
                counts: &self.counts,
                painter: self
                    .painter
                    .borrow_mut()
                    .as_mut()
                    .and_then(|painter| painter()),
                panel: self.panel,
                zones,
                areas,
                row,
                line: vec![Grey(255); width],
                levels: vec![Panel::flat(self.panel.levels - 1); width.div_ceil(4)],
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
        let region = {
            let _profile = profile::enter(profile::Part::Walk);
            renderer.render_by_line(lines)
        };
        Counts::add(&self.counts.walks, 1);
        let screen = PhysicalSize::new(u32::from(self.panel.width), u32::from(self.panel.height));
        if region.bounding_box_size() == screen {
            Counts::add(&self.counts.whole, 1);
        }
        region
    }

    /// The areas that changed since the last draw, on the grid, without drawing any pixel.
    pub fn changed_areas(&self) -> Vec<Rect> {
        let mut region = None;
        self.window.draw_if_needed(|renderer| {
            region = Some(self.walk(renderer, Skip));
        });
        region.map_or_else(Vec::new, |region| {
            region
                .iter()
                .map(|(pos, size)| {
                    Rect::new(
                        pos.x as u16,
                        pos.y as u16,
                        size.width as u16,
                        size.height as u16,
                    )
                })
                .collect()
        })
    }

    /// Draws what changed since the last draw: each area on the grid, with its packed levels.
    pub fn render_changed(&self, zones: &Zones) -> Vec<(Rect, Vec<u16>)> {
        self.render_clipped(zones, None)
    }

    /// `render_changed`, drawing only the part within `clip`, on the grid.
    pub fn render_clipped(&self, zones: &Zones, clip: Option<Rect>) -> Vec<(Rect, Vec<u16>)> {
        // The rows as drawn, end to end, with where each one is.
        let mut rows: Vec<(u16, u16, u16)> = Vec::new();
        let mut data: Vec<u16> = Vec::new();
        let region = self.render_clipped_into(zones, clip, |y, x, words| {
            rows.push((y, x, words.len() as u16));
            data.extend_from_slice(words);
        });
        let (panel, white) = (self.panel, Panel::flat(self.panel.levels - 1));
        let mut regions = Vec::new();
        for area in Self::areas(region.as_ref(), clip) {
            let mut levels = vec![white; area.words() * usize::from(area.h)];
            let mut at = 0;
            for &(y, x, words) in &rows {
                let (from, len) = (at, usize::from(words));
                at += len;
                let (a, b) = (x.max(area.x), (x + words * 4).min(area.right()));
                if y >= area.y && y < area.bottom() && a < b {
                    let line = Rect::new(x, y, words * 4, 1);
                    let from = &data[from..from + len][panel.words_at(line, a, y, b - a)];
                    levels[panel.words_at(area, a, y, b - a)].copy_from_slice(from);
                }
            }
            regions.push((area, levels));
        }
        regions
    }

    /// Draws what changed since the last draw, within `clip`, handing each reduced row to
    /// `row(y, x, words)` as it is drawn: a segment on the grid, left to right, top to bottom.
    /// Returns what Slint redrew, whole, for `areas`.
    pub fn render_clipped_into(
        &self,
        zones: &Zones,
        clip: Option<Rect>,
        mut row: impl FnMut(u16, u16, &[u16]),
    ) -> Option<PhysicalRegion> {
        let mut region = None;
        self.window.draw_if_needed(|renderer| {
            let lines = ChangedLines {
                counts: &self.counts,
                painter: self
                    .painter
                    .borrow_mut()
                    .as_mut()
                    .and_then(|painter| painter()),
                panel: self.panel,
                zones,
                row: &mut row,
                line: vec![Grey(255); usize::from(self.panel.width)],
                levels: vec![0; usize::from(self.panel.width).div_ceil(4)],
                clip,
            };
            region = Some(self.walk(renderer, lines));
        });
        region
    }

    /// The areas of what `render_clipped_into` drew, on the grid, within `clip`.
    pub fn areas(
        region: Option<&PhysicalRegion>,
        clip: Option<Rect>,
    ) -> impl Iterator<Item = Rect> {
        region.into_iter().flat_map(move |region| {
            region.iter().filter_map(move |(pos, size)| {
                let area = Rect::new(
                    pos.x as u16,
                    pos.y as u16,
                    size.width as u16,
                    size.height as u16,
                );
                clip.map_or(Some(area), |clip| area.overlap(&clip))
            })
        })
    }

    /// A touch at screen px: down, up, away. Nothing is drawn between.
    pub fn tap(&self, x: u16, y: u16) {
        self.press(x, y);
        self.release(x, y);
    }

    /// Screen px; the pointer goes down and stays.
    pub fn press(&self, x: u16, y: u16) {
        self.window.dispatch_event(WindowEvent::PointerPressed {
            position: position(x, y),
            button: PointerEventButton::Left,
        });
    }

    /// The pointer leaves while down: the press ends and nothing is clicked.
    pub fn cancel(&self) {
        self.window.dispatch_event(WindowEvent::PointerExited);
    }

    /// The pointer goes up, then leaves.
    pub fn release(&self, x: u16, y: u16) {
        self.window.dispatch_event(WindowEvent::PointerReleased {
            position: position(x, y),
            button: PointerEventButton::Left,
        });
        self.window.dispatch_event(WindowEvent::PointerExited);
    }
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
    painter: Option<LinePainter>,
    panel: Panel,
    zones: &'a Zones<'a>,
    areas: &'a [Rect],
    row: F,
    line: Vec<Grey>,
    /// One run's packed levels.
    levels: Vec<u16>,
}

impl<F: FnMut(u16, u16, &[u16])> LineBufferProvider for AreaLines<'_, F> {
    type TargetPixel = Grey;

    fn process_line(
        &mut self,
        y: usize,
        range: core::ops::Range<usize>,
        render_fn: impl FnOnce(&mut [Grey]),
    ) {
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
        {
            let _profile = profile::enter(profile::Part::Blend);
            let line = &mut self.line[range.clone()];
            line.fill(Grey(255));
            render_fn(line);
            if let Some(paint) = &mut self.painter {
                paint(y, range.start as u16, line);
            }
        }
        for run in self.areas.iter().filter_map(runs) {
            Counts::add(&self.counts.pixels, run.len());
            // Areas and the lines Slint gives are on the grid, so a run is whole words. One
            // that was not would land up to 3 px to the side.
            assert!(run.start.is_multiple_of(4), "a run from {}", run.start);
            let levels = &mut self.levels[..run.len().div_ceil(4)];
            {
                let _profile = profile::enter(profile::Part::Reduce);
                self.panel.reduce(
                    &self.line[run.clone()],
                    run.start as u16,
                    y,
                    self.zones,
                    levels,
                );
            }
            (self.row)(run.start as u16, y, levels);
        }
    }
}

struct ChangedLines<'a, F> {
    counts: &'a Counts,
    painter: Option<LinePainter>,
    panel: Panel,
    zones: &'a Zones<'a>,
    row: &'a mut F,
    line: Vec<Grey>,
    /// One row's packed levels. It is not filled white between rows, so the pad nibbles of a
    /// partial last word keep the row before's. Harmless while panel widths are multiples of 4,
    /// as the E1003's is.
    levels: Vec<u16>,
    /// Only these rows and columns are drawn.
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
        // Slint's dirty areas are on the grid, so a line is whole words from its start.
        assert!(range.start.is_multiple_of(4), "a line from {}", range.start);
        let part = self.clip.map_or(range.clone(), |c| {
            let (from, to) = (range.start.max(c.x.into()), range.end.min(c.right().into()));
            if (c.y..c.bottom()).contains(&(y as u16)) {
                from..to.max(from)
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
        render_fn(line);
        if let Some(paint) = &mut self.painter {
            paint(y as u16, range.start as u16, line);
        }
        let from = part.start - range.start;
        let levels = &mut self.levels[..part.len().div_ceil(4)];
        self.panel.reduce(
            &line[from..from + part.len()],
            part.start as u16,
            y as u16,
            self.zones,
            levels,
        );
        (self.row)(y as u16, part.start as u16, levels);
    }
}
