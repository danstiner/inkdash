//! Every `log` call in the firmware names its subsystem with `target:`, one of the labels in
//! `firmware/src/logger.rs`. A call that forgets would print its module path.

use std::fs;
use std::path::{Path, PathBuf};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/..");
const MACROS: [&str; 5] = ["error", "warn", "info", "debug", "trace"];

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// The strings of the `LABELS` constant in `source`.
fn labels(source: &str) -> Vec<String> {
    let logger = fs::read_to_string(format!("{ROOT}/{source}")).unwrap();
    let list = logger.split("const LABELS: ").nth(1).unwrap();
    let list = list.split("= ").nth(1).unwrap().split("];").next().unwrap();
    list.split('"')
        .skip(1)
        .step_by(2)
        .map(String::from)
        .collect()
}

/// The calls in `dirs` that name no label of `labels`, and how many calls there are.
fn unnamed(dirs: &[&str], labels: &[String]) -> (Vec<String>, usize) {
    let mut files = Vec::new();
    for dir in dirs {
        sources(&Path::new(ROOT).join(dir), &mut files);
    }
    let mut bad = Vec::new();
    let mut calls = 0;
    for file in files {
        let text = fs::read_to_string(&file).unwrap();
        for level in MACROS {
            let start = format!("log::{level}!(");
            for (at, _) in text.match_indices(&start) {
                calls += 1;
                let rest = text[at + start.len()..].trim_start();
                let line = text[..at].matches('\n').count() + 1;
                let named = rest
                    .strip_prefix("target:")
                    .map(|r| r.trim_start())
                    .and_then(|r| r.strip_prefix('"'))
                    .and_then(|r| r.split('"').next());
                match named {
                    Some(label) if labels.iter().any(|l| l == label) => {}
                    other => bad.push(format!(
                        "{}:{line}: target {other:?}",
                        file.strip_prefix(ROOT).unwrap().display()
                    )),
                }
            }
        }
    }
    (bad, calls)
}

#[test]
fn every_firmware_log_call_names_a_known_label() {
    let labels = labels("firmware/src/logger.rs");
    assert!(labels.len() > 10, "found no labels in logger.rs");
    let (bad, calls) = unnamed(&["firmware/src", "crates/link/src"], &labels);
    assert!(
        calls > 100,
        "found only {calls} log calls: has the scan broken?"
    );
    assert!(
        bad.is_empty(),
        "log calls without a known `target:`:\n{}",
        bad.join("\n")
    );
}
