//! Spike: Slint drawn straight into grey, reduced to the panel's 16 levels, with
//! 1-bit zones, and updates found by re-rendering the old and new state.

use std::cell::RefCell;
use std::rc::Rc;

use slint::platform::software_renderer::{
    LineBufferProvider, MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType,
    TargetPixel,
};
use slint::platform::{Platform, PointerEventButton, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, Image, LogicalPosition, Model, ModelRc, PhysicalSize, PlatformError, VecModel};

slint::include_modules!();

pub mod experiment;

pub const WIDTH: usize = 1872;
pub const HEIGHT: usize = 1404;
pub const SCALE: f32 = 2.34;
/// The IT8951 wants update areas to start and end on these pixel multiples.
pub const ALIGN_X: u16 = 16;

// ---------------------------------------------------------------- pixel type

/// One 8-bit grey pixel (0 black, 255 white). Slint blends into this directly.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
#[repr(transparent)]
pub struct Grey(pub u8);

#[inline]
fn luma(r: u8, g: u8, b: u8) -> u8 {
    ((r as u32 * 77 + g as u32 * 150 + b as u32 * 29) >> 8) as u8
}

impl TargetPixel for Grey {
    #[inline]
    fn blend(&mut self, c: PremultipliedRgbaColor) {
        let keep = (255 - c.alpha) as u32;
        // The colour is premultiplied, so its luma is too.
        self.0 = ((self.0 as u32 * keep + 127) / 255) as u8 + luma(c.red, c.green, c.blue);
    }
    #[inline]
    fn from_rgb(r: u8, g: u8, b: u8) -> Self {
        Grey(luma(r, g, b))
    }
    fn background() -> Self {
        Grey(255)
    }
}

/// Like [`Grey`], but with antialiasing off for everything: a pixel covered by half or
/// more takes the full colour, any other is left alone. Fills keep their greys.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
#[repr(transparent)]
pub struct HardGrey(pub u8);

impl TargetPixel for HardGrey {
    #[inline]
    fn blend(&mut self, c: PremultipliedRgbaColor) {
        if c.alpha >= 128 {
            let l = luma(c.red, c.green, c.blue) as u32;
            self.0 = (l * 255 / c.alpha as u32).min(255) as u8;
        }
    }
    #[inline]
    fn from_rgb(r: u8, g: u8, b: u8) -> Self {
        HardGrey(luma(r, g, b))
    }
    fn background() -> Self {
        HardGrey(255)
    }
}

// ---------------------------------------------------------------- geometry

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

impl Rect {
    pub const SCREEN: Rect = Rect { x: 0, y: 0, w: WIDTH, h: HEIGHT };
    pub fn right(&self) -> usize {
        self.x + self.w
    }
    pub fn bottom(&self) -> usize {
        self.y + self.h
    }
    fn of(z: Zone) -> Rect {
        Rect::from_layout(z.x, z.y, z.w, z.h)
    }
    /// The panel pixels a box in layout px touches.
    pub fn from_layout(lx: f32, ly: f32, lw: f32, lh: f32) -> Rect {
        let x = (lx * SCALE).floor().max(0.) as usize;
        let y = (ly * SCALE).floor().max(0.) as usize;
        let r = (((lx + lw) * SCALE).ceil() as usize).min(WIDTH);
        let b = (((ly + lh) * SCALE).ceil() as usize).min(HEIGHT);
        Rect { x, y, w: r.saturating_sub(x), h: b.saturating_sub(y) }
    }
    pub fn contains(&self, o: &Rect) -> bool {
        o.x >= self.x && o.y >= self.y && o.right() <= self.right() && o.bottom() <= self.bottom()
    }
    pub fn intersects(&self, o: &Rect) -> bool {
        o.x < self.right() && self.x < o.right() && o.y < self.bottom() && self.y < o.bottom()
    }
    /// What is left of `self` once `o` is cut out: up to four rectangles.
    pub fn minus(&self, o: &Rect) -> Vec<Rect> {
        if !self.intersects(o) {
            return vec![*self];
        }
        let (top, bottom) = (o.y.max(self.y), o.bottom().min(self.bottom()));
        let (left, right) = (o.x.max(self.x), o.right().min(self.right()));
        [
            Rect { x: self.x, y: self.y, w: self.w, h: top - self.y },
            Rect { x: self.x, y: bottom, w: self.w, h: self.bottom() - bottom },
            Rect { x: self.x, y: top, w: left - self.x, h: bottom - top },
            Rect { x: right, y: top, w: self.right() - right, h: bottom - top },
        ]
        .into_iter()
        .filter(|r| r.w > 0 && r.h > 0)
        .collect()
    }

