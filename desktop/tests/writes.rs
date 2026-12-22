use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use golden::read_png;

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_desktop"))
        .args(args)
        .output()
        .unwrap()
}

/// A folder under the test's target dir, emptied.
fn empty(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("desktop-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The folder's file names, sorted.
fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// The views whose tests assert on renders and keep no golden.
const NO_GOLDEN: &[&str] = &["cooking.png", "picker.png", "recipe.png"];

#[test]
fn all_writes_every_view_as_its_golden_shows_it() {
    let out = empty("all");
    assert!(run(&["all", out.to_str().unwrap()]).status.success());
    let mut expected: Vec<String> = ui::gallery::views()
        .iter()
        .map(|(name, _)| format!("{name}.png"))
        .collect();
    expected.sort();
    assert_eq!(names(&out), expected);
    let goldens = Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../crates/ui/tests/goldens"
    ));
    // A kept file from an earlier run must not be uploaded as this run's.
    let keep = Path::new(env!("CARGO_TARGET_TMPDIR")).join("mismatches");
    if let Ok(old) = std::fs::read_dir(&keep) {
        for entry in old.flatten() {
            if entry.file_name().to_string_lossy().starts_with("desktop-") {
                std::fs::remove_file(entry.path()).unwrap();
            }
        }
    }
    for file in expected {
        // The views with no golden are checked by the render-and-assert tests of crates/ui.
        if NO_GOLDEN.contains(&file.as_str()) {
            continue;
        }
        let written = read_png(&out.join(&file)).unwrap();
        if written != read_png(&goldens.join(&file)).unwrap() {
            // Kept where CI uploads the golden tests' mismatches, so a render that differs
            // on another platform can be seen.
            std::fs::create_dir_all(&keep).unwrap();
            let kept = keep.join(format!("desktop-{file}"));
            std::fs::copy(out.join(&file), &kept).unwrap();
            panic!(
                "{file} differs from its golden; the render is kept at {}",
                kept.display()
            );
        }
    }
}

#[test]
fn one_view_writes_one_file() {
    let out = empty("one");
    assert!(run(&["type", out.to_str().unwrap()]).status.success());
    assert_eq!(names(&out), ["type.png"]);
}

#[test]
fn an_unknown_view_lists_the_views() {
    let o = run(&["nonsense", empty("unknown").to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(2));
    let said = String::from_utf8_lossy(&o.stderr);
    for (name, _) in ui::gallery::views() {
        assert!(said.contains(name), "{name} not in: {said}");
    }
}

#[test]
fn hashes_prints_each_view_with_its_levels_hash() {
    let o = run(&["hashes"]);
    assert!(o.status.success());
    let said = String::from_utf8_lossy(&o.stdout);
    let lines: Vec<&str> = said.lines().collect();
    assert_eq!(lines.len(), ui::gallery::views().len());
    for ((name, _), line) in ui::gallery::views().iter().zip(&lines) {
        let (said_name, hash) = line.split_once(' ').unwrap();
        assert_eq!(said_name, *name);
        assert_eq!(hash.len(), 8, "{line}");
        assert!(u32::from_str_radix(hash, 16).is_ok(), "{line}");
    }
    assert_eq!(said, String::from_utf8_lossy(&run(&["hashes"]).stdout));
}

/// FNV-1a (32-bit) over the levels of a written page, a byte each, as `Frame::hash`.
fn hash_of(image: &golden::Image) -> u32 {
    let level = |grey: &u8| u32::from(*grey) / 17;
    image
        .grey
        .iter()
        .fold(0x811c_9dc5, |h, g| (h ^ level(g)).wrapping_mul(0x0100_0193))
}

#[test]
fn hashes_are_of_the_pages_the_pngs_show() {
    let out = empty("hashes-and-pngs");
    assert!(run(&["all", out.to_str().unwrap()]).status.success());
    let hashes = String::from_utf8_lossy(&run(&["hashes"]).stdout).into_owned();
    for line in hashes.lines() {
        let (name, hash) = line.split_once(' ').unwrap();
        let drawn = hash_of(&read_png(&out.join(format!("{name}.png"))).unwrap());
        let hash = u32::from_str_radix(hash, 16).unwrap();
        assert_eq!(hash, drawn, "{name}");
    }
}
