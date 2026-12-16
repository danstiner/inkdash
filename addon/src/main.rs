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

use addon::app::{self, Parts, Source};
use addon::ha;
use addon::home;
use addon::offer::Updates;
use addon::options::Options;
use addon::server::Timing;
use addon::update::Offering;
use jiff::Timestamp;
use protocol::Secret;
use tokio::net::TcpListener;

// Power settings, to tune later.
const HEARTBEAT_EVERY: Duration = Duration::from_secs(10 * 60);
/// Must exceed 180 s: the device's 150 s idle ping plus its 30 s wait for the pong.
const QUIET_LIMIT: Duration = Duration::from_secs(5 * 60);
const UPGRADE_WITHIN: Duration = Duration::from_secs(10);

const DEFAULT_PORT: u16 = 8766;
/// The largest clock skew the flag takes, in seconds: a year.
const SKEW_MAX_S: u64 = 366 * 24 * 60 * 60;
/// Where the image holds the release `scripts/addon-bundle.sh` put in the bundle.
const BUNDLED_RELEASE: &str = "/release";

struct Args {
    options: PathBuf,
    data: PathBuf,
    ha_url: String,
    /// A file with the time zone, in place of Home Assistant.
    home: Option<PathBuf>,
    port: u16,
    /// The address to listen on.
    bind: String,
    /// The directory of one build's `app.bin` and locale packs, in place of the bundled one.
    release: Option<PathBuf>,
    /// Seconds added to the time the devices are told, for exercising their clock sync.
    clock_skew_s: Option<i64>,
}

impl Args {
    fn release_dir(&self) -> &Path {
        self.release
            .as_deref()
            .unwrap_or(Path::new(BUNDLED_RELEASE))
    }
}

