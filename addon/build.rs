use std::process::Command;

/// What goes into the binary, relative to this crate.
const INPUTS: [&str; 5] = [
    "src",
    "build.rs",
    "Cargo.toml",
    "../Cargo.lock",
    "../crates",
];

fn main() {
    println!("cargo:rustc-env=INKDASH_VERSION={}", version());
    // Naming any path turns off cargo's rerun on every package change, so every input is named.
    for path in INPUTS {
        println!("cargo:rerun-if-changed={path}");
    }
    for what in ["HEAD", "index", "refs"] {
        if let Some(path) = git(&["rev-parse", "--git-path", what]) {
            println!("cargo:rerun-if-changed={path}");
        }
    }
}

/// The crate version, the commit's short hash and `-dirty` when an input has changes; the crate
/// version alone when git is not there. The device keeps 24 bytes of it.
fn version() -> String {
    let mut version = env!("CARGO_PKG_VERSION").to_string();
    if let Some(hash) = git(&["rev-parse", "--short=7", "HEAD"]) {
        version.push('+');
        version.push_str(&hash);
        let mut status = vec!["status", "--porcelain", "--"];
        status.extend(INPUTS);
        if git(&status).is_some_and(|changes| !changes.is_empty()) {
            version.push_str("-dirty");
        }
    }
    version
}

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}