    pub fn contains_point(&self, x: usize, y: usize) -> bool {
        x >= self.x && y >= self.y && x < self.right() && y < self.bottom()
    }
    /// Widened so x and width are multiples of [`ALIGN_X`].
    pub fn aligned(&self) -> Rect {
        let a = ALIGN_X as usize;
        let x = self.x / a * a;
        let r = (self.right().div_ceil(a) * a).min(WIDTH);
        Rect { x, y: self.y, w: r - x, h: self.h }
    }
}

// ---------------------------------------------------------------- 16 levels

/// 4x4 Bayer matrix. Indexed by absolute screen position, so a pixel dithers the same
/// way whichever rectangle it is rendered in.
const BAYER: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

/// Reduce one grey line to levels 0..=15. Pixels inside the `crisp` zones are thresholded
/// to black or white; all others are dithered.
fn to_levels(line: &mut [u8], y: usize, x0: usize, crisp: &[Rect]) {
    let zoned = crisp.iter().any(|z| y >= z.y && y < z.bottom());
    for (i, p) in line.iter_mut().enumerate() {
        let x = x0 + i;
        if zoned && in_zone(x, y, crisp) {
            *p = if *p >= 128 { 15 } else { 0 };
            continue;
        }
        // v*15/255 has a whole part and a remainder that the matrix rounds.
        let v = *p as u32 * 15;
        let (whole, rem) = (v / 255, v % 255);
        let threshold = (BAYER[y & 3][x & 3] as u32 * 2 + 1) * 255 / 32;
        *p = (whole + (rem > threshold) as u32) as u8;
    }
}

fn in_zone(x: usize, y: usize, zones: &[Rect]) -> bool {
    zones.iter().any(|z| x >= z.x && x < z.right() && y >= z.y && y < z.bottom())
}

// ---------------------------------------------------------------- platform

thread_local! {
    static NEXT_MODE: RefCell<RepaintBufferType> = const { RefCell::new(RepaintBufferType::NewBuffer) };
    static LAST_WINDOW: RefCell<Option<Rc<MinimalSoftwareWindow>>> = const { RefCell::new(None) };
}

struct InkPlatform {
    start: std::time::Instant,
}

impl Platform for InkPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        let w = MinimalSoftwareWindow::new(NEXT_MODE.with(|m| *m.borrow()));
        LAST_WINDOW.with(|l| *l.borrow_mut() = Some(w.clone()));
        Ok(w)
    }
    fn duration_since_start(&self) -> core::time::Duration {
        self.start.elapsed()
    }
}

pub fn init_platform() {
    slint::platform::set_platform(Box::new(InkPlatform { start: std::time::Instant::now() }))
        .expect("platform set twice");
}

// ---------------------------------------------------------------- state

/// Everything the screen shows. The UI is a pure function of this.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DashState {
    pub clock: String,
    pub light_on: bool,
    /// 0: the rendering test screen; 1: the touch latency experiment.
    pub page: i32,
    /// The experiment's buttons: pressed, and the line of timings under each.
    pub buttons: Vec<(bool, String)>,
}

impl DashState {
    pub fn new(clock: &str) -> Self {
        DashState {
            clock: clock.into(),
            light_on: false,
            page: 0,
            buttons: vec![(false, "Not tried yet.".into()); experiment::VARIANTS.len()],
        }
    }
}

/// One instance of the UI with its own window.
pub struct Instance {
    pub ui: Screen,
    window: Rc<MinimalSoftwareWindow>,
    buttons: Rc<VecModel<ExpButton>>,
    stats: Rc<VecModel<ExpStats>>,
}

