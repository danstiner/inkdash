use std::process::Command;

fn main() {
    embuild::espidf::sysenv::output();
    println!("cargo:rustc-env=INKDASH_VERSION={}", version());
    // The version names a commit and whether the tree differs from it.
    for path in ["src", "Cargo.toml", "../crates", "../Cargo.lock"] {
        println!("cargo:rerun-if-changed={path}");
    }
    for what in ["HEAD", "index", "refs"] {
        if let Some(path) = git(&["rev-parse", "--git-path", what]) {
            println!("cargo:rerun-if-changed={path}");
        }
    }
}

/// The crate version, the commit's short hash and `-dirty` when the tree has changes.
/// The app descriptor holds 32 bytes and the OTA API 24.
fn version() -> String {
    let mut version = env!("CARGO_PKG_VERSION").to_string();
    if let Some(hash) = git(&["rev-parse", "--short=7", "HEAD"]) {
        version.push('+');
        version.push_str(&hash);
        if git(&["status", "--porcelain"]).is_some_and(|changes| !changes.is_empty()) {
            version.push_str("-dirty");
        }
    }
    assert!(version.len() <= 24, "version {version} is too long");
    version
}

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}
