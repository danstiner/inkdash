use std::process::Command;

/// What goes into the image, relative to this crate: the crate, its lock, the ESP-IDF config,
/// the partition table, the workspace crates it uses and the patched dependencies.
const INPUTS: [&str; 8] = [
    "src",
    "build.rs",
    "Cargo.toml",
    "Cargo.lock",
    "sdkconfig.defaults",
    "partitions.csv",
    "../crates",
    "../.patched",
];

fn main() {
    embuild::espidf::sysenv::output();
    // `clock.rs` refuses this option; the cfg is only set when the option is.
    println!("cargo:rustc-check-cfg=cfg(esp_idf_libc_time_syscall_use_none)");
    println!("cargo:rustc-env=INKDASH_VERSION={}", version());
    // The version names a commit and whether the tree differs from it. Naming any path turns
    // off cargo's rerun on every package change, so every input is named.
    for path in INPUTS {
        println!("cargo:rerun-if-changed={path}");
    }
    for what in ["HEAD", "index", "refs"] {
        if let Some(path) = git(&["rev-parse", "--git-path", what]) {
            println!("cargo:rerun-if-changed={path}");
        }
    }
}

/// The crate version, the commit's short hash and `-dirty` when an input has changes.
/// The app descriptor holds 32 bytes and the OTA API 24.
fn version() -> String {
    let mut version = env!("CARGO_PKG_VERSION").to_string();
    if let Some(hash) = git(&["rev-parse", "--short=7", "HEAD"]) {
        version.push('+');
        version.push_str(&hash);
        // `.patched` is not in git: its input is the root Cargo.lock and `patches/`, which are.
        let mut status = vec!["status", "--porcelain", "--", "../Cargo.lock", "../patches"];
        status.extend(INPUTS.iter().filter(|p| **p != "../.patched"));
        if git(&status).is_some_and(|changes| !changes.is_empty()) {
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