fn parse_args(mut args: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut out = Args {
        options: "/data/options.json".into(),
        data: "/data".into(),
        ha_url: ha::DEFAULT_URL.into(),
        home: None,
        port: DEFAULT_PORT,
        bind: "0.0.0.0".into(),
        release: None,
        clock_skew_s: None,
    };
    while let Some(arg) = args.next() {
        let value = args.next().ok_or_else(|| format!("{arg} needs a value"))?;
        match arg.as_str() {
            "--options" => out.options = value.into(),
            "--data" => out.data = value.into(),
            "--ha-url" => out.ha_url = value,
            "--home" => out.home = Some(value.into()),
            "--release" => out.release = Some(value.into()),
            "--bind" => out.bind = value,
            "--dev-clock-skew-s" => {
                let skew: i64 = value
                    .parse()
                    .map_err(|_| "--dev-clock-skew-s needs whole seconds")?;
                if skew.unsigned_abs() > SKEW_MAX_S {
                    return Err("--dev-clock-skew-s must be within a year".into());
                }
                out.clock_skew_s = Some(skew);
            }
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

    log::set_logger(&StderrLog).map_err(|e| e.to_string())?;
    log::set_max_level(options.log_level);
    log::info!(
        "inkdash-addon {} (protocol {})",
        addon::server::VERSION,
        protocol::CURRENT
    );
    log::info!(
        "options: device_token set ({:?}), log level {}, updates {}, weather entity {}",
        options.device_token,
        options.log_level,
        options.updates,
        if options.weather_entity.is_some() {
            "set"
        } else {
            "not set"
        }
    );
    if args.home.is_some() && options.weather_entity.is_some() {
        log::warn!("the option weather_entity needs Home Assistant; no weather is sent");
    }
    if let Some(skew) = args.clock_skew_s {
        log::warn!("the clock sent to devices is skewed by {skew} seconds");
    }
    if writable(&args.data) {
        log::info!("{}: writable", args.data.display());
    } else {
        log::warn!("{}: not writable", args.data.display());
    }

    let offering = match options.updates {
        Updates::Off => {
            log::info!("updates are off: no release is read or offered");
            None
        }
        updates => {
            let dir = args.release_dir();
            match addon::release::read(dir) {
                Ok(release) => {
                    log::info!("release: {release}");
                    // Until the house's language is read, the release is offered in English.
                    Some(Offering::new(release, "en".into(), updates))
                }
                Err(problems) => {
                    problems
                        .iter()
                        .for_each(|p| log::error!("release {}: {p}", dir.display()));
                    let n = problems.len();
                    let s = if n == 1 { "" } else { "s" };
                    return Err(format!("the release has {n} problem{s}"));
                }
            }
        }
    };

    let stop = Arc::new(AtomicBool::new(false));
    signal_hook::flag::register(signal_hook::consts::SIGTERM, Arc::clone(&stop))
        .map_err(|e| format!("cannot handle SIGTERM: {e}"))?;
    signal_hook::flag::register(signal_hook::consts::SIGINT, Arc::clone(&stop))
        .map_err(|e| format!("cannot handle SIGINT: {e}"))?;
    let runtime = addon::runtime().map_err(|e| format!("cannot start the runtime: {e}"))?;
    let outcome = runtime.block_on(async {
        let listener = TcpListener::bind((args.bind.as_str(), args.port))
            .await
            .map_err(|e| format!("cannot listen on port {}: {e}", args.port))?;
        let bound = listener.local_addr().map_err(|e| e.to_string())?;
        log::info!("listening on port {}", bound.port());
        let home = match (supervisor, fixed) {
            (Some(token), _) => Source::HomeAssistant {
                url: args.ha_url.clone(),
                token,
                weather_entity: options.weather_entity,
            },
            (None, fixed) => Source::Fixed(fixed.unwrap_or_default()),
        };
        let mut running = Box::pin(app::run(Parts {
            listener,
            token: options.device_token,
            home,
            now: Timestamp::now,
            clock_skew_s: args.clock_skew_s.unwrap_or(0),
            timing: Timing {
                heartbeat_every: HEARTBEAT_EVERY,
                quiet_limit: QUIET_LIMIT,
                upgrade_within: UPGRADE_WITHIN,
            },
            offering,
        }));
        while !stop.load(Ordering::Relaxed) {
            tokio::select! {
                ended = &mut running => return Err(ended),
                () = tokio::time::sleep(Duration::from_millis(50)) => {}
            }
        }
        Ok(())
    });
    outcome?;
    log::info!("stopping");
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

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Args {
        parse_args(list.iter().map(|s| s.to_string())).unwrap()
    }

    #[test]
    fn the_bundled_release_is_used_unless_one_is_named() {
        assert_eq!(args(&[]).release_dir(), Path::new(BUNDLED_RELEASE));
        assert_eq!(
            args(&["--release", "out/release"]).release_dir(),
            Path::new("out/release")
        );
    }

    #[test]
    fn the_clock_skew_is_off_unless_set_and_may_be_negative() {
        assert_eq!(args(&[]).clock_skew_s, None);
        assert_eq!(args(&["--dev-clock-skew-s", "-90"]).clock_skew_s, Some(-90));
        assert!(parse_args(["--dev-clock-skew-s", "x"].map(String::from).into_iter()).is_err());
        let a_year = SKEW_MAX_S.to_string();
        assert_eq!(
            args(&["--dev-clock-skew-s", &a_year]).clock_skew_s,
            Some(366 * 86_400)
        );
        let past = (SKEW_MAX_S + 1).to_string();
        assert!(parse_args(["--dev-clock-skew-s", &past].map(String::from).into_iter()).is_err());
        let back_a_year = format!("-{SKEW_MAX_S}");
        assert_eq!(
            args(&["--dev-clock-skew-s", &back_a_year]).clock_skew_s,
            Some(-366 * 86_400)
        );
        let past_back = format!("-{}", SKEW_MAX_S + 1);
        assert!(
            parse_args(
                ["--dev-clock-skew-s", &past_back]
                    .map(String::from)
                    .into_iter()
            )
            .is_err()
        );
    }
}
