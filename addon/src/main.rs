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
        "options: device_token set ({:?}), log level {}, updates {}, widgets {:?}",
        options.device_token,
        options.log_level,
        options.updates,
        options.widgets
    );
    let widgets = &options.widgets;
    let needs_home =
        widgets.weather.is_some() || !widgets.calendars.is_empty() || widgets.todo.is_some();
    if args.home.is_some() && needs_home {
        log::warn!(
            "the weather, calendars and to-do list of the option widgets need Home Assistant; \
             they are left out"
        );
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
                widgets: options.widgets,
                timer_list: options.timer_list,
                weather_figures: options.weather_figures,
                weather_flags: options.weather_flags,
                weather_alerts: options.weather_alerts_entity,
            },
            (None, fixed) => Source::Fixed {
                home: fixed.unwrap_or_default(),
                widgets: options.widgets,
            },
        };
        let mut running = Box::pin(app::run(Parts {
            listener,
            token: options.device_token,
            home,
            now: Timestamp::now,
            timing: Timing {
                heartbeat_every: HEARTBEAT_EVERY,
                quiet_limit: QUIET_LIMIT,
                upgrade_within: UPGRADE_WITHIN,
            },
            offering,
            hardcover_token: options.hardcover_token,
            mealie_url: options.mealie_url,
            open_meteo: (options.open_meteo).then(|| addon::weather::hill::URL.into()),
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
}
