//! Runs a fixed script on the model of the panel's controller and holds what it counts to
//! `firmware/perf-budget`. The script times nothing: it counts what `render` does and reads
//! the model's own clock, so the same code gives the same numbers on any machine.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::Duration;

use render::model::{Command, Model};
use render::{Controller, E1003, Pipeline, Runner, Update, Waveform, Work, Zones, send};
use slint::ComponentHandle;
use ui::View;

const BUDGET: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../firmware/perf-budget");
/// The fifth target of the touch sizes' first column: one checkbox to tick.
const BOX: usize = 5;

fn show(view: View) -> ui::App {
    let app = ui::app();
    app.set_view(view);
    app.show().expect("the window shows");
    app
}

fn boxes() -> ui::App {
    let app = ui::app();
    app.show_touch_sizes();
    app.show().expect("the window shows");
    app
}

fn since(before: Work, after: Work) -> Work {
    Work {
        walks: after.walks - before.walks,
        lines: after.lines - before.lines,
        pixels: after.pixels - before.pixels,
    }
}

fn ms(d: Duration) -> u64 {
    d.as_micros().div_ceil(1000) as u64
}

/// Sends what `updates` hold to the model, which faults on a command the panel would refuse.
fn to_panel(model: &mut Model, updates: &[Update]) {
    for update in updates {
        send(model, update).expect("the model takes the update");
    }
}

/// Raises `name` to `n`: each line holds the worst case of what it counts.
fn worst(seen: &mut BTreeMap<String, u64>, name: &str, n: usize) {
    let slot = seen.entry(name.into()).or_default();
    *slot = (*slot).max(n as u64);
}

/// Every page turned to, then back to the first.
fn turns(seen: &mut BTreeMap<String, u64>, zones: &Zones) {
    let views = ui::views();
    let mut model = Model::new(E1003);
    let mut pipe = Pipeline::new(E1003, ui::INK_BLEED, || show(views[0].1));
    to_panel(&mut model, &[pipe.first(zones)]);
    for &(_, view) in views[1..].iter().chain(&views[..1]) {
        let before = pipe.work();
        let updates = pipe.advance(|app| app.set_view(view), zones);
        let done = since(before, pipe.work());
        worst(seen, "ci.turn.walks", done.walks);
        worst(seen, "ci.turn.pixels_reduced", done.pixels);
        to_panel(&mut model, &updates);
    }
}

/// One checkbox ticked.
fn change(seen: &mut BTreeMap<String, u64>, zones: &Zones) {
    let (x, y, w, h) = ui::target_rect(BOX);
    let mut model = Model::new(E1003);
    let mut pipe = Pipeline::new(E1003, ui::INK_BLEED, boxes);
    to_panel(&mut model, &[pipe.first(zones)]);
    let before = pipe.work();
    pipe.tap(x + w / 2, y + h / 2);
    let updates = pipe.advance(|_| {}, zones);
    assert!(!updates.is_empty(), "the tick changed nothing");
    worst(seen, "ci.change.walks", since(before, pipe.work()).walks);
    to_panel(&mut model, &updates);
}

/// The looks of each control on each page, one control at a time.
fn looks(seen: &mut BTreeMap<String, u64>, zones: &Zones) {
    for &(_, view) in ui::views() {
        let mut pipe = Pipeline::new(E1003, ui::INK_BLEED, move || show(view));
        pipe.first(zones);
        for control in ui::controls(pipe.next()) {
            let before = pipe.work();
            pipe.looks(&[control]);
            worst(seen, "ci.looks.walks", since(before, pipe.work()).walks);
        }
    }
}

