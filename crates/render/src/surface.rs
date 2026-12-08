use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use slint::platform::software_renderer::{
    LineBufferProvider, MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType,
    TargetPixel,
};
use slint::platform::{Platform, PointerEventButton, WindowAdapter, WindowEvent};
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

/// The window of one Slint component, drawn into a panel's levels.
pub struct Surface {
    window: Rc<MinimalSoftwareWindow>,
    panel: Panel,
    tracking: bool,
    renders: Cell<usize>,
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
        };
        if tracking {
            surface.window.request_redraw();
            surface.window.draw_if_needed(|renderer| {
                renderer.set_dirty_region_alignment(panel.align_x, 1);
            });
        }
        (surface, component)
    }

    /// Takes the current look as drawn, without drawing it.
    pub fn settle(&self) {
        self.window.request_redraw();
        self.window.draw_if_needed(|renderer| {
            renderer.render_by_line(Skip);
        });
    }

    /// How many times `render` or `render_area` has drawn.
    #[doc(hidden)]
    pub fn renders(&self) -> usize {
        self.renders.get()
    }

    /// The whole screen.
    pub fn render(&self, zones: &Zones) -> Frame {
        self.renders.set(self.renders.get() + 1);
        let mut frame = Frame::new(self.panel);
        let mut line = vec![Grey(255); usize::from(self.panel.width)];
        self.window.request_redraw();
        self.window.draw_if_needed(|renderer| {
            renderer.render_by_line(Lines {
                panel: self.panel,
                zones,
                frame: &mut frame,
                line: &mut line,
            });
        });
        frame
    }

    /// The levels of `area` alone: only its lines are blended.
    pub fn render_area(&self, area: Rect, zones: &Zones) -> Vec<u8> {
        self.renders.set(self.renders.get() + 1);
        let mut out = vec![0; usize::from(area.w) * usize::from(area.h)];
        let mut line = vec![Grey(255); usize::from(self.panel.width)];
        self.window.request_redraw();
        self.window.draw_if_needed(|renderer| {
            if self.tracking {
                // Changing the type makes Slint forget what it drew, so the whole scene is
                // drawn, not just what changed; afterwards it knows the current look.
                // Slint then walks every line of the scene but blends only the area's lines:
                // about 4 ms per call for a 1872 x 1404 scene on the desktop.
                renderer.set_repaint_buffer_type(RepaintBufferType::NewBuffer);
                renderer.set_repaint_buffer_type(RepaintBufferType::ReusedBuffer);
            }
            renderer.render_by_line(AreaLines {
                panel: self.panel,
                zones,
                area,
                out: &mut out,
                line: &mut line,
            });
        });
        out
    }

    /// The areas that changed since the last draw, on the grid, without drawing any pixel.
    pub fn changed_areas(&self) -> Vec<Rect> {
        let mut region = None;
        self.window.draw_if_needed(|renderer| {
            region = Some(renderer.render_by_line(Skip));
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

    /// Draws what changed since the last draw: each area on the grid, with its levels.
    pub fn render_changed(&self, zones: &Zones) -> Vec<(Rect, Vec<u8>)> {
        let mut spans = Spans::default();
        let mut region = None;
        self.window.draw_if_needed(|renderer| {
            region = Some(renderer.render_by_line(ChangedLines {
                panel: self.panel,
                zones,
                spans: &mut spans,
                line: vec![Grey(255); usize::from(self.panel.width)],
            }));
        });
        let Some(region) = region else {
            return Vec::new();
        };
        let white = self.panel.levels - 1;
        region
            .iter()
            .map(|(pos, size)| {
                let area = Rect::new(
                    pos.x as u16,
                    pos.y as u16,
                    size.width as u16,
                    size.height as u16,
                );
                let w = usize::from(area.w);
                let mut levels = vec![white; w * usize::from(area.h)];
                for span in spans
                    .spans
                    .iter()
                    .filter(|s| s.y >= area.y && s.y < area.bottom())
                {
                    let (a, b) = (span.x.max(area.x), span.right().min(area.right()));
                    if a < b {
                        let row = usize::from(span.y - area.y) * w + usize::from(a - area.x);
                        let from = span.at + usize::from(a - span.x);
                        levels[row..row + usize::from(b - a)]
                            .copy_from_slice(&spans.data[from..from + usize::from(b - a)]);
                    }
                }
                (area, levels)
            })
            .collect()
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

struct Lines<'a> {
    panel: Panel,
    zones: &'a Zones<'a>,
    frame: &'a mut Frame,
    line: &'a mut [Grey],
}

impl LineBufferProvider for Lines<'_> {
    type TargetPixel = Grey;

    fn process_line(
        &mut self,
        y: usize,
        range: core::ops::Range<usize>,
        render_fn: impl FnOnce(&mut [Grey]),
    ) {
        let Self {
            panel,
            zones,
            frame,
            line,
        } = self;
        let pixels = &mut line[range.clone()];
        render_fn(pixels);
        let y = y as u16;
        panel.reduce(
            pixels,
            range.start as u16,
            y,
            zones,
            &mut frame.row_mut(y)[range],
        );
    }
}

struct Skip;

impl LineBufferProvider for Skip {
    type TargetPixel = Grey;

    fn process_line(&mut self, _: usize, _: core::ops::Range<usize>, _: impl FnOnce(&mut [Grey])) {}
}

struct AreaLines<'a> {
    panel: Panel,
    zones: &'a Zones<'a>,
    area: Rect,
    out: &'a mut [u8],
    line: &'a mut [Grey],
}

impl LineBufferProvider for AreaLines<'_> {
    type TargetPixel = Grey;

    fn process_line(
        &mut self,
        y: usize,
        range: core::ops::Range<usize>,
        render_fn: impl FnOnce(&mut [Grey]),
    ) {
        let area = self.area;
        if y < usize::from(area.y) || y >= usize::from(area.bottom()) {
            return;
        }
        let (a, b) = (
            range.start.max(usize::from(area.x)),
            range.end.min(usize::from(area.right())),
        );
        if a >= b {
            return;
        }
        self.line[range.clone()].fill(Grey(255));
        render_fn(&mut self.line[range.clone()]);
        let row = (y - usize::from(area.y)) * usize::from(area.w);
        self.panel.reduce(
            &self.line[a..b],
            a as u16,
            y as u16,
            self.zones,
            &mut self.out[row + a - usize::from(area.x)..row + b - usize::from(area.x)],
        );
    }
}