impl Instance {
    fn new(mode: RepaintBufferType, picture: &Image) -> Self {
        NEXT_MODE.with(|m| *m.borrow_mut() = mode);
        let ui = Screen::new().unwrap();
        ui.set_picture(picture.clone());
        let window = LAST_WINDOW.with(|l| l.borrow_mut().take()).unwrap();
        window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: SCALE });
        window.set_size(PhysicalSize::new(WIDTH as u32, HEIGHT as u32));
        window.set_dirty_region_alignment_x();
        ui.show().unwrap();
        let buttons = Rc::new(VecModel::from(
            (0..experiment::VARIANTS.len())
                .map(|i| {
                    let v = &experiment::VARIANTS[i];
                    let (x, y, w, h) = experiment::layout(i);
                    ExpButton {
                        x, y, w, h,
                        title: v.title.into(),
                        detail: v.detail.into(),
                        on: false,
                        greys: v.greys,
                    }
                })
                .collect::<Vec<_>>(),
        ));
        ui.set_buttons(ModelRc::from(buttons.clone()));
        let stats = Rc::new(VecModel::from(
            (0..experiment::VARIANTS.len())
                .map(|i| {
                    let (x, y, w, _) = experiment::stats_layout(i);
                    ExpStats { x, y, w, text: "Not tried yet.".into() }
                })
                .collect::<Vec<_>>(),
        ));
        ui.set_stats(ModelRc::from(stats.clone()));
        ui.set_exp_note(experiment::NOTE.into());
        Instance { ui, window, buttons, stats }
    }

    pub fn apply(&self, s: &DashState) {
        self.ui.set_clock(s.clock.as_str().into());
        self.ui.set_light_on(s.light_on);
        if self.ui.get_page() != s.page {
            self.ui.set_page(s.page);
        }
        // Only rows that changed, so only their buttons are redrawn.
        for (i, (on, stats)) in s.buttons.iter().enumerate() {
            let mut row = self.buttons.row_data(i).unwrap();
            if row.on != *on {
                row.on = *on;
                self.buttons.set_row_data(i, row);
            }
            let mut line = self.stats.row_data(i).unwrap();
            if line.text.as_str() != stats {
                line.text = stats.as_str().into();
                self.stats.set_row_data(i, line);
            }
        }
    }

    pub fn crisp_zones(&self) -> Vec<Rect> {
        if self.ui.get_page() == 1 {
            // The experiment page is black and white throughout, except the buttons that
            // show the sixteen greys.
            let mut zones = vec![Rect::SCREEN];
            for i in (0..experiment::VARIANTS.len()).filter(|&i| experiment::VARIANTS[i].greys) {
                let g = experiment::button_rect(i);
                zones = zones.into_iter().flat_map(|z| z.minus(&g)).collect();
            }
            return zones;
        }
        [self.ui.get_clock_zone(), self.ui.get_toggle_zone()]
            .into_iter()
            .map(Rect::of)
            .collect()
    }

    pub fn sample_zones(&self) -> (Rect, Rect) {
        (Rect::of(self.ui.get_aa_sample_zone()), Rect::of(self.ui.get_crisp_sample_zone()))
    }

    pub fn toggle_zone(&self) -> Rect {
        Rect::of(self.ui.get_toggle_zone())
    }

    /// Tap at a physical pixel.
    pub fn tap(&self, x: usize, y: usize) {
        let position = LogicalPosition::new(x as f32 / SCALE, y as f32 / SCALE);
        let button = PointerEventButton::Left;
        self.window.dispatch_event(WindowEvent::PointerPressed { position, button });
        self.window.dispatch_event(WindowEvent::PointerReleased { position, button });
        self.window.dispatch_event(WindowEvent::PointerExited);
    }

    /// Draw `rect` and return its pixels as levels 0..=15, one byte each. Only the lines
    /// of the rectangle are rasterised.
    pub fn render_rect(&self, rect: Rect, crisp: &[Rect]) -> Vec<u8> {
        let mut out = vec![0u8; rect.w * rect.h];
        let mut line = vec![Grey(255); WIDTH];
        self.window.request_redraw();
        self.window.draw_if_needed(|r| {
            r.render_by_line(RectLines { rect, out: &mut out, line: &mut line, crisp });
        });
        out
    }

    /// Same, with the all-hard-edges pixel type and no zones.
    pub fn render_rect_hard(&self, rect: Rect) -> Vec<u8> {
        let mut out = vec![0u8; rect.w * rect.h];
        let mut line = vec![HardGrey(255); WIDTH];
        self.window.request_redraw();
        self.window.draw_if_needed(|r| {
            r.render_by_line(HardLines { rect, out: &mut out, line: &mut line });
        });
        out
    }

    /// Walk the scene for a full redraw but rasterise nothing: Slint's fixed cost.
    pub fn prepare_only(&self) {
        self.window.request_redraw();
        self.settle();
    }

    /// Mark everything as drawn without drawing it.
    pub fn settle(&self) {
        self.window.draw_if_needed(|r| {
            r.render_by_line(SkipLines);
        });
    }

    /// Draw only what Slint says changed since the last call. Returns the changed
    /// rectangles (aligned) and their pixels as levels.
    pub fn render_dirty(&self, crisp: &[Rect]) -> Vec<(Rect, Vec<u8>)> {
        let mut spans = Spans::default();
        let mut region = None;
        self.window.draw_if_needed(|r| {
            let line = vec![Grey(255); WIDTH];
            region = Some(r.render_by_line(DirtyLines { spans: &mut spans, line, crisp }));
        });
        let Some(region) = region else { return Vec::new() };
        region
            .iter()
            .map(|(pos, size)| {
                let rect = Rect {
                    x: pos.x as usize,
                    y: pos.y as usize,
                    w: size.width as usize,
                    h: size.height as usize,
                };
                let mut px = vec![15u8; rect.w * rect.h];
                for &(y, x0, at, len) in &spans.index {
                    let data = &spans.data[at..at + len];
                    if y < rect.y || y >= rect.bottom() {
                        continue;
                    }
                    let a = x0.max(rect.x);
                    let b = (x0 + len).min(rect.right());
                    if a < b {
                        let row = (y - rect.y) * rect.w;
                        px[row + a - rect.x..row + b - rect.x]
                            .copy_from_slice(&data[a - x0..b - x0]);
                    }
                }
                (rect, px)
            })
            .collect()
    }
}

