//! Runs a fixed script on the model of the panel's controller and holds what it counts to
//! `firmware/perf-budget`. The script times nothing: it counts what `render` does and reads
//! the model's own clock, so the same code gives the same numbers on any machine.

use std::collections::BTreeMap;
use std::time::Duration;

use protocol::UtcMillis;
use render::model::{Command, Model};
use render::{Controller, E1003, Frame, Pipeline, Runner, Update, Waveform, Work, Zones, send};
use slint::ComponentHandle;
use ui::View;
use ui::clock::Widest;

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
        whole: after.whole - before.whole,
        lines: after.lines - before.lines,
        pixels: after.pixels - before.pixels,
    }
}

fn ms(d: Duration) -> u64 {
    d.as_micros().div_ceil(1000) as u64
}

/// Sends what `updates` hold to the model, which faults on a command the panel would refuse.
/// Every update loads its area from `shown`, the pipeline's kept frame.
fn to_panel(model: &mut Model, updates: &[Update], shown: &Frame) {
    for update in updates {
        send(model, update, shown).expect("the model takes the update");
    }
}

/// Raises `name` to `n`: each line holds the worst case of what it counts.
fn worst(seen: &mut BTreeMap<String, u64>, name: &str, n: usize) {
    let slot = seen.entry(name.into()).or_default();
    *slot = (*slot).max(n as u64);
}

/// Every page turned to, then back to the first.
fn turns(seen: &mut BTreeMap<String, u64>, zones: &Zones) {
    let views = ui::gallery::views();
    let mut model = Model::new(E1003);
    let mut pipe = Pipeline::new(E1003, ui::INK_BLEED, || show(views[0].1));
    let first = pipe.first(zones);
    to_panel(&mut model, &[first], pipe.shown());
    for &(_, view) in views[1..].iter().chain(&views[..1]) {
        let before = pipe.work();
        let updates = pipe.redraw(|app| app.set_view(view), zones);
        let done = since(before, pipe.work());
        worst(seen, "ci.screen_redraw.scene_walks", done.whole);
        worst(seen, "ci.screen_redraw.pixels_reduced", done.pixels);
        to_panel(&mut model, &updates, pipe.shown());
    }
}

/// One checkbox ticked.
fn change(seen: &mut BTreeMap<String, u64>, zones: &Zones) {
    let (x, y, w, h) = ui::gallery::target_rect(BOX);
    let mut model = Model::new(E1003);
    let mut pipe = Pipeline::new(E1003, ui::INK_BLEED, boxes);
    let first = pipe.first(zones);
    to_panel(&mut model, &[first], pipe.shown());
    let before = pipe.work();
    pipe.tap(x + w / 2, y + h / 2);
    let updates = pipe.advance(|_| {}, zones);
    assert!(!updates.is_empty(), "the tick changed nothing");
    let done = since(before, pipe.work());
    worst(seen, "ci.checkbox_tick.scene_walks", done.whole);
    worst(seen, "ci.checkbox_tick.part_walks", done.walks - done.whole);
    to_panel(&mut model, &updates, pipe.shown());
}

/// The clock goes from one minute to the next, with the app's cuts: logged, not budgeted.
fn a_minute_tick() {
    let home = ui::dashboard::sample_state();
    let seen = |minute: i64| ui::dashboard::Seen {
        state: Some(&home),
        now: Some(UtcMillis(minute * 60_000)),
        offline: false,
        updating: false,
        battery: None,
    };
    let mut model = Model::new(E1003);
    let mut pipe = Pipeline::new(E1003, ui::INK_BLEED, || show(View::Dashboard));
    let mut widest = Widest::new(pipe.next().measure_clock_digits());
    let mut weather = ui::weather_widget::Shown::new();
    let mut calendars = ui::calendar_widget::Shown::new(pipe.next(), None);
    let minute = 9 * 60 + 41;
    ui::dashboard::show(
        pipe.next(),
        &seen(minute),
        &mut widest,
        &mut weather,
        &mut calendars,
    );
    let cut = ui::cuts(pipe.next());
    let zones = Zones {
        pictures: &[],
        cut: &cut,
    };
    let first = pipe.first(&zones);
    to_panel(&mut model, &[first], pipe.shown());
    let (before, sent) = (pipe.work(), model.log.len());
    ui::dashboard::show(
        pipe.next(),
        &seen(minute + 1),
        &mut widest,
        &mut weather,
        &mut calendars,
    );
    let updates = pipe.advance(|_| {}, &zones);
    assert!(
        updates.iter().all(|u| u.waveform == Waveform::Du),
        "a minute is DU"
    );
    let done = since(before, pipe.work());
    to_panel(&mut model, &updates, pipe.shown());
    eprintln!(
        "a_minute_tick: part_walks {} scene_walks {} controller_commands {}",
        done.walks - done.whole,
        done.whole,
        model.log.len() - sent
    );
}

