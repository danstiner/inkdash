use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use slint::platform::software_renderer::{
    LineBufferProvider, MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType,
    TargetPixel,
};
use slint::platform::{Platform, PointerEventButton, WindowAdapter, WindowEvent};
use slint::{LogicalPosition, PhysicalSize, PlatformError};

use crate::{Frame, Grey, Panel, Zones};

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
}

struct InkPlatform {
    start: Instant,
}

impl Platform for InkPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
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
}

impl Surface {
    /// `make` creates one Slint component; its window becomes this surface's.
    pub fn new<T>(panel: Panel, make: impl FnOnce() -> T) -> (Surface, T) {
        // Slint's platform is per thread: set it the first time this thread gets here.
        // A second `set_platform` fails, which only means it is already set.
        let _ = slint::platform::set_platform(Box::new(InkPlatform {
            start: Instant::now(),
        }));
        LAST_WINDOW.with(|l| l.borrow_mut().take());
        let component = make();
        let window = LAST_WINDOW
            .with(|l| l.borrow_mut().take())
            .expect("the component made no window");
        window.set_size(PhysicalSize::new(
            u32::from(panel.width),
            u32::from(panel.height),
        ));
        (Surface { window, panel }, component)
    }

    /// The whole screen.
    pub fn render(&self, zones: &Zones) -> Frame {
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

    /// Screen px; the pointer goes down and stays.
    pub fn press(&self, x: u16, y: u16) {
        self.window.dispatch_event(WindowEvent::PointerPressed {
            position: position(x, y),
            button: PointerEventButton::Left,
        });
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
