//! The cases that need Slint: a draw split into its parts, a page turn, a small change, a
//! page's looks.
//!
//! Call `ui::fonts::install()` on the calling thread first, and run these on it, not on a test
//! harness's thread.

use std::borrow::Cow;
use std::cell::RefCell;
use std::hint::black_box;
use std::io;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use render::{E1003, Pipeline, Surface, Work, Zones};
use slint::ComponentHandle;
use ui::{App, View};

use crate::Sample;

const SCREEN: u64 = E1003.width as u64 * E1003.height as u64;
/// The fourth square of the touch sizes' first column: one box to tick.
const BOX: usize = 5;

fn name(parts: &[&str]) -> String {
    parts.join("/")
}

fn show(view: View) -> App {
    let app = ui::app();
    app.set_view(view);
    app.show().expect("the window shows");
    app
}

/// Hides `app`: a shown component lives until its window is hidden, however it is dropped.
fn hide(app: &App) {
    app.hide().expect("the window hides");
}

fn boxes() -> App {
    let app = ui::app();
    app.show_touch_sizes();
    app.show().expect("the window shows");
    app
}

fn sample(name: impl Into<Cow<'static, str>>, units: u64, mut us: Vec<u64>) -> Sample {
    us.sort_unstable();
    Sample {
        name: name.into(),
        best_us: us[0],
        median_us: us[us.len() / 2],
        runs: us.len() as u32,
        units,
        unit: "px",
    }
}

/// Runs `setup`, then times `f`, `runs` times after one unmeasured round.
fn timed(
    name: impl Into<Cow<'static, str>>,
    runs: u32,
    mut setup: impl FnMut(),
    mut f: impl FnMut(),
) -> Sample {
    let us = (0..=runs.max(1))
        .map(|_| {
            setup();
            let start = Instant::now();
            black_box(&mut f)();
            start.elapsed().as_micros() as u64
        })
        .skip(1)
        .collect();
    sample(name, SCREEN, us)
}

/// The profiled parts of one run: its time as `Instant` saw it, and what each part took of it.
#[cfg(feature = "profile")]
struct Split {
    us: u64,
    parts: profile::Report,
}

/// Runs `f` with the timers on.
#[cfg(feature = "profile")]
fn profiled(f: impl FnOnce()) -> Split {
    profile::start();
    let start = Instant::now();
    f();
    let us = start.elapsed().as_micros() as u64;
    Split {
        us,
        parts: profile::stop(),
    }
}

/// The fastest of `runs` profiled runs of `f`, each after `setup`.
#[cfg(feature = "profile")]
fn best_split(runs: u32, mut setup: impl FnMut(), mut f: impl FnMut()) -> Split {
    setup();
    f();
    (0..runs.max(1))
        .map(|_| {
            setup();
            profiled(&mut f)
        })
        .min_by_key(|s| s.us)
        .expect("at least one run")
}

/// Two lines for a profiled run: the time of each part, and the work behind them. `other` is
/// what no part holds. Every guard reads the clock twice, so the parts carry their own cost.
#[cfg(feature = "profile")]
fn split_lines(what: &str, s: &Split, count: &mut dyn FnMut(String)) {
    use profile::Part;
    let part = |p: Part| format!("{} {}", p.name(), s.parts.us(p));
    let names: Vec<String> = profile::PARTS.iter().map(|&p| part(p)).collect();
    count(format!(
        "bench [{what} split]: total {} us: {}, other {} us",
        s.us,
        names.join(", "),
        s.us.saturating_sub(s.parts.total_us()),
    ));
    count(format!(
        "bench [{what} split counts]: shape {} runs {} bytes, wrap {} runs, glyph {} looked up, \
         raster {} drawn, blend {} lines, {} guards",
        s.parts.calls(Part::Shape),
        s.parts.bytes,
        s.parts.calls(Part::Wrap),
        s.parts.calls(Part::Glyph),
        s.parts.calls(Part::Raster),
        s.parts.calls(Part::Blend),
        s.parts.guards(),
    ));
}

/// What one guard costs: the clock read twice and the bookkeeping, in nanoseconds.
#[cfg(feature = "profile")]
fn guard_cost(count: &mut dyn FnMut(String)) {
    const N: u64 = 20_000;
    let split = profiled(|| {
        for _ in 0..N {
            drop(black_box(profile::enter(profile::Part::Blend)));
        }
    });
    count(format!(
        "bench [profile guard]: {} ns each",
        split.us * 1000 / N
    ));
}

fn counted(what: &str, before: Work, after: Work, updates: usize) -> String {
    format!(
        "bench [{what} counts]: {} walks, {} of the whole scene, {} lines blended, \
         {} px reduced, {updates} results",
        after.walks - before.walks,
        after.whole - before.whole,
        after.lines - before.lines,
        after.pixels - before.pixels,
    )
}

