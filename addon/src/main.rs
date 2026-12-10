//! The inkDash add-on.

#![forbid(unsafe_code)]

// Release builds must not compile in trace lines: see the `log` feature in Cargo.toml.
#[cfg(not(debug_assertions))]
const _: () = assert!(log::STATIC_MAX_LEVEL as usize <= log::LevelFilter::Debug as usize);

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use addon::ha::{self, House};
use addon::options::Options;
use protocol::Secret;

struct Args {
    options: PathBuf,
    data: PathBuf,
    ha_url: String,
}

fn parse_args(mut args: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut out = Args {
        options: "/data/options.json".into(),
        data: "/data".into(),
        ha_url: ha::DEFAULT_URL.into(),
    };
    while let Some(arg) = args.next() {
        let value = args.next().ok_or_else(|| format!("{arg} needs a value"))?;
        match arg.as_str() {
            "--options" => out.options = value.into(),
            "--data" => out.data = value.into(),
            "--ha-url" => out.ha_url = value,
            other => return Err(format!("unknown argument {other}")),
        }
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

/// Prints log lines to stderr, where the add-on's log shows them.
struct StderrLog;

impl log::Log for StderrLog {
    fn enabled(&self, meta: &log::Metadata) -> bool {
        meta.level() <= log::max_level()
    }
    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            eprintln!("{}: {}", record.level(), record.args());
        }
    }
    fn flush(&self) {}
}

fn run() -> Result<(), String> {
    let args = parse_args(std::env::args().skip(1))?;
    let options = Options::read(&args.options)?;
    // Only the environment carries the Supervisor's token; no flag takes a secret.
    let supervisor = std::env::var("SUPERVISOR_TOKEN")
        .ok()
        .filter(|t| !t.is_empty())
        .map(Secret::new)
        .ok_or(
            "SUPERVISOR_TOKEN is not set or empty; for a run off Home Assistant, \
             set it in the environment and pass --ha-url",
        )?;

    println!(
        "inkdash-addon {} (protocol {})",
        env!("CARGO_PKG_VERSION"),
        protocol::CURRENT
    );
    println!("options: device_token set ({:?})", options.device_token);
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
    log::set_logger(&StderrLog).map_err(|e| e.to_string())?;
    log::set_max_level(log::LevelFilter::Info);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .map_err(|e| format!("cannot start the runtime: {e}"))?;
    let (house, _watch) = tokio::sync::watch::channel(House::default());
    let (states, _entities) = tokio::sync::watch::channel(ha::states::States::default());
    let outcome = runtime.block_on(async {
        // No entity is asked for yet: the subscription starts with the first that is.
        let wanted = Vec::new();
        let mut client = Box::pin(ha::run(&args.ha_url, supervisor, house, states, wanted));
        while !stop.load(Ordering::Relaxed) {
            if let Ok(ended) = tokio::time::timeout(Duration::from_millis(50), &mut client).await {
                return Some(ended);
            }
        }
        None
    });
    if let Some(ended) = outcome {
        return Err(format!("the Home Assistant client ended: {ended:?}"));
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