trait AlignExt {
    fn set_dirty_region_alignment_x(&self);
}
impl AlignExt for MinimalSoftwareWindow {
    fn set_dirty_region_alignment_x(&self) {
        self.draw_if_needed(|_| {});
        // The renderer is reached through the adapter.
        let mut done = false;
        self.request_redraw();
        self.draw_if_needed(|r| {
            r.set_dirty_region_alignment(ALIGN_X, 1);
            done = true;
        });
        assert!(done);
        self.request_redraw();
    }
}

struct RectLines<'a> {
    rect: Rect,
    out: &'a mut [u8],
    line: &'a mut [Grey],
    crisp: &'a [Rect],
}
impl LineBufferProvider for RectLines<'_> {
    type TargetPixel = Grey;
    fn process_line(
        &mut self,
        y: usize,
        range: core::ops::Range<usize>,
        render_fn: impl FnOnce(&mut [Grey]),
    ) {
        let r = self.rect;
        if y < r.y || y >= r.bottom() {
            return;
        }
        render_fn(&mut self.line[range.clone()]);
        let a = range.start.max(r.x);
        let b = range.end.min(r.right());
        if a >= b {
            return;
        }
        let row = (y - r.y) * r.w;
        let dst = &mut self.out[row + a - r.x..row + b - r.x];
        for (d, s) in dst.iter_mut().zip(&self.line[a..b]) {
            *d = s.0;
        }
        to_levels(dst, y, a, self.crisp);
    }
}

struct HardLines<'a> {
    rect: Rect,
    out: &'a mut [u8],
    line: &'a mut [HardGrey],
}
impl LineBufferProvider for HardLines<'_> {
    type TargetPixel = HardGrey;
    fn process_line(
        &mut self,
        y: usize,
        range: core::ops::Range<usize>,
        render_fn: impl FnOnce(&mut [HardGrey]),
    ) {
        let r = self.rect;
        if y < r.y || y >= r.bottom() {
            return;
        }
        render_fn(&mut self.line[range.clone()]);
        let a = range.start.max(r.x);
        let b = range.end.min(r.right());
        if a >= b {
            return;
        }
        let row = (y - r.y) * r.w;
        let dst = &mut self.out[row + a - r.x..row + b - r.x];
        for (d, s) in dst.iter_mut().zip(&self.line[a..b]) {
            *d = s.0;
        }
        to_levels(dst, y, a, &[]);
    }
}

struct SkipLines;
impl LineBufferProvider for SkipLines {
    type TargetPixel = Grey;
    fn process_line(&mut self, _: usize, _: core::ops::Range<usize>, _: impl FnOnce(&mut [Grey])) {}
}

/// Every drawn span, its levels end to end in one buffer: one allocation that grows
/// (and on the device lands in PSRAM), not one per line in scarce internal RAM.
#[derive(Default)]
struct Spans {
    /// y, x of the first pixel, offset into `data`, length.
    index: Vec<(usize, usize, usize, usize)>,
    data: Vec<u8>,
}