/// The lines Slint drew, end to end in one buffer.
#[derive(Default)]
struct Spans {
    spans: Vec<Span>,
    data: Vec<u8>,
}

struct Span {
    y: u16,
    x: u16,
    len: u16,
    /// Where its levels start in `Spans::data`.
    at: usize,
}

impl Span {
    fn right(&self) -> u16 {
        self.x + self.len
    }
}

struct ChangedLines<'a> {
    panel: Panel,
    zones: &'a Zones<'a>,
    spans: &'a mut Spans,
    line: Vec<Grey>,
}

impl LineBufferProvider for ChangedLines<'_> {
    type TargetPixel = Grey;

    fn process_line(
        &mut self,
        y: usize,
        range: core::ops::Range<usize>,
        render_fn: impl FnOnce(&mut [Grey]),
    ) {
        let line = &mut self.line[..range.len()];
        line.fill(Grey(255));
        render_fn(line);
        let at = self.spans.data.len();
        self.spans.data.resize(at + range.len(), 0);
        self.panel.reduce(
            line,
            range.start as u16,
            y as u16,
            self.zones,
            &mut self.spans.data[at..],
        );
        self.spans.spans.push(Span {
            y: y as u16,
            x: range.start as u16,
            len: range.len() as u16,
            at,
        });
    }
}
