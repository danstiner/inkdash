//! The inkDash (next) add-on.

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use addon::options::Options;
use protocol::Secret;

struct Args {
    options: PathBuf,
    data: PathBuf,
}

fn parse_args(mut args: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut out = Args {
        options: "/data/options.json".into(),
        data: "/data".into(),
    };
    while let Some(arg) = args.next() {
        let slot = match arg.as_str() {
            "--options" => &mut out.options,
            "--data" => &mut out.data,
            other => return Err(format!("unknown argument {other}")),
        };
        *slot = args
            .next()
            .ok_or_else(|| format!("{arg} needs a value"))?
            .into();
    }
    Ok(out)
}

/// Whether `dir` takes a new file, tried with one that is removed again.
fn writable(dir: &Path) -> bool {
    let probe = dir.join(".inkdash-write-test");
    let ok = std::fs::write(&probe, b"").is_ok();
    let _ = std::fs::remove_file(&probe);
    ok
}

fn run() -> Result<(), String> {
    let args = parse_args(std::env::args().skip(1))?;
    let options = Options::read(&args.options)?;
    // Only the environment carries the Supervisor's token; no flag takes a secret.
    let supervisor = std::env::var("SUPERVISOR_TOKEN")
        .ok()
        .filter(|t| !t.is_empty())
        .map(Secret::new);

    println!(
        "inkdash-addon {} (protocol {})",
        env!("CARGO_PKG_VERSION"),
        protocol::CURRENT
    );
    println!("options: device_token set ({:?})", options.device_token);
    println!(
        "supervisor token: {}",
        if supervisor.is_some() {
            "set"
        } else {
            "not set"
        }
    );
    println!(
        "{}: {}",
        args.data.display(),
        if writable(&args.data) {
            "writable"
        } else {
            "not writable"
        }
    );

    let stop = Arc::new(AtomicBool::new(false));
    signal_hook::flag::register(signal_hook::consts::SIGTERM, Arc::clone(&stop))
        .map_err(|e| format!("cannot handle SIGTERM: {e}"))?;
    signal_hook::flag::register(signal_hook::consts::SIGINT, Arc::clone(&stop))
        .map_err(|e| format!("cannot handle SIGINT: {e}"))?;
    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(50));
    }
    println!("stopping");
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("inkdash-addon: {message}");
            ExitCode::FAILURE
        }
    }
}