struct DirtyLines<'a> {
    spans: &'a mut Spans,
    line: Vec<Grey>,
    crisp: &'a [Rect],
}
impl LineBufferProvider for DirtyLines<'_> {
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
        self.spans.data.extend(line.iter().map(|g| g.0));
        to_levels(&mut self.spans.data[at..], y, range.start, self.crisp);
        self.spans.index.push((y, range.start, at, range.len()));
    }
}

// ---------------------------------------------------------------- picture

/// "Under the Wave off Kanagawa", Hokusai (Met Museum Open Access, CC0), cut to
/// 585 x 468 and converted to 8-bit grey.
const PICTURE: &[u8] = include_bytes!("../assets/great-wave-585x468.gray");

fn picture() -> Image {
    let buffer = slint::SharedPixelBuffer::<slint::Gray8Pixel>::clone_from_slice(
        PICTURE,
        585,
        468,
    );
    Image::from_gray8(buffer)
}

// ---------------------------------------------------------------- updates

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Waveform {
    /// Every changed pixel ends black or white: the fast, flash-free update.
    Fast,
    /// Some changed pixel ends grey: the 16-level update.
    Grey,
}

/// One area to send to the panel.
#[derive(Debug)]
pub struct Update {
    pub rect: Rect,
    pub waveform: Waveform,
    /// Levels 0..=15, one byte per pixel, `rect.w * rect.h` of them.
    pub pixels: Vec<u8>,
    pub changed_pixels: usize,
}

/// The two UI instances and the step from one state to the next.
pub struct Pipeline {
    pub shown: Instance,
    pub next: Instance,
    pub state: DashState,
    /// How long each step of the last [`Pipeline::advance`] took.
    pub timing: Timing,
    /// When every new pixel of a changed rectangle is black or white, send it with the
    /// fast waveform without drawing the old pixels at all.
    pub skip_old_when_bw: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Timing {
    /// Applying the state and drawing what Slint says changed, from `next`.
    pub render_new: std::time::Duration,
    /// Drawing the same rectangles from `shown`.
    pub render_old: std::time::Duration,
    pub diff: std::time::Duration,
}

impl Pipeline {
    pub fn new(state: DashState) -> Self {
        // `shown` is only ever asked for chosen rectangles; `next` tracks what changed.
        // One copy of the picture, shared by both instances.
        let picture = picture();
        let shown = Instance::new(RepaintBufferType::NewBuffer, &picture);
        let next = Instance::new(RepaintBufferType::ReusedBuffer, &picture);
        shown.apply(&state);
        next.apply(&state);
        let crisp = next.crisp_zones();
        next.settle(); // the first frame is all dirty
        let _ = crisp;
        Pipeline { shown, next, state, timing: Timing::default(), skip_old_when_bw: true }
    }

    /// Move to `state`. Returns what to send to the panel, already cut down to the
    /// pixels that differ.
    pub fn advance(&mut self, state: DashState) -> Vec<Update> {
        use std::time::Instant;
        let mut timing = Timing::default();
        let t = Instant::now();
        self.next.apply(&state);
        let crisp = self.next.crisp_zones();
        let dirty = self.next.render_dirty(&crisp);
        timing.render_new = t.elapsed();
        let mut updates = Vec::new();
        for (rect, new) in dirty {
            if self.skip_old_when_bw && new.iter().all(|&v| v == 0 || v == 15) {
                updates.push(Update { rect, waveform: Waveform::Fast, pixels: new, changed_pixels: 0 });
                continue;
            }
            let t = Instant::now();
            let old = self.shown.render_rect(rect, &crisp);
            timing.render_old += t.elapsed();
            let t = Instant::now();
            if let Some(u) = diff(rect, &old, &new) {
                updates.push(u);
            }
            timing.diff += t.elapsed();
        }
        self.shown.apply(&state);
        self.state = state;
        self.timing = timing;
        updates
    }
}

/// An update prepared ahead of a touch: what `rect` will show if `state` becomes current.
/// It can be loaded into the controller while idle, so a touch only has to start the
/// waveform.
/// A single change a touch can make.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Light(bool),
    Button(usize, bool),
}

impl Change {
    pub fn apply(&self, s: &mut DashState) {
        match *self {
            Change::Light(on) => s.light_on = on,
            Change::Button(i, on) => s.buttons[i].0 = on,
        }
    }
}