/// The whole screen loaded and shown, and touch read between the load's chunks.
fn whole_update(seen: &mut BTreeMap<String, u64>) {
    let mut model = Model::new(E1003);
    let reads = Rc::new(Cell::new(0u64));
    let count = reads.clone();
    model.between = Some(Box::new(move |_| count.set(count.get() + 1)));
    let screen = E1003.screen();
    let update = Update {
        area: screen,
        levels: vec![7; usize::from(screen.w) * usize::from(screen.h)],
        waveform: Waveform::Gc16,
        clear_ghost: false,
    };
    send(&mut model, &update).expect("the model takes the update");
    let loaded: u64 = (model.log.iter())
        .filter_map(|(_, c)| match c {
            Command::Load(a) => Some(u64::from(a.w) * u64::from(a.h)),
            _ => None,
        })
        .sum();
    seen.insert("ci.update.bytes_loaded".into(), loaded);
    // The model's controller commands, not IT8951 words.
    seen.insert("ci.update.commands".into(), model.log.len() as u64);
    seen.insert("ci.update.touch_reads".into(), reads.get());
    seen.insert("ci.update.ms".into(), ms(model.now()));
}

/// One control pressed and released, on the runner: the model's time from the report to `show`.
fn press(seen: &mut BTreeMap<String, u64>) {
    let make = || show(View::Buttons);
    let mut runner = Runner::new(E1003, ui::INK_BLEED, make, ui::controls, Model::new(E1003))
        .expect("the first page shows");
    let control = *ui::controls(runner.next()).first().expect("a control");
    let at = (
        control.tap.x + control.tap.w / 2,
        control.tap.y + control.tap.h / 2,
    );
    runner.controller().log.clear();
    let start = runner.controller().now();
    runner.report(1, Some(at), start);
    runner.step().expect("the model takes the press");
    let shown = (runner.controller().log.iter())
        .find(|(_, c)| matches!(c, Command::Show(..)))
        .expect("the press reached `show`");
    seen.insert("ci.touch_to_show.ms".into(), ms(shown.0 - start));

    // Held for 300 ms, reporting every 10; then lifted and settled.
    let one = Duration::from_millis(1);
    let mut reported = start;
    let mut lifted = false;
    for _ in 0..100_000 {
        if runner.settled() && lifted {
            return;
        }
        let step = runner.step().expect("the model takes the step");
        if step.sent || step.event.is_some() {
            continue;
        }
        runner.controller().wait(one);
        let now = runner.controller().now();
        if now - start >= Duration::from_millis(300) && !lifted {
            lifted = true;
            runner.report(0, None, now);
        } else if !lifted && now - reported >= Duration::from_millis(10) {
            reported = now;
            runner.report(1, Some(at), now);
        } else {
            runner.quiet(one);
        }
    }
    panic!("the press never settled");
}

fn budget() -> BTreeMap<String, u64> {
    let text = std::fs::read_to_string(BUDGET).expect("firmware/perf-budget is missing");
    let mut lines = BTreeMap::new();
    let entries = text
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'));
    for line in entries {
        let (name, value) = line
            .split_once(' ')
            .unwrap_or_else(|| panic!("firmware/perf-budget: no value in {line:?}"));
        let prior = if name.starts_with("ci.") {
            let n = value
                .trim()
                .parse()
                .unwrap_or_else(|_| panic!("firmware/perf-budget: {name} is not a number"));
            lines.insert(name.to_string(), n)
        } else {
            assert!(name.starts_with("device."), "unknown line {name}");
            None
        };
        assert!(prior.is_none(), "firmware/perf-budget: {name} twice");
    }
    lines
}

#[test]
fn the_script_stays_within_the_budget() {
    ui::fonts::install().expect("fonts install");
    let zones = Zones::default();
    let mut seen = BTreeMap::new();
    turns(&mut seen, &zones);
    change(&mut seen, &zones);
    looks(&mut seen, &zones);
    whole_update(&mut seen);
    press(&mut seen);

    let budget = budget();
    let mut problems = Vec::new();
    for name in budget.keys().filter(|n| !seen.contains_key(*n)) {
        problems.push(format!(
            "{name} is in firmware/perf-budget and has no check"
        ));
    }
    for (name, got) in &seen {
        match budget.get(name) {
            None => problems.push(format!("{name} is checked ({got}) and has no budget line")),
            Some(want) if got > want => {
                problems.push(format!("{name}: budget {want}, measured {got}"));
            }
            Some(_) => {}
        }
    }
    assert!(problems.is_empty(), "over budget:\n{}", problems.join("\n"));
}
