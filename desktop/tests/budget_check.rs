//! Runs `scripts/budget-check.sh` on a small invented log, so the way it reads and compares
//! numbers is held in place: measures once compared as strings, and 65055 sorted after 145723.

use std::path::Path;
use std::process::{Command, Output};

fn run(args: &[&str], budget: Option<&str>) -> Option<Output> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut cmd = Command::new("sh");
    cmd.arg(dir.join("../scripts/budget-check.sh")).args(args);
    if let Some(name) = budget {
        cmd.env("BUDGET", dir.join("tests/budget-check").join(name));
    }
    match cmd.output() {
        Ok(out) => Some(out),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => panic!("sh failed to start: {e}"),
    }
}

fn log() -> String {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/budget-check/bench.log");
    dir.to_str().expect("a UTF-8 path").to_string()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn measures_compare_as_numbers() {
    let Some(out) = run(&["--measure", &log()], None) else {
        return;
    };
    assert!(out.status.success(), "stderr: {}", text(&out.stderr));
    assert_eq!(
        text(&out.stdout),
        "device.pure.reduce_us 7000\n\
         device.page.text.cold_us 310000\n\
         device.page.text.warm_us 210000\n\
         device.load.whole_ms 450\n\
         device.page.text.turn_ms 1001\n\
         device.internal_ram.lowest_free_bytes 65055\n\
         device.psram.lowest_free_bytes 999999\n"
    );
}

#[test]
fn a_log_within_the_budget_passes() {
    let Some(out) = run(&[&log()], Some("pass.budget")) else {
        return;
    };
    assert!(out.status.success(), "stderr: {}", text(&out.stderr));
    assert_eq!(text(&out.stdout), "perf budget: ok\n");
}

#[test]
fn a_floor_past_the_measure_fails() {
    let Some(out) = run(&[&log()], Some("floor.budget")) else {
        return;
    };
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        text(&out.stderr),
        "error: device.internal_ram.lowest_free_bytes: budget at least 70000, measured 65055.\n"
    );
}

#[test]
fn a_line_twice_in_the_budget_fails() {
    let Some(out) = run(&[&log()], Some("twice.budget")) else {
        return;
    };
    assert_eq!(out.status.code(), Some(1));
    assert!(
        text(&out.stderr)
            .contains("error: device.page.text.turn_ms is in firmware/perf-budget twice."),
        "stderr: {}",
        text(&out.stderr)
    );
}

#[test]
fn a_measure_with_no_budget_line_fails() {
    let Some(out) = run(&[&log()], Some("missing.budget")) else {
        return;
    };
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        text(&out.stderr),
        "error: device.page.text.cold_us is measured and has no line in firmware/perf-budget.\n"
    );
}