pub struct Speculation {
    /// The change it guesses. Applied to whatever the state is when the touch comes, so
    /// updates made in between are kept.
    pub change: Change,
    pub rect: Rect,
    /// Levels 0..=15, one byte per pixel.
    pub pixels: Vec<u8>,
}

impl Speculation {
    /// Whether `u` puts on screen nothing the speculation did not already.
    pub fn covers(&self, u: &Update) -> bool {
        if !self.rect.contains(&u.rect) {
            return false;
        }
        (0..u.rect.h).all(|row| {
            let src = &u.pixels[row * u.rect.w..][..u.rect.w];
            let at = (u.rect.y + row - self.rect.y) * self.rect.w + (u.rect.x - self.rect.x);
            src == &self.pixels[at..at + u.rect.w]
        })
    }
}

impl Pipeline {
    /// The pixels `rect` would show if `state` were current, drawn by `shown` without
    /// changing what either instance records as on screen.
    pub fn render_as_if(&mut self, state: &DashState, rect: Rect) -> Vec<u8> {
        let crisp = self.shown.crisp_zones();
        self.shown.apply(state);
        let px = self.shown.render_rect(rect, &crisp);
        let current = self.state.clone();
        self.shown.apply(&current);
        px
    }

    /// Prepare the toggle's next state.
    pub fn speculate_toggle(&mut self) -> Speculation {
        let change = Change::Light(!self.state.light_on);
        let rect = self.next.toggle_zone().aligned();
        self.speculate(change, rect)
    }

    /// What `rect` shows once `change` is made.
    pub fn speculate(&mut self, change: Change, rect: Rect) -> Speculation {
        let mut state = self.state.clone();
        change.apply(&mut state);
        let pixels = self.render_as_if(&state, rect);
        Speculation { change, rect, pixels }
    }

    /// What `rect` shows now.
    pub fn render_current(&mut self, rect: Rect) -> Vec<u8> {
        let crisp = self.shown.crisp_zones();
        self.shown.render_rect(rect, &crisp)
    }

    /// Whether the speculation leaves the top row of its area as it is now. If so, a
    /// display command armed for the area can be finished harmlessly by driving just that
    /// row (unchanged pixels are left alone by the fast waveform).
    pub fn top_row_unchanged(&mut self, spec: &Speculation) -> bool {
        let row = Rect { h: 1, ..spec.rect };
        let crisp = self.shown.crisp_zones();
        let now = self.shown.render_rect(row, &crisp);
        now[..] == spec.pixels[..spec.rect.w]
    }

    /// Make the speculated state current; return the updates still needed beyond what the
    /// speculation already put on screen (none when it guessed right).
    pub fn confirm(&mut self, spec: &Speculation) -> Vec<Update> {
        let mut state = self.state.clone();
        spec.change.apply(&mut state);
        let updates = self.advance(state);
        updates.into_iter().filter(|u| !spec.covers(u)).collect()
    }
}

/// Compare old and new levels of `rect`; return the tight changed area, if any.
pub fn diff(rect: Rect, old: &[u8], new: &[u8]) -> Option<Update> {
    let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
    let mut changed = 0;
    let mut grey = false;
    for y in 0..rect.h {
        for x in 0..rect.w {
            let i = y * rect.w + x;
            if old[i] != new[i] {
                changed += 1;
                grey |= new[i] != 0 && new[i] != 15;
                x0 = x0.min(x);
                x1 = x1.max(x + 1);
                y0 = y0.min(y);
                y1 = y1.max(y + 1);
            }
        }
    }
    if changed == 0 {
        return None;
    }
    let tight = Rect { x: rect.x + x0, y: rect.y + y0, w: x1 - x0, h: y1 - y0 }.aligned();
    let tight = Rect {
        x: tight.x.max(rect.x),
        w: tight.right().min(rect.right()) - tight.x.max(rect.x),
        ..tight
    };
    let mut pixels = Vec::with_capacity(tight.w * tight.h);
    for y in tight.y..tight.bottom() {
        let row = (y - rect.y) * rect.w + (tight.x - rect.x);
        pixels.extend_from_slice(&new[row..row + tight.w]);
    }
    Some(Update {
        rect: tight,
        waveform: if grey { Waveform::Grey } else { Waveform::Fast },
        pixels,
        changed_pixels: changed,
    })
}
