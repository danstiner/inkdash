//! Tests `golden::run` and `golden!` end to end. With GOLDEN_CHILD set this binary is the
//! runner under test; otherwise it re-runs itself as that child and checks how it exits.

use golden::{Case, Image, Mode, check, eq, golden};
use std::path::{Path, PathBuf};
use std::process::{self, Command, Output};
use std::sync::OnceLock;
use std::thread::{self, ThreadId};

static MAIN: OnceLock<ThreadId> = OnceLock::new();

/// The image `tests/goldens/ok.png` holds.
fn fixture() -> Image {
    Image {
        width: 2,
        height: 2,
        grey: vec![0, 85, 170, 255],
    }
}

fn goldens() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/goldens")
}

fn scratch() -> PathBuf {
    PathBuf::from(std::env::var("GOLDEN_DIR").unwrap())
}

fn child(scenario: &str) -> ! {
    MAIN.set(thread::current().id()).unwrap();
    let (dir, cases) = match scenario {
        "files" => (
            scratch(),
            vec![Case::new("case", || {
                check(
                    &fixture(),
                    &scratch().join("ok.png"),
                    &scratch().join("out"),
                    Mode::Check,
                )
            })],
        ),
        "golden" => (
            goldens(),
            vec![Case::new("case", || golden!(fixture(), "ok"))],
        ),
        "changed" => (
            goldens(),
            vec![Case::new("case", || golden!(Image::white(2, 2), "ok"))],
        ),
        "thread" => (
            scratch(),
            vec![Case::new("case", || {
                eq(thread::current().id(), *MAIN.get().unwrap())
            })],
        ),
        other => panic!("unknown scenario {other}"),
    };
    golden::run(&dir, cases)
}

fn tmp() -> PathBuf {
    PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
}

/// An empty folder for the scenario, with a copy of the golden when `copy` is set.
fn folder(name: &str, copy: bool) -> PathBuf {
    let d = tmp().join("runner").join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    if copy {
        std::fs::copy(goldens().join("ok.png"), d.join("ok.png")).unwrap();
    }
    d
}

fn run_child(scenario: &str, dir: &Path, args: &[&str], env: &[(&str, &str)]) -> Output {
    Command::new(std::env::current_exe().unwrap())
        .args(args)
        .env("GOLDEN_CHILD", scenario)
        .env("GOLDEN_DIR", dir)
        .env_remove("UPDATE_GOLDENS")
        .env_remove("CI")
        .envs(env.iter().copied())
        .output()
        .unwrap()
}

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

fn expect(failures: &mut Vec<String>, name: &str, ok: bool, o: &Output) {
    println!("{name} ... {}", if ok { "ok" } else { "FAILED" });
    if !ok {
        failures.push(format!("{name}: {:?}\n{}", o.status.code(), text(o)));
    }
}

fn main() {
    if let Ok(scenario) = std::env::var("GOLDEN_CHILD") {
        child(&scenario);
    }
    let mut failures = Vec::new();

    let o = run_child("files", &folder("used", true), &[], &[]);
    expect(&mut failures, "all goldens used", o.status.success(), &o);

    let dir = folder("orphan", true);
    std::fs::copy(dir.join("ok.png"), dir.join("orphan.png")).unwrap();
    let o = run_child("files", &dir, &[], &[]);
    let ok = o.status.code() == Some(101) && text(&o).contains("orphan.png");
    expect(&mut failures, "an orphan fails and is listed", ok, &o);
    for args in [&["case"][..], &["--skip", "nothing"]] {
        let o = run_child("files", &dir, args, &[]);
        let name = format!("an orphan is ignored with {args:?}");
        expect(&mut failures, &name, o.status.success(), &o);
    }

    let o = run_child(
        "golden",
        &goldens(),
        &[],
        &[("UPDATE_GOLDENS", "1"), ("CI", "true")],
    );
    let ok = o.status.code() == Some(101) && text(&o).contains("refused");
    expect(&mut failures, "update is refused in CI", ok, &o);

    let out = tmp().join("mismatches");
    let _ = std::fs::remove_dir_all(&out);
    let o = run_child("changed", &goldens(), &[], &[]);
    let ok = o.status.code() == Some(101)
        && out.join("ok.actual.png").exists()
        && out.join("ok.diff.png").exists();
    expect(&mut failures, "a mismatch writes its images", ok, &o);

    let o = run_child("thread", &folder("thread", false), &[], &[]);
    expect(
        &mut failures,
        "cases run on the main thread",
        o.status.success(),
        &o,
    );

    if !failures.is_empty() {
        eprintln!("\n{}", failures.join("\n\n"));
        process::exit(1);
    }
}