/// The calendar page's now line moves between 5-minute marks, with events on the page. In the
/// open (10:20 to 10:25) the whole 448 px line shows and every update is DU, and that is what
/// is budgeted. Onto an hour rule (09:55 to 10:00) it is DU too; off it (10:00 to 10:05) the
/// rule is restored, which is the one grey update an hour.
fn a_now_line_move(seen: &mut BTreeMap<String, u64>) {
    let (waveforms, done) = now_line_move((10, 20), (10, 25));
    assert!(
        waveforms.iter().all(|w| *w == Waveform::Du),
        "a now-line move is DU"
    );
    worst(seen, "ci.calendar_now.scene_walks", done.whole);
    worst(seen, "ci.calendar_now.part_walks", done.walks - done.whole);
    let (onto, _) = now_line_move((9, 55), (10, 0));
    assert!(onto.iter().all(|w| *w == Waveform::Du), "onto a rule is DU");
    let (off, _) = now_line_move((10, 0), (10, 5));
    assert_eq!(
        off.iter().filter(|w| **w == Waveform::Gc16).count(),
        1,
        "off a rule is one grey update"
    );
}

/// The waveforms of the updates, and the work, of the page going from the time `from` to `to`
/// (hour, minute) with a calendar whose boxes leave the line showing there.
fn now_line_move(from: (i64, i64), to: (i64, i64)) -> (Vec<Waveform>, Work) {
    use protocol::calendar::{Calendar, DAYS_MAX, Event, Events, When};
    use protocol::{Date, TimeZone, UtcSeconds};

    let day = Date(20_808);
    let at = |(hour, minute): (i64, i64)| {
        UtcSeconds(i64::from(day.0) * 86_400 + hour * 3_600 + minute * 60)
    };
    let timed = |hour, minute, minutes, title| Event {
        when: When::Timed {
            start: at((hour, minute)),
            duration_min: minutes,
        },
        tentative: false,
        title,
    };
    let list = [timed(8, 30, 30, "Standup"), timed(14, 0, 60, "Lunch")];
    let zone = TimeZone {
        offset_s: 0,
        next: None,
    };
    let mut calendar = Calendar {
        date: day,
        days: 4,
        event_counts: [0; DAYS_MAX],
        events: Events::from(&list[..]),
    };
    for i in 0..4 {
        calendar.event_counts[i] = calendar.day_events(i, zone).count() as u16;
    }
    let mut model = Model::new(E1003);
    let mut pipe = Pipeline::new(E1003, ui::INK_BLEED, || show(View::CalendarPage));
    let mut shown = ui::calendar_screen::Shown::new();
    let mut look = |app: &ui::App, now: UtcSeconds| {
        let (room, line) = ui::calendar_screen::room_and_line(app);
        let page = ui::calendar_page::view(Some(&calendar), None, None, &zone, now, room, line)
            .expect("the calendar is fresh");
        shown.update(&page, None);
        shown.apply(app);
    };
    look(pipe.next(), at(from));
    let zones = Zones::default();
    let first = pipe.first(&zones);
    to_panel(&mut model, &[first], pipe.shown());
    let before = pipe.work();
    look(pipe.next(), at(to));
    let updates = pipe.advance(|_| {}, &zones);
    assert!(!updates.is_empty(), "the line did not move");
    let done = since(before, pipe.work());
    to_panel(&mut model, &updates, pipe.shown());
    (updates.iter().map(|u| u.waveform).collect(), done)
}

/// The looks of each control on each page, one control at a time.
fn looks(seen: &mut BTreeMap<String, u64>, zones: &Zones) {
    for &(_, view) in ui::gallery::views() {
        let mut pipe = Pipeline::new(E1003, ui::INK_BLEED, move || show(view));
        pipe.first(zones);
        for control in ui::controls(pipe.next()) {
            let before = pipe.work();
            pipe.looks(&[control]);
            let done = since(before, pipe.work());
            worst(seen, "ci.control_looks.scene_walks", done.whole);
            worst(seen, "ci.control_looks.part_walks", done.walks - done.whole);
        }
    }
}

/// The whole screen loaded and shown.
fn whole_update(seen: &mut BTreeMap<String, u64>) {
    let mut model = Model::new(E1003);
    let screen = E1003.screen();
    let update = Update {
        area: screen,
        waveform: Waveform::Gc16,
        clear_ghost: false,
    };
    send(&mut model, &update, &Frame::new(E1003)).expect("the model takes the update");
    let loaded: u64 = (model.log.iter())
        .filter_map(|(_, c)| match c {
            Command::Load(a) => Some(u64::from(a.w) * u64::from(a.h)),
            _ => None,
        })
        .sum();
    seen.insert("ci.screen_update.pixels_loaded".into(), loaded);
    // The model's controller commands, not IT8951 words.
    seen.insert(
        "ci.screen_update.controller_commands".into(),
        model.log.len() as u64,
    );
    seen.insert("ci.screen_update.model_ms".into(), ms(model.now()));
}

/// One control pressed and released, on the runner: the model's time from the report to `show`.
fn press(seen: &mut BTreeMap<String, u64>) {
    let make = || show(View::Controls);
    let mut runner = Runner::new(
        E1003,
        ui::INK_BLEED,
        make,
        ui::controls,
        ui::cuts,
        Model::new(E1003),
    )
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
    seen.insert(
        "ci.press.touch_to_show_model_ms".into(),
        ms(shown.0 - start),
    );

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
        let n: u64 = value
            .trim()
            .parse()
            .unwrap_or_else(|_| panic!("firmware/perf-budget: {name} is not a number"));
        assert!(
            name.starts_with("ci.") || name.starts_with("device."),
            "unknown line {name}"
        );
        let prior = lines.insert(name.to_string(), n);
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
    a_minute_tick();
    a_now_line_move(&mut seen);

    let budget = budget();
    let mut problems = Vec::new();
    for name in (budget.keys()).filter(|n| n.starts_with("ci.") && !seen.contains_key(*n)) {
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
