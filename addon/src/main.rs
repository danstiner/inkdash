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

use addon::ha;
use addon::options::Options;
use addon::server::{self, Timing};
use addon::{home, shape};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use protocol::Secret;
use tokio::net::TcpListener;
use tokio::sync::watch;

/// Power settings, to tune later.
const TIMING: Timing = Timing {
    heartbeat_every: Duration::from_secs(10 * 60),
    // Above the device's idle ping and the wait for its pong.
    quiet_limit: Duration::from_secs(5 * 60),
    upgrade_within: Duration::from_secs(10),
};

const DEFAULT_PORT: u16 = 8766;

struct Args {
    options: PathBuf,
    data: PathBuf,
    ha_url: String,
    /// A file with the time zone, in place of Home Assistant.
    home: Option<PathBuf>,
    port: u16,
}

fn parse_args(mut args: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut out = Args {
        options: "/data/options.json".into(),
        data: "/data".into(),
        ha_url: ha::DEFAULT_URL.into(),
        home: None,
        port: DEFAULT_PORT,
    };
    while let Some(arg) = args.next() {
        let value = args.next().ok_or_else(|| format!("{arg} needs a value"))?;
        match arg.as_str() {
            "--options" => out.options = value.into(),
            "--data" => out.data = value.into(),
            "--ha-url" => out.ha_url = value,
            "--home" => out.home = Some(value.into()),
            "--port" => out.port = value.parse().map_err(|_| "--port needs a port number")?,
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
    let supervisor = match &args.home {
        Some(_) => None,
        None => Some(
            std::env::var("SUPERVISOR_TOKEN")
                .ok()
                .filter(|t| !t.is_empty())
                .map(Secret::new)
                .ok_or(
                    "SUPERVISOR_TOKEN is not set or empty; for a run off Home Assistant, \
                     set it in the environment and pass --ha-url, or pass --home",
                )?,
        ),
    };
    let fixed = match &args.home {
        Some(path) => {
            let text = std::fs::read_to_string(path)
                .map_err(|e| format!("cannot read the home file {}: {e}", path.display()))?;
            Some(home::read(&text)?)
        }
        None => None,
    };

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
    let runtime = addon::runtime().map_err(|e| format!("cannot start the runtime: {e}"))?;
    let outcome = runtime.block_on(async {
        let listener = TcpListener::bind(("0.0.0.0", args.port))
            .await
            .map_err(|e| format!("cannot listen on port {}: {e}", args.port))?;
        println!("listening on port {}", args.port);
        let (home_tx, home_rx) = watch::channel(fixed.clone().unwrap_or_default());
        let (states, _entities) = watch::channel(ha::states::States::default());
        let (zone_tx, zone_rx) = watch::channel(TimeZone::UTC);
        let (state_tx, state_rx) = watch::channel(None);
        let option = options.device_token;
        let mut serving = Box::pin(server::serve(
            listener,
            move |_, token| server::token_matches(&option, token),
            state_rx,
            move || shape::context(&zone_rx.borrow(), Timestamp::now()),
            TIMING,
        ));
        let mut shaping = Box::pin(home::run(home_rx, zone_tx, state_tx, Timestamp::now));
        // No entity is wanted yet, so there is no subscription.
        let mut client = Box::pin(async {
            match supervisor {
                Some(token) => {
                    let ended = ha::run(&args.ha_url, token, home_tx, states, Vec::new()).await;
                    format!("the Home Assistant client ended: {ended:?}")
                }
                // Kept, so the home file stays the home.
                None => std::future::pending().await,
            }
        });
        while !stop.load(Ordering::Relaxed) {
            tokio::select! {
                ended = &mut client => return Err(ended),
                e = &mut serving => return Err(format!("the server ended: {e}")),
                () = &mut shaping => return Err("the shaping ended".into()),
                () = tokio::time::sleep(Duration::from_millis(50)) => {}
            }
        }
        Ok(())
    });
    outcome?;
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