/// Every case that needs Slint. `stack` is the stack, in bytes, of the fresh threads the cold
/// draws run on, and `cold_done` runs at the end of each, on its thread. `report` gets each
/// timing; `count` the work behind a page turn, a small change and a page's looks. Returns how
/// many times a spawn had to wait to be tried again, and fails only if a thread can't be spawned.
///
/// The cases that hold a pipeline's frames come before the draws, whose leftovers would break
/// up a small heap.
pub fn slint(
    runs: u32,
    stack: usize,
    cold_done: fn(),
    report: &mut dyn FnMut(Sample),
    count: &mut dyn FnMut(String),
) -> io::Result<u32> {
    let views = ui::views();
    let mut waits = 0;
    warm_caches(views);
    #[cfg(feature = "profile")]
    guard_cost(count);
    for (i, &(page, view)) in views.iter().enumerate() {
        let before = views[(i + views.len() - 1) % views.len()].1;
        turn(page, before, view, runs, report, count);
    }
    change(runs, report, count);
    for &(page, view) in views {
        looks(page, view, runs, report, count);
    }
    for &(page, view) in views {
        draws(
            page,
            view,
            runs,
            (stack, cold_done),
            &mut waits,
            report,
            count,
        )?;
    }
    Ok(waits)
}

/// Draws every page once, to nowhere. What Slint and the renderer keep for the text lands in
/// the heap now, in one place, while no frame is held: on a device with little memory the
/// screen-sized frames then find the room in one piece.
fn warm_caches(views: &[(&str, View)]) {
    let zones = Zones::default();
    for &(_, view) in views {
        let (surface, app) = Surface::new(E1003, || show(view));
        surface.draw(&[E1003.screen()], &zones, |_, _, levels| {
            black_box(levels);
        });
        hide(&app);
    }
}

/// Spawns `f` on a thread of `stack` bytes. A finished thread's stack goes back to a small
/// heap only once the idle task has run, so a spawn that fails is tried again for a second.
fn spawn<T: Send + 'static>(
    stack: usize,
    waits: &mut u32,
    f: impl FnOnce() -> T + Send + 'static,
) -> io::Result<thread::JoinHandle<T>> {
    let f = Arc::new(Mutex::new(Some(f)));
    let mut tries = 0;
    loop {
        let f = Arc::clone(&f);
        let spawned = thread::Builder::new().stack_size(stack).spawn(move || {
            let f = f.lock().expect("the closure is not shared").take();
            f.expect("a thread that did not spawn did not run")()
        });
        match spawned {
            Err(_) if tries < 100 => {
                tries += 1;
                *waits += 1;
                thread::sleep(Duration::from_millis(10));
            }
            spawned => return spawned,
        }
    }
}

/// A draw of `view` on a fresh thread, a new component, and the same component; and the parts
/// of the last: the walk, the blending, and the rest.
fn draws(
    page: &str,
    view: View,
    runs: u32,
    (stack, cold_done): (usize, fn()),
    waits: &mut u32,
    report: &mut dyn FnMut(Sample),
    count: &mut dyn FnMut(String),
) -> io::Result<()> {
    let zones = Zones::default();
    let cold = (0..runs.clamp(1, 5))
        .map(|_| {
            spawn(stack, waits, move || {
                ui::fonts::install().expect("fonts install on a new thread");
                let (surface, app) = Surface::new(E1003, || show(view));
                let start = Instant::now();
                black_box(surface.render(&zones));
                let us = start.elapsed().as_micros() as u64;
                hide(&app);
                cold_done();
                us
            })
            .map(|cold| cold.join().expect("the cold draw finished"))
        })
        .collect::<io::Result<_>>()?;
    report(sample(name(&["draw", page, "cold"]), SCREEN, cold));
    // One more cold draw, with the timers on, so they do not touch the times above.
    #[cfg(feature = "profile")]
    {
        let split = spawn(stack, waits, move || {
            ui::fonts::install().expect("fonts install on a new thread");
            let (surface, app) = Surface::new(E1003, || show(view));
            let split = profiled(|| {
                black_box(surface.render(&zones));
            });
            hide(&app);
            cold_done();
            split
        })?
        .join()
        .expect("the cold draw finished");
        split_lines(&format!("draw/{page}/cold"), &split, count);
    }
    report(timed(
        name(&["draw", page, "layout"]),
        runs,
        || {},
        || {
            let (surface, app) = Surface::new(E1003, || show(view));
            black_box(surface.render(&zones));
            hide(&app);
        },
    ));
    let (surface, app) = Surface::new(E1003, || show(view));
    let warm = timed(
        name(&["draw", page, "warm"]),
        runs,
        || {},
        || {
            black_box(surface.render(&zones));
        },
    );
    #[cfg(feature = "profile")]
    {
        let split = best_split(
            runs,
            || {},
            || {
                black_box(surface.render(&zones));
            },
        );
        split_lines(&format!("draw/{page}/warm"), &split, count);
    }
    let prep = timed(
        name(&["draw", page, "prep"]),
        runs,
        || {},
        || surface.probe_walk(),
    );
    let blended = timed(
        name(&["draw", page, "blend+prep"]),
        runs,
        || {},
        || surface.probe_blend(|_, _, _| {}),
    );
    // Within 10 %: the walk is part of the blend probe, which is part of a draw.
    let within = |part: u64, whole: u64| part * 10 <= whole * 11;
    let verdict = if within(prep.best_us, blended.best_us) && within(blended.best_us, warm.best_us)
    {
        "consistent"
    } else {
        "inconsistent"
    };
    count(format!(
        "bench [draw/{page}/parts]: {verdict}: walk {} us, walk+blend {} us, warm {} us",
        prep.best_us, blended.best_us, warm.best_us,
    ));
    hide(&app);
    for s in [warm, prep, blended] {
        report(s);
    }
    Ok(())
}

