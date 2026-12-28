//! The cases that need Slint: a page's cold and warm draw, a small change, a page's looks.
//!
//! Install the fonts on the calling thread first (a cold draw's thread gets the installer passed in), and run these on it, not on a test
//! harness's thread.

use std::borrow::Cow;
use std::hint::black_box;
use std::io;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use render::{E1003, Pipeline, Surface, Work, Zones};
use slint::ComponentHandle;
use ui::dashboard::SAMPLE_MINUTE;
use ui::recipe_page::{Column, Page};
use ui::{App, View};

use crate::Sample;

const SCREEN: u64 = E1003.width as u64 * E1003.height as u64;
/// The fourth square of the touch sizes' first column: one box to tick.
const BOX: usize = 5;
/// The page whose looks are timed: it has the most controls.
const LOOKS: &str = "controls";

fn name(parts: &[&str]) -> String {
    parts.join("/")
}

fn show(view: View) -> App {
    let app = ui::app();
    ui::gallery::show(&app, view);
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
/// what no part holds.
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
        "bench [{what} split counts]: blend {} lines, {} guards",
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

/// Gives Slint the fonts on the calling thread: a cold draw's thread has none of its own.
pub type InstallFonts = fn() -> Result<(), slint::PlatformError>;

/// Each page drawn cold, on a fresh thread of `stack` bytes, then warm. `cold_done` runs at the
/// end of each cold draw, on its thread; `install_fonts` runs first on it; `report` gets each timing. Returns how many times a
/// spawn had to wait to be tried again, and fails only if a thread can't be spawned. A cold
/// draw's thread needs a whole stack of internal RAM in one piece, so a device runs these
/// before anything has broken its heap up; `slint` follows.
pub fn draws_of_pages(
    runs: u32,
    stack: usize,
    install_fonts: InstallFonts,
    cold_done: fn(),
    report: &mut dyn FnMut(Sample),
    #[cfg_attr(not(feature = "profile"), allow(unused))] count: &mut dyn FnMut(String),
) -> io::Result<u32> {
    let views = ui::gallery::views();
    let mut waits = 0;
    #[cfg(feature = "profile")]
    guard_cost(count);
    // Cold first: a thread's stack is a whole block of internal RAM, which drawing a page
    // here, as `warm_caches` does, leaves too broken up on a device.
    let mut cold = Vec::new();
    for &(page, view) in views {
        cold.push(cold_draws(
            page,
            view,
            runs,
            (stack, install_fonts, cold_done),
            &mut waits,
            count,
        )?);
    }
    warm_caches(views);
    for (&(page, view), cold) in views.iter().zip(cold) {
        report(sample(name(&["page", page, "cold"]), SCREEN, cold));
        warm_draws(page, view, runs, report, count);
    }
    Ok(waits)
}

/// The cases that need Slint on this thread: a small change, and a page's looks. `count` gets
/// the work behind each.
pub fn slint(runs: u32, report: &mut dyn FnMut(Sample), count: &mut dyn FnMut(String)) {
    let views = ui::gallery::views();
    rows(runs, report, count);
    change(runs, report, count);
    recipe(runs, report, count);
    minute(runs, report, count);
    // One page's looks: the others make the same call on fewer controls.
    if let Some(&(page, view)) = views.iter().find(|(page, _)| *page == LOOKS) {
        looks(page, view, runs, report, count);
    }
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

/// `runs` draws of `view`, each on a fresh thread.
fn cold_draws(
    #[cfg_attr(not(feature = "profile"), allow(unused))] page: &str,
    view: View,
    runs: u32,
    (stack, install_fonts, cold_done): (usize, InstallFonts, fn()),
    waits: &mut u32,
    #[cfg_attr(not(feature = "profile"), allow(unused))] count: &mut dyn FnMut(String),
) -> io::Result<Vec<u64>> {
    let zones = Zones::default();
    let cold = (0..runs.clamp(1, 5))
        .map(|_| {
            spawn(stack, waits, move || {
                install_fonts().expect("fonts install on a new thread");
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
        .collect::<io::Result<Vec<u64>>>()?;
    // One more cold draw, with the timers on, so they do not touch the times above.
    #[cfg(feature = "profile")]
    {
        let split = spawn(stack, waits, move || {
            install_fonts().expect("fonts install on a new thread");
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
        split_lines(&format!("page/{page}/cold"), &split, count);
    }
    Ok(cold)
}

/// The same component drawn again and again, on this thread.
fn warm_draws(
    page: &str,
    view: View,
    runs: u32,
    report: &mut dyn FnMut(Sample),
    #[cfg_attr(not(feature = "profile"), allow(unused))] count: &mut dyn FnMut(String),
) {
    let zones = Zones::default();
    let (surface, app) = Surface::new(E1003, || show(view));
    report(timed(
        name(&["page", page, "warm"]),
        runs,
        || {},
        || {
            black_box(surface.render(&zones));
        },
    ));
    #[cfg(feature = "profile")]
    {
        let split = best_split(
            runs,
            || {},
            || {
                black_box(surface.render(&zones));
            },
        );
        split_lines(&format!("page/{page}/warm"), &split, count);
    }
    hide(&app);
}

/// One box ticked, through the pipeline.
fn change(runs: u32, report: &mut dyn FnMut(Sample), count: &mut dyn FnMut(String)) {
    let zones = Zones::default();
    let (x, y, w, h) = ui::gallery::target_rect(BOX);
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
    hide(pipe.next());
}

/// The recipe page's two changes, through the pipeline: a wrapped row crossed off or back, and
/// the method turned a page on or back.
fn recipe(runs: u32, report: &mut dyn FnMut(Sample), count: &mut dyn FnMut(String)) {
    let zones = Zones::default();
    let mut pipe = Pipeline::new(E1003, ui::INK_BLEED, || show(View::RecipePage));
    pipe.first(&zones);
    ui::gallery::sample_recipe(|recipe| {
        let mut page = Page::new(pipe.next());
        page.open(pipe.next(), recipe, None);
        let mut forward = false;
        for (name, turn) in [("change/cross-off", false), ("change/column-turn", true)] {
            let mut draw = |pipe: &mut Pipeline<App>| {
                if turn {
                    forward = !forward;
                    page.turn(Column::Steps, forward);
                } else {
                    // The fourth row wraps.
                    page.tick(3);
                }
                page.show(pipe.next(), recipe, None);
                pipe.advance(|_| {}, &zones).len()
            };
            // The first run, which `timed` leaves out, also draws the new page's items.
            report(timed(
                name,
                runs,
                || {},
                || {
                    black_box(draw(&mut pipe));
                },
            ));
            let start = pipe.work();
            let updates = draw(&mut pipe);
            count(counted(name, start, pipe.work(), updates));
        }
    });
    hide(pipe.next());
}

/// The clock's minute on the dashboard: the text, the cuts and the pipeline's step, as the
/// firmware's tick does it. It alternates two minutes of one digit count. Logged only; the
/// `+` keeps it out of the budget.
fn minute(runs: u32, report: &mut dyn FnMut(Sample), count: &mut dyn FnMut(String)) {
    use std::cell::{Cell, RefCell};

    let mut sample = None;
    let mut pipe = Pipeline::new(E1003, ui::INK_BLEED, || {
        let app = ui::app();
        let sample = sample.insert(ui::dashboard::Sample::new(&app));
        ui::gallery::show_with(&app, View::Dashboard, sample);
        app.show().expect("the window shows");
        app
    });
    let mut sample = sample.expect("the first page was made");
    pipe.first(&Zones {
        pictures: &[],
        cut: &ui::cuts(pipe.next()),
    });
    let at = Cell::new(SAMPLE_MINUTE);
    let mut tick = |pipe: &mut Pipeline<App>| {
        at.set(if at.get() == SAMPLE_MINUTE {
            SAMPLE_MINUTE + 1
        } else {
            SAMPLE_MINUTE
        });
        sample.show(pipe.next(), at.get());
        let cut = ui::cuts(pipe.next());
        let zones = Zones {
            pictures: &[],
            cut: &cut,
        };
        pipe.advance(|_| {}, &zones)
    };
    let pipe = RefCell::new(pipe);
    let tick = RefCell::new(&mut tick);
    report(timed(
        "change/minute+",
        runs,
        || {},
        || {
            black_box((tick.borrow_mut())(&mut pipe.borrow_mut()));
        },
    ));
    let mut pipe = pipe.into_inner();
    let start = pipe.work();
    let updates = (tick.borrow_mut())(&mut pipe).len();
    count(counted("change/minute+", start, pipe.work(), updates));
    hide(pipe.next());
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

/// Spike: rows of a list, as texts of mixed length: about half wrap in three grid columns.
const ROW_TEXTS: [&str; 12] = [
    "Olive oil",
    "Unsalted butter, cold and cubed",
    "Call the plumber about the kitchen tap",
    "Carrots",
    "Red wine, a full-bodied one such as a Rioja",
    "Renew the car insurance before Friday",
    "Plain flour, sifted",
    "Short ribs, trimmed",
    "Pick up the dry cleaning and the parcel from the post office",
    "Garlic",
    "Book the dentist",
    "Water the ferns, the fig and the lemon tree",
];

/// One ASCII character's advance in Body Regular, measured through the app once and kept.
struct Advances {
    ascii: [f32; 128],
    space: f32,
}

impl Advances {
    fn new(app: &App) -> Advances {
        let mut ascii = [0.0; 128];
        for (c, advance) in ascii.iter_mut().enumerate().skip(33).take(94) {
            *advance = app.body_secondary_width(&(c as u8 as char).to_string());
        }
        // A space alone may measure as nothing.
        let space = app.body_secondary_width("a a") - 2.0 * ascii[b'a' as usize];
        Advances { ascii, space }
    }

    /// The lines `text` wraps to in `width`, breaking at spaces; None for a text with a
    /// character that is not kept.
    fn lines(&self, text: &str, width: f32) -> Option<u32> {
        let (mut lines, mut line) = (1, 0.0);
        for word in text.split(' ') {
            let mut wide = 0.0;
            for c in word.chars() {
                wide += *self.ascii.get(c as usize).filter(|a| **a > 0.0)?;
            }
            if line > 0.0 && line + self.space + wide > width {
                lines += 1;
                line = wide;
            } else {
                line += if line > 0.0 { self.space } else { 0.0 } + wide;
            }
        }
        Some(lines)
    }
}

/// `f` over `rows` rows: the first pass, then the best of `runs` more.
fn passes(
    name: &'static str,
    rows: u64,
    runs: u32,
    report: &mut dyn FnMut(Sample),
    mut f: impl FnMut(),
) {
    let start = Instant::now();
    black_box(&mut f)();
    let first = start.elapsed().as_micros() as u64;
    let mut again = crate::measure(name, "row", rows, runs, f);
    report(Sample {
        name: format!("{name}/first+").into(),
        best_us: first,
        median_us: first,
        runs: 1,
        units: rows,
        unit: "row",
    });
    again.name = format!("{name}/again+").into();
    report(again);
}

/// Spike: what measuring a list's rows costs, each way, and what drawing them costs.
fn rows(runs: u32, report: &mut dyn FnMut(Sample), count: &mut dyn FnMut(String)) {
    let app = show(View::RecipePage);
    let width = app.global::<ui::RecipePlacement>().get_ingredients_width();
    ui::gallery::sample_recipe(|recipe| {
        let mut page = Page::new(&app);
        let all = (recipe.ingredients.len() + recipe.steps.len()) as u64;
        passes("rows/open", all, runs, report, || {
            page.open(&app, recipe, None)
        });
        let rows = recipe.ingredients.len() as u64;
        passes("rows/ingredient-lines", rows, runs, report, || {
            for row in recipe.ingredients.iter() {
                black_box(app.ingredient_lines(row.quantity, row.text));
            }
        });
        passes(
            "rows/step-lines",
            recipe.steps.len() as u64,
            runs,
            report,
            || {
                for step in recipe.steps.iter() {
                    black_box(app.step_lines(step.text));
                }
            },
        );
    });
    let texts = ROW_TEXTS.len() as u64;
    passes("rows/todo-lines", texts, runs, report, || {
        for text in ROW_TEXTS {
            black_box(app.todo_lines(text, ""));
        }
    });
    passes("rows/width-probe", texts, runs, report, || {
        for text in ROW_TEXTS {
            black_box(app.body_secondary_width(text));
        }
    });
    let start = Instant::now();
    let advances = Advances::new(&app);
    let table = start.elapsed().as_micros();
    passes("rows/own-lines", texts, runs, report, || {
        for text in ROW_TEXTS {
            black_box(advances.lines(text, width));
        }
    });
    // How often the kept advances agree with Slint's own wrapping.
    let same = ROW_TEXTS.iter().filter(|text| {
        let slint = app.ingredient_lines("", text);
        advances.lines(text, width) == Some(slint)
    });
    count(format!(
        "bench [rows/own-lines+ counts]: table of 94 advances in {table} us, {} of {texts} texts wrap as Slint wraps them",
        same.count()
    ));
    // The same over many made-up rows, in three widths.
    const WORDS: [&str; 24] = [
        "olive",
        "oil",
        "unsalted",
        "butter,",
        "cold",
        "and",
        "cubed",
        "a",
        "full-bodied",
        "Rioja",
        "(optional)",
        "2",
        "tbsp",
        "finely",
        "chopped",
        "flat-leaf",
        "parsley",
        "WiFi",
        "Tuesday's",
        "appointment",
        "to",
        "the",
        "post",
        "office",
    ];
    let (mut seed, mut made, mut agree, mut over, mut under) = (7u32, 0, 0, 0, 0);
    for width in [width, width * 0.75, width * 1.3] {
        for _ in 0..400 {
            let mut next = || {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                (seed >> 16) as usize
            };
            let words = 1 + next() % 12;
            let text: Vec<&str> = (0..words).map(|_| WORDS[next() % WORDS.len()]).collect();
            let text = text.join(" ");
            app.set_lines_probe_width(width);
            let slint = app.ingredient_lines("", &text);
            // `ingredient_lines` sets the column's width: measure in this one.
            let slint = {
                app.set_lines_probe_width(width);
                let types = app.global::<ui::Type>();
                let pitch = types.get_natural_line() * types.get_body_regular().size;
                let _ = slint;
                (app.get_ingredient_probe_height() / pitch).round() as u32
            };
            let own = advances.lines(&text, width).unwrap_or(0);
            made += 1;
            match own.cmp(&slint) {
                std::cmp::Ordering::Equal => agree += 1,
                std::cmp::Ordering::Greater => over += 1,
                std::cmp::Ordering::Less => under += 1,
            }
        }
    }
    count(format!(
        "bench [rows/own-lines+ corpus]: {agree} of {made} agree, {over} a line over, {under} a line under"
    ));
    hide(&app);

    let zones = Zones::default();
    let (surface, app) = Surface::new(E1003, || {
        let app = ui::app();
        app.set_view(View::RowSpike);
        let rows: Vec<slint::SharedString> = ROW_TEXTS.iter().map(|t| (*t).into()).collect();
        app.set_spike_rows(slint::ModelRc::new(slint::VecModel::from(rows)));
        app.show().expect("the window shows");
        app
    });
    let modes = [
        (0, "rows-draw/wrap-marked+"),
        (3, "rows-draw/wrap-plain+"),
        (1, "rows-draw/one-line-elided+"),
        (2, "rows-draw/one-line-clipped+"),
    ];
    for (mode, name) in modes {
        app.set_spike_mode(mode);
        let mut sample = crate::measure(name, "row", texts, runs, || {
            black_box(surface.render(&zones));
        });
        sample.name = name.into();
        report(sample);
    }
    hide(&app);
}
