//! The dev build's pages: the design gallery's, then the touch-sizes page, then the power-demo
//! page. `pages/dashboard.rs` has the same interface.
//!
//! The power-demo page shows the empty-battery screen and then does what the product does with
//! it, to be watched in the log: once its refresh is done the radio and the panel controller go
//! off, `DEMO_ASLEEP` later they come back, and the dashboard's sample is drawn whole. Each step
//! is logged at info as `battery empty: <step>`. It runs each time the page is turned to.
//!
//! The `power-demo` feature runs it once by itself, with no touch, a few seconds after boot: the
//! dashboard, the empty screen with the radio and the controller off, the dashboard again, and
//! the line `power demo: done`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::device::Device;
use crate::io::Io;
use render::{Direction, Event, Runner};
use ui::gallery::{Gallery, TARGETS_PER_COLUMN, TOUCH_SIZES, target_rect};

use crate::sleep;

/// How long the demo keeps the controller and the radio off.
const DEMO_ASLEEP: Duration = Duration::from_secs(20);

/// How long the dashboard shows before the scripted demo's empty screen, and after.
#[cfg(feature = "power-demo")]
const DEMO_DASHBOARD: Duration = Duration::from_secs(5);

/// Set when the demo page was turned to; `Live::poll` takes it and starts the demo.
static DEMO_ARMED: AtomicBool = AtomicBool::new(false);

/// One of the gallery's pages, or the touch-sizes page after the last of them.
#[derive(Clone, Copy, PartialEq)]
pub enum Page {
    Gallery(Gallery),
    TouchSizes,
    PowerDemo,
}

impl Page {
    pub fn first() -> Page {
        Page::Gallery(Gallery::default())
    }

    pub fn name(self) -> &'static str {
        match self {
            Page::Gallery(g) => g.name(),
            Page::TouchSizes => "touch-sizes",
            Page::PowerDemo => "power-demo",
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
            Page::TouchSizes => Page::PowerDemo,
            Page::PowerDemo => Page::Gallery(Gallery::default()),
        };
    }

    fn previous(&mut self) {
        *self = match *self {
            Page::Gallery(mut g) if g != Gallery::default() => {
                g.previous();
                Page::Gallery(g)
            }
            Page::Gallery(_) => Page::PowerDemo,
            Page::TouchSizes => {
                let mut g = Gallery::default();
                g.previous();
                Page::Gallery(g)
            }
            Page::PowerDemo => Page::TouchSizes,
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
            Page::PowerDemo => ui::gallery::show(app, ui::View::BatteryEmpty),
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
    if page == Page::PowerDemo {
        log::info!(
            "power-demo: the empty-battery screen, then the radio and the controller off for \
             {} s, then the sample dashboard; turn the page to leave early",
            DEMO_ASLEEP.as_secs()
        );
        DEMO_ARMED.store(true, Ordering::Release);
    }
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

/// The gallery has no add-on: nothing posts and no time shows. It runs the power demo.
pub struct Live {
    demo: Demo,
    #[cfg(feature = "power-demo")]
    script: Script,
}

/// Where the `power-demo` build's scripted run is.
#[cfg(feature = "power-demo")]
enum Script {
    /// Waiting for the first screen to settle.
    Boot,
    /// The dashboard is showing since then.
    Dashboard(Instant),
    /// The empty screen and its low-power state are running.
    Empty,
    /// The dashboard is back since then.
    Back(Instant),
    Done,
}

/// Where the power demo is.
enum Demo {
    Off,
    /// The screen is being drawn.
    Drawing,
    /// The controller and the radio are off since then.
    Asleep(Instant),
}

impl Live {
    pub fn new(_: &mut Runner<ui::App, Device>) -> Live {
        Live {
            demo: Demo::Off,
            #[cfg(feature = "power-demo")]
            script: Script::Boot,
        }
    }

    /// Runs the power demo with the same steps as the product's (`sleep`).
    pub fn poll(&mut self, runner: &mut Runner<ui::App, Device>, _: &Io) {
        #[cfg(feature = "power-demo")]
        self.script(runner);
        if DEMO_ARMED.swap(false, Ordering::AcqRel) {
            // Turning to the page while the controller is off would turn it back on first.
            if matches!(self.demo, Demo::Asleep(_)) {
                self.wake(runner);
            }
            self.demo = Demo::Drawing;
        }
        match self.demo {
            Demo::Off => {}
            Demo::Drawing => {
                if runner.settled() {
                    sleep::enter(runner);
                    self.demo = Demo::Asleep(Instant::now());
                }
            }
            Demo::Asleep(since) => {
                if since.elapsed() >= DEMO_ASLEEP {
                    self.wake(runner);
                    log::info!("battery empty: {}", ui::battery_empty::Step::Redraw.name());
                    ui::gallery::show(runner.next(), ui::View::Dashboard);
                    if let Err(e) = runner.refresh() {
                        log::error!("battery empty: redraw: {e:?}");
                    }
                    self.demo = Demo::Off;
                }
            }
        }
    }

    /// Runs the scripted demo: the dashboard, the empty screen through the product's steps, the
    /// dashboard again, then `power demo: done`.
    #[cfg(feature = "power-demo")]
    fn script(&mut self, runner: &mut Runner<ui::App, Device>) {
        match self.script {
            Script::Boot if runner.settled() => {
                log::info!("power demo: dashboard");
                runner.redraw(|app| ui::gallery::show(app, ui::View::Dashboard));
                self.script = Script::Dashboard(Instant::now());
            }
            Script::Dashboard(since) if runner.settled() && since.elapsed() >= DEMO_DASHBOARD => {
                log::info!("power demo: empty screen");
                runner.redraw(|app| ui::gallery::show(app, ui::View::BatteryEmpty));
                self.demo = Demo::Drawing;
                self.script = Script::Empty;
            }
            Script::Empty if matches!(self.demo, Demo::Off) => {
                self.script = Script::Back(Instant::now());
            }
            Script::Back(since) if runner.settled() && since.elapsed() >= DEMO_DASHBOARD => {
                log::info!("power demo: done");
                self.script = Script::Done;
            }
            _ => {}
        }
    }

    fn wake(&mut self, runner: &mut Runner<ui::App, Device>) {
        sleep::leave(runner);
        self.demo = Demo::Off;
    }

    /// Whether the controller can be drawn to. A page turn while the demo has the controller
    /// off is ignored: the page would be drawn to an unpowered chip.
    pub fn draws(&self) -> bool {
        !matches!(self.demo, Demo::Asleep(_))
    }

    /// How long the loop may wait with nothing to do.
    pub fn wait(&self) -> Duration {
        match self.demo {
            #[cfg(not(feature = "power-demo"))]
            Demo::Off => Duration::from_secs(1),
            #[cfg(feature = "power-demo")]
            Demo::Off if matches!(self.script, Script::Done) => Duration::from_secs(1),
            _ => Duration::from_millis(100),
        }
    }
}