/// `redraw` to `view` from the page before it.
fn turn(
    page: &str,
    before: View,
    view: View,
    runs: u32,
    report: &mut dyn FnMut(Sample),
    count: &mut dyn FnMut(String),
) {
    let zones = Zones::default();
    let mut first = Pipeline::new(E1003, ui::INK_BLEED, move || show(before));
    first.first(&zones);
    let pipe = RefCell::new(first);
    let sample = timed(
        name(&["turn", page]),
        runs,
        || {
            pipe.borrow_mut().redraw(|app| app.set_view(before), &zones);
        },
        || {
            black_box(pipe.borrow_mut().redraw(|app| app.set_view(view), &zones));
        },
    );
    report(sample);
    #[cfg(feature = "profile")]
    {
        let split = best_split(
            runs,
            || {
                pipe.borrow_mut().redraw(|app| app.set_view(before), &zones);
            },
            || {
                black_box(pipe.borrow_mut().redraw(|app| app.set_view(view), &zones));
            },
        );
        split_lines(&format!("turn/{page}"), &split, count);
    }
    let mut pipe = pipe.into_inner();
    pipe.redraw(|app| app.set_view(before), &zones);
    let (start, draws) = (pipe.work(), pipe.draws());
    let updates = pipe.redraw(|app| app.set_view(view), &zones).len();
    count(counted(
        &format!("turn/{page}"),
        start,
        pipe.work(),
        updates,
    ));
    assert_eq!(pipe.draws(), draws + 1);
    hide(pipe.next());
}

/// One box ticked: through the pipeline, and as one tracked area on a surface.
fn change(runs: u32, report: &mut dyn FnMut(Sample), count: &mut dyn FnMut(String)) {
    let zones = Zones::default();
    let (x, y, w, h) = ui::target_rect(BOX);
    let (at_x, at_y) = (x + w / 2, y + h / 2);
    let mut pipe = Pipeline::new(E1003, ui::INK_BLEED, boxes);
    pipe.first(&zones);
    report(timed(
        "change/checkbox",
        runs,
        || {},
        || {
            pipe.tap(at_x, at_y);
            black_box(pipe.advance(|_| {}, &zones));
        },
    ));
    let start = pipe.work();
    pipe.tap(at_x, at_y);
    let updates = pipe.advance(|_| {}, &zones).len();
    count(counted("change/checkbox", start, pipe.work(), updates));
    // One frame at a time on the device: the pipeline goes before the surface comes.
    hide(pipe.next());
    drop(pipe);

    let (surface, app) = Surface::tracking(E1003, boxes);
    surface.settle();
    report(timed(
        "area/tracking",
        runs,
        || {},
        || {
            tracked_draw(&surface, at_x, at_y, &zones);
        },
    ));
    let start = surface.work();
    tracked_draw(&surface, at_x, at_y, &zones);
    count(counted("area/tracking", start, surface.work(), 1));
    // The partial walks a small change makes, through the surface alone: a control to tell
    // where code lands from what a change costs.
    report(timed(
        "tap/walk",
        runs,
        || {},
        || {
            surface.tap(at_x, at_y);
            black_box(surface.render_changed(&zones));
        },
    ));
    let start = surface.work();
    surface.tap(at_x, at_y);
    let areas = surface.render_changed(&zones).len();
    count(counted("tap/walk", start, surface.work(), areas));
    hide(&app);
}

/// A tap, then the changed areas drawn as `Pipeline::advance` does: on the grid, in one pass.
fn tracked_draw(surface: &Surface, x: u16, y: u16, zones: &Zones) {
    surface.tap(x, y);
    let areas: Vec<_> = (surface.changed_areas().iter())
        .map(|a| a.aligned(&E1003))
        .collect();
    surface.draw_near(&areas, ui::INK_BLEED, zones, |_, _, levels| {
        black_box(levels);
    });
}

/// Every control's looks on `view`.
fn looks(
    page: &str,
    view: View,
    runs: u32,
    report: &mut dyn FnMut(Sample),
    count: &mut dyn FnMut(String),
) {
    let zones = Zones::default();
    let mut pipe = Pipeline::new(E1003, ui::INK_BLEED, move || show(view));
    pipe.first(&zones);
    let controls = ui::controls(pipe.next());
    if controls.is_empty() {
        hide(pipe.next());
        return;
    }
    report(timed(
        name(&["looks", page]),
        runs,
        || {},
        || {
            black_box(pipe.looks(&controls));
        },
    ));
    let start = pipe.work();
    let made = pipe.looks(&controls).iter().flatten().count();
    count(counted(&format!("looks/{page}"), start, pipe.work(), made));
    hide(pipe.next());
}
