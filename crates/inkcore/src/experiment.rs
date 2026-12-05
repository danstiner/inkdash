//! The touch latency experiment: six toggle buttons, each updated a different way, so the
//! approaches can be compared by feel on the panel.

use crate::Rect;

/// When a button acts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trigger {
    /// As soon as the touch is reported.
    Touch,
    /// When the finger lifts, like most touch buttons.
    Lift,
}

/// Which waveform draws the change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ink {
    /// DU, from the table for the measured temperature.
    Room,
    /// DU, from the table for a much warmer panel: shorter, but under-drives the ink.
    Fast,
    /// GC16, the 16-grey waveform: slower, and it flashes.
    Grey,
}

pub struct Variant {
    pub title: &'static str,
    pub detail: &'static str,
    pub trigger: Trigger,
    /// Drawn and loaded into the controller before any touch.
    pub prepared: bool,
    pub ink: Ink,
}

pub const VARIANTS: [Variant; 6] = [
    Variant {
        title: "A  Plain",
        detail: "Drawn after you lift your finger, then sent.",
        trigger: Trigger::Lift,
        prepared: false,
        ink: Ink::Room,
    },
    Variant {
        title: "B  Prepared",
        detail: "Ready in the controller; starts the moment you lift.",
        trigger: Trigger::Lift,
        prepared: true,
        ink: Ink::Room,
    },
    Variant {
        title: "C  On touch",
        detail: "Ready in the controller; starts as soon as you touch.",
        trigger: Trigger::Touch,
        prepared: true,
        ink: Ink::Room,
    },
    Variant {
        title: "D  Fast ink",
        detail: "As B, with a shorter waveform. Tidied up with a flash later.",
        trigger: Trigger::Lift,
        prepared: true,
        ink: Ink::Fast,
    },
    Variant {
        title: "E  Fast ink on touch",
        detail: "As C, with the shorter waveform.",
        trigger: Trigger::Touch,
        prepared: true,
        ink: Ink::Fast,
    },
    Variant {
        title: "F  Grey waveform",
        detail: "As B, with the 16-grey waveform: what a picture costs.",
        trigger: Trigger::Lift,
        prepared: true,
        ink: Ink::Grey,
    },
];

pub const NOTE: &str = "Each button toggles. Under it: its last tap, timed from when the touch \
was reported. Fast ink (D, E) is drawn with a shorter waveform than the panel's temperature \
calls for; 5 s after your last tap it is redrawn properly, with one flash.";

/// A button's box in layout px: x, y, width, height.
pub fn layout(i: usize) -> (f32, f32, f32, f32) {
    let (col, row) = ((i % 3) as f32, (i / 3) as f32);
    (40.0 + col * 250.0, 130.0 + row * 235.0, 220.0, 150.0)
}

/// The line of timings under a button, in layout px.
pub fn stats_layout(i: usize) -> (f32, f32, f32, f32) {
    let (x, y, w, h) = layout(i);
    (x, y + h + 8.0, w, 44.0)
}

/// A button's box in panel pixels.
pub fn button_rect(i: usize) -> Rect {
    let (x, y, w, h) = layout(i);
    Rect::from_layout(x, y, w, h)
}

/// Which button, if any, a touch at panel pixel (x, y) lands on.
pub fn hit(x: usize, y: usize) -> Option<usize> {
    (0..VARIANTS.len()).find(|&i| button_rect(i).contains_point(x, y))
}

/// The centre of the calibration square, in panel pixels.
pub fn calibration_point() -> (usize, usize) {
    let r = Rect::from_layout(730.0, 14.0, 40.0, 40.0);
    (r.x + r.w / 2, r.y + r.h / 2)
}
